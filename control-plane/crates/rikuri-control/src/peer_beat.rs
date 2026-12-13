//! The signed heartbeat between nodes (household plan P5, P8): every 30
//! seconds each node tells each other current node that it is running and
//! whether it hosts `rikuri.local`. It is a sealed node-to-node message
//! (`message.rs`: the sender's pinned key, this node the recipient, within
//! the time window, never replayed) of kind [`KIND`] whose payload is
//! exactly `{"hosting": <bool>}`; anything else is refused, never read in
//! part.
//!
//! A beat read is dated by this node's clock when it arrives, not by the
//! sender's: the election compares it with the same clock, and a sender
//! whose clock runs ahead cannot keep itself alive longer.
//!
//! The beats travel over `peer_link.rs` (one sealed beat per connection on
//! the HTTPS port) and are sent by `host_loop.rs`; the daemon (`main.rs`)
//! does not start that loop yet.
//! Record: docs/build-records/2026-12-13-household-t4b-election.md

use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::election::Beat;
use crate::household::Registry;
use crate::message::{self, Refused, SealError};
use crate::node_key::NodeKey;
use crate::random::RandomError;
use crate::state::StateDir;

/// The message kind.
pub const KIND: &str = "heartbeat";
/// How often a node beats (P5: 30 seconds).
pub const EVERY: Duration = Duration::from_secs(30);

/// The payload, exactly.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    hosting: bool,
}

/// Why a heartbeat could not be made or was refused.
#[derive(Debug)]
pub enum BeatError {
    /// No randomness for the nonce.
    Random,
    /// The node key could not sign, or the message could not be written.
    Seal(SealError),
    /// The message layer refused it.
    Refused(Refused),
    /// A valid message of another kind.
    WrongKind,
    /// A heartbeat whose payload is not exactly `{"hosting": <bool>}`.
    BadPayload,
}

impl fmt::Display for BeatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BeatError::Random => f.write_str("heartbeat: the system's random source failed"),
            BeatError::Seal(e) => write!(f, "heartbeat not sealed: {e}"),
            BeatError::Refused(e) => write!(f, "heartbeat refused: {e}"),
            BeatError::WrongKind => f.write_str("heartbeat refused: another kind of message"),
            BeatError::BadPayload => f.write_str("heartbeat refused: its payload is malformed"),
        }
    }
}

impl std::error::Error for BeatError {}

impl From<RandomError> for BeatError {
    fn from(_: RandomError) -> Self {
        BeatError::Random
    }
}

/// This node's heartbeat to `to`, sealed with its node key.
pub fn make(
    key: &NodeKey,
    from: &str,
    to: &str,
    now_unix: u64,
    hosting: bool,
) -> Result<Vec<u8>, BeatError> {
    let payload = serde_json::json!({ "hosting": hosting });
    let m = message::new(from, to, now_unix, KIND, payload)?;
    message::seal(key, &m).map_err(BeatError::Seal)
}

/// A heartbeat received at `now_unix`: who sent it, and the beat as the
/// election reads it, dated by this node's clock.
pub fn read(
    dir: &StateDir,
    registry: &Registry,
    envelope: &[u8],
    now_unix: u64,
) -> Result<(String, Beat), BeatError> {
    let m = message::open(dir, registry, envelope, now_unix).map_err(BeatError::Refused)?;
    if m.kind != KIND {
        return Err(BeatError::WrongKind);
    }
    // serde would also read a struct from a list (`[true]`): only an object
    // is a heartbeat's payload.
    if !m.payload.is_object() {
        return Err(BeatError::BadPayload);
    }
    let payload: Payload = serde_json::from_value(m.payload).map_err(|_| BeatError::BadPayload)?;
    Ok((
        m.from,
        Beat {
            at: now_unix,
            hosting: payload.hosting,
        },
    ))
}
