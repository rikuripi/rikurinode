//! The node join over one connection (household plan P4): the host's and the
//! new node's drivers for `join.rs`'s four steps, each message framed as a
//! two-byte length and `join_wire`'s JSON. The host sends its proof only
//! after the owner confirmed the check (the `confirm` future); the new node
//! counts the try, and answers only a proof that passes. Every refusal ends
//! the join with a named error the caller shows; nothing is retried on the
//! same connection.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

use std::fmt;
use std::future::Future;
use std::io::ErrorKind;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::timeout;

use crate::join::{self, Check, Code, CodeGate, JoinError, SessionKey};
use crate::join_wire::{self, CHANNEL_LEN, MAX_BYTES, Step, WireError};

/// How long either side waits for the other's next message.
pub const STEP_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the new node waits for the host's proof: the owner compares the
/// two checks and confirms in between.
pub const CONFIRM_TIMEOUT: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkError {
    /// Reading or writing the connection failed.
    Io,
    /// The other side closed the connection.
    Closed,
    /// The other side sent nothing in time.
    Timeout,
    Wire(WireError),
    /// A message out of protocol order.
    Unexpected,
    Join(JoinError),
    /// The owner did not confirm the check: no proof was sent.
    NotConfirmed,
    /// The new node closed the connection instead of answering the host's
    /// proof: a wrong, used or expired code, or no tries left (its screen
    /// says which).
    Refused,
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LinkError::Io => f.write_str("the connection to the other node failed"),
            LinkError::Closed => f.write_str("the other node closed the connection"),
            LinkError::Timeout => f.write_str("the other node did not answer in time"),
            LinkError::Wire(e) => write!(f, "{e}"),
            LinkError::Unexpected => f.write_str("the other node sent a step out of order"),
            LinkError::Join(e) => write!(f, "{e}"),
            LinkError::NotConfirmed => {
                f.write_str("the check was not confirmed: the join was stopped")
            }
            LinkError::Refused => f.write_str(
                "the new node refused the code: its screen says why (a wrong, used or \
                 expired code, or no tries left)",
            ),
        }
    }
}

impl std::error::Error for LinkError {}

impl From<JoinError> for LinkError {
    fn from(e: JoinError) -> Self {
        LinkError::Join(e)
    }
}

impl From<WireError> for LinkError {
    fn from(e: WireError) -> Self {
        LinkError::Wire(e)
    }
}

fn io(e: &std::io::Error) -> LinkError {
    if e.kind() == ErrorKind::UnexpectedEof {
        LinkError::Closed
    } else {
        LinkError::Io
    }
}

async fn send<S: AsyncWrite + Unpin>(stream: &mut S, step: &Step) -> Result<(), LinkError> {
    let body = join_wire::encode(step);
    let len = u16::try_from(body.len()).map_err(|_| LinkError::Wire(WireError::TooLarge))?;
    stream
        .write_all(&len.to_be_bytes())
        .await
        .map_err(|e| io(&e))?;
    stream.write_all(&body).await.map_err(|e| io(&e))?;
    stream.flush().await.map_err(|e| io(&e))
}

async fn receive<S: AsyncRead + Unpin>(stream: &mut S, wait: Duration) -> Result<Step, LinkError> {
    let read = async {
        let mut len = [0u8; 2];
        stream.read_exact(&mut len).await.map_err(|e| io(&e))?;
        let len = usize::from(u16::from_be_bytes(len));
        if len > MAX_BYTES {
            return Err(LinkError::Wire(WireError::TooLarge));
        }
        let mut body = vec![0u8; len];
        stream.read_exact(&mut body).await.map_err(|e| io(&e))?;
        Ok(join_wire::decode(&body)?)
    };
    timeout(wait, read).await.map_err(|_| LinkError::Timeout)?
}

/// The host's side: `code` is what the owner typed; `confirm` is shown the
/// check and answers whether the owner confirmed it matches the new node's
/// screen. Returns the session key for the transfer that follows.
pub async fn host<S, F, Fut>(
    stream: &mut S,
    channel: [u8; CHANNEL_LEN],
    code: &Code,
    confirm: F,
) -> Result<SessionKey, LinkError>
where
    S: AsyncRead + AsyncWrite + Unpin,
    F: FnOnce(Check) -> Fut,
    Fut: Future<Output = bool>,
{
    let (start, commit) = join::host_start(&channel)?;
    send(stream, &Step::Commit(commit)).await?;
    let Step::Offer(offer) = receive(stream, STEP_TIMEOUT).await? else {
        return Err(LinkError::Unexpected);
    };
    let (keyed, reveal) = start.offer(&offer)?;
    send(stream, &Step::Reveal(reveal)).await?;
    if !confirm(keyed.check()).await {
        return Err(LinkError::NotConfirmed);
    }
    let confirmed = keyed.confirm();
    send(stream, &Step::HostProof(confirmed.prove(code))).await?;
    match receive(stream, STEP_TIMEOUT).await {
        Ok(Step::JoinerProof(proof)) => Ok(confirmed.finish(code, &proof)?),
        Ok(_) => Err(LinkError::Unexpected),
        Err(LinkError::Closed) => Err(LinkError::Refused),
        Err(e) => Err(e),
    }
}

/// The new node's side: `gate` holds the code on its screen and counts the
/// tries; `show` puts the check on its screen. Returns the session key.
pub async fn joiner<S, N, C>(
    stream: &mut S,
    channel: [u8; CHANNEL_LEN],
    gate: &CodeGate,
    now: N,
    show: C,
) -> Result<SessionKey, LinkError>
where
    S: AsyncRead + AsyncWrite + Unpin,
    N: Fn() -> u64,
    C: FnOnce(Check),
{
    let Step::Commit(commit) = receive(stream, STEP_TIMEOUT).await? else {
        return Err(LinkError::Unexpected);
    };
    let (start, offer) = join::joiner_start(&channel, &commit)?;
    send(stream, &Step::Offer(offer)).await?;
    let Step::Reveal(reveal) = receive(stream, STEP_TIMEOUT).await? else {
        return Err(LinkError::Unexpected);
    };
    let keyed = start.reveal(&reveal)?;
    show(keyed.check());
    let Step::HostProof(proof) = receive(stream, CONFIRM_TIMEOUT).await? else {
        return Err(LinkError::Unexpected);
    };
    let (mine, key) = keyed.answer(gate, now(), &proof)?;
    send(stream, &Step::JoinerProof(mine)).await?;
    Ok(key)
}
