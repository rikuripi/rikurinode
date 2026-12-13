//! The heartbeat between nodes on the wire (household plan P5, P8): one
//! connection per beat, over `peer_tls.rs`'s mutual TLS on the node's HTTPS
//! port (ALPN `rikuri-peer-v1`, LAN only, as the join). The caller sends one
//! sealed heartbeat as a frame (its length in 4 bytes, big-endian, then it,
//! at most `message::MAX_BYTES`); the listener answers one byte, accepted or
//! refused, and records what it accepted for the election.
//!
//! A heartbeat is accepted only when its sealed sender is the node the TLS
//! handshake proved: a node cannot pass on another node's beat. The clock
//! is read before anything else on both sides, and an unreadable clock
//! takes and sends nothing (fail closed).
//!
//! `host_loop.rs` calls [`send`] for each peer and reads
//! [`PeerDesk::beats`] through `hosting.rs`; the daemon (`main.rs`) serves
//! the heartbeats on its HTTPS listener (`serve_tls_household`), starts that
//! loop and hands the desk to the household's page (`front_page.rs`).
//! Record: docs/build-records/2026-12-13-household-t4b-election.md

use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use rustls::ServerConfig;
use rustls_pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;

use crate::election::Beat;
use crate::household::{self, HouseholdError, Registry};
use crate::message;
use crate::node_id;
use crate::node_key::NodeKey;
use crate::peer_beat::{self, BeatError};
use crate::peer_tls;
use crate::state::StateDir;

/// The largest frame read: a sealed message's own cap.
pub const MAX_FRAME: usize = message::MAX_BYTES;
/// The listener's answer.
pub const ACCEPTED: u8 = 1;
pub const REFUSED: u8 = 0;
/// Connecting, the handshake, and each read or write, each within this.
pub const STEP_TIMEOUT: Duration = Duration::from_secs(10);

/// The last beat heard from each other node, by UUID.
pub type Beats = HashMap<String, Beat>;

#[derive(Debug)]
pub enum PeerError {
    /// This node has no household: it takes and sends no beat.
    NoHousehold,
    Household(HouseholdError),
    /// The other node is not a current peer of this household.
    NotAPeer,
    /// This node's clock could not be read.
    Clock,
    /// This node has no UUID yet (neither claimed nor joined): it takes,
    /// sends and hosts nothing.
    NoNodeId,
    /// This node's UUID file could not be read.
    NodeId(String),
    Tls(String),
    Io(String),
    Timeout,
    TooLarge,
    Beat(BeatError),
    /// The beat's sealed sender is not the node the handshake proved.
    NotTheSender,
    /// The other node's name could not be found on the network.
    Unresolved,
    /// The other node answered that it refused the beat.
    RefusedThere,
}

impl fmt::Display for PeerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PeerError::NoHousehold => f.write_str("this node has no household"),
            PeerError::Household(e) => write!(f, "the household registry: {e}"),
            PeerError::NotAPeer => f.write_str("not a current node of this household"),
            PeerError::Clock => f.write_str("this node's clock could not be read"),
            PeerError::NoNodeId => {
                f.write_str("this node has no owner and no household yet (no node ID)")
            }
            PeerError::NodeId(e) => write!(f, "this node's ID could not be read: {e}"),
            PeerError::Tls(e) => write!(f, "node-to-node TLS: {e}"),
            PeerError::Io(e) => write!(f, "node-to-node connection: {e}"),
            PeerError::Timeout => f.write_str("node-to-node connection timed out"),
            PeerError::TooLarge => write!(f, "a frame larger than {MAX_FRAME} bytes"),
            PeerError::Beat(e) => write!(f, "{e}"),
            PeerError::NotTheSender => {
                f.write_str("a heartbeat passed on by another node than its sender")
            }
            PeerError::Unresolved => {
                f.write_str("the other node's name was not found on the network")
            }
            PeerError::RefusedThere => f.write_str("the other node refused the heartbeat"),
        }
    }
}

impl std::error::Error for PeerError {}

fn io(e: std::io::Error) -> PeerError {
    PeerError::Io(e.to_string())
}

/// One step within [`STEP_TIMEOUT`].
async fn step<T>(f: impl Future<Output = T>) -> Result<T, PeerError> {
    timeout(STEP_TIMEOUT, f)
        .await
        .map_err(|_| PeerError::Timeout)
}

/// This node's side of the heartbeats: its state folder, UUID and node key,
/// its clock, and what it has heard. The daemon's desk learns its UUID
/// from the state folder when the node first has one (the claim or the
/// join makes it): until then it takes, sends and hosts nothing.
pub struct PeerDesk {
    dir: StateDir,
    me: OnceLock<String>,
    key: NodeKey,
    now: fn() -> Option<u64>,
    beats: Mutex<Beats>,
}

impl fmt::Debug for PeerDesk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PeerDesk")
            .field("me", &self.me.get())
            .finish()
    }
}

impl PeerDesk {
    pub fn new(dir: StateDir, me: &str, key: NodeKey, now: fn() -> Option<u64>) -> Arc<Self> {
        let desk = PeerDesk::for_node(dir, key, now);
        let _ = desk.me.set(me.to_owned());
        desk
    }

    /// The daemon's desk: its UUID is read from the state folder
    /// (`node_id.rs`) when first needed, and kept once read.
    pub fn for_node(dir: StateDir, key: NodeKey, now: fn() -> Option<u64>) -> Arc<Self> {
        Arc::new(PeerDesk {
            dir,
            me: OnceLock::new(),
            key,
            now,
            beats: Mutex::new(Beats::new()),
        })
    }

    /// What has been heard, as the election reads it.
    pub fn beats(&self) -> Beats {
        self.beats.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn now(&self) -> Result<u64, PeerError> {
        (self.now)().ok_or(PeerError::Clock)
    }

    /// This node's clock, as the heartbeats read it.
    pub fn clock(&self) -> Result<u64, PeerError> {
        self.now()
    }

    /// This node's UUID; [`PeerError::NoNodeId`] while it has none yet.
    pub fn me(&self) -> Result<&str, PeerError> {
        if let Some(me) = self.me.get() {
            return Ok(me);
        }
        match node_id::load(&self.dir) {
            Ok(Some(found)) => Ok(self.me.get_or_init(|| found)),
            Ok(None) => Err(PeerError::NoNodeId),
            Err(e) => Err(PeerError::NodeId(e.to_string())),
        }
    }

    /// The registry as it is on disk now.
    pub fn registry(&self) -> Result<Registry, PeerError> {
        household::load(&self.dir, self.me()?, self.key.public())
            .map_err(PeerError::Household)?
            .ok_or(PeerError::NoHousehold)
    }

    /// This node's key, for the sign-in tickets it issues (`ticket.rs`).
    pub(crate) fn key(&self) -> &NodeKey {
        &self.key
    }

    /// The listener's TLS configuration for a peer's connection, made from
    /// the registry as it is now.
    pub fn server_config(&self, registry: Registry) -> Result<Arc<ServerConfig>, PeerError> {
        peer_tls::server_config(&self.key, Arc::new(registry))
            .map_err(|e| PeerError::Tls(e.to_string()))
    }
}

/// The listener's side, after the handshake proved `proved`: reads one
/// frame, opens the heartbeat, records it, answers [`ACCEPTED`] or
/// [`REFUSED`]. The result says why it refused, for the log.
pub async fn receive<S>(
    desk: &PeerDesk,
    registry: &Registry,
    stream: &mut S,
    proved: &str,
) -> Result<String, PeerError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let result = take(desk, registry, stream, proved).await;
    let answer = if result.is_ok() { ACCEPTED } else { REFUSED };
    // The beat is recorded or refused whatever happens to the answer; a
    // caller that does not hear it reports the error on its side.
    let _ = step(async {
        stream.write_all(&[answer]).await?;
        stream.shutdown().await
    })
    .await;
    result
}

async fn take<S>(
    desk: &PeerDesk,
    registry: &Registry,
    stream: &mut S,
    proved: &str,
) -> Result<String, PeerError>
where
    S: AsyncRead + Unpin,
{
    let now = desk.now()?;
    let mut len = [0u8; 4];
    step(stream.read_exact(&mut len)).await?.map_err(io)?;
    let len = usize::try_from(u32::from_be_bytes(len)).map_err(|_| PeerError::TooLarge)?;
    if len > MAX_FRAME {
        return Err(PeerError::TooLarge);
    }
    let mut body = vec![0u8; len];
    step(stream.read_exact(&mut body)).await?.map_err(io)?;
    let (from, beat) = peer_beat::read(&desk.dir, registry, &body, now).map_err(PeerError::Beat)?;
    if from != proved {
        return Err(PeerError::NotTheSender);
    }
    desk.beats
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(from.clone(), beat);
    Ok(from)
}

/// Sends this node's heartbeat to the node `to`, listening at `addr`, and
/// waits for its answer: `Ok` only when it accepted the beat.
pub async fn send(
    desk: &PeerDesk,
    addr: SocketAddr,
    to: &str,
    hosting: bool,
) -> Result<(), PeerError> {
    let now = desk.now()?;
    let registry = desk.registry()?;
    let point = registry
        .peer_key(to)
        .map_err(|_| PeerError::NotAPeer)?
        .to_vec();
    let envelope =
        peer_beat::make(&desk.key, desk.me()?, to, now, hosting).map_err(PeerError::Beat)?;
    let config =
        peer_tls::client_config(&desk.key, &point).map_err(|e| PeerError::Tls(e.to_string()))?;
    let tcp = step(TcpStream::connect(addr)).await?.map_err(io)?;
    // Raw public keys: the name takes no part in the check.
    let name = ServerName::IpAddress(addr.ip().into());
    let mut tls = step(TlsConnector::from(config).connect(name, tcp))
        .await?
        .map_err(|e| PeerError::Tls(e.to_string()))?;
    let len = u32::try_from(envelope.len()).map_err(|_| PeerError::TooLarge)?;
    step(async {
        tls.write_all(&len.to_be_bytes()).await?;
        tls.write_all(&envelope).await?;
        tls.flush().await
    })
    .await?
    .map_err(io)?;
    let mut answer = [0u8; 1];
    step(tls.read_exact(&mut answer)).await?.map_err(io)?;
    if answer[0] == ACCEPTED {
        Ok(())
    } else {
        Err(PeerError::RefusedThere)
    }
}
