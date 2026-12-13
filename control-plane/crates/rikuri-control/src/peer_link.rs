//! The heartbeat between nodes on the wire (household plan P5, P8): one
//! connection per beat, over `peer_tls.rs`'s mutual TLS on the node's HTTPS
//! port (ALPN `rikuri-peer-v1`, LAN only, as the join). The caller sends one
//! sealed heartbeat as a frame (its length in 4 bytes, big-endian, then it,
//! at most `message::MAX_BYTES`); the listener answers one byte, accepted or
//! refused, and records what it accepted for the election.
//!
//! A heartbeat is accepted only when its sealed sender is the node the TLS
//! handshake proved: a node cannot pass on another node's beat.
//!
//! RED STUB: refuses everything; the tests in `tests/peer_link.rs` fail.
//! Record: docs/build-records/2026-12-13-household-t4b-election.md

use std::collections::HashMap;
use std::fmt;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustls::ServerConfig;
use tokio::io::{AsyncRead, AsyncWrite};

use crate::election::Beat;
use crate::household::{HouseholdError, Registry};
use crate::message;
use crate::node_key::NodeKey;
use crate::peer_beat::BeatError;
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
    Tls(String),
    Io(String),
    Timeout,
    TooLarge,
    Beat(BeatError),
    /// The beat's sealed sender is not the node the handshake proved.
    NotTheSender,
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
            PeerError::Tls(e) => write!(f, "node-to-node TLS: {e}"),
            PeerError::Io(e) => write!(f, "node-to-node connection: {e}"),
            PeerError::Timeout => f.write_str("node-to-node connection timed out"),
            PeerError::TooLarge => write!(f, "a frame larger than {MAX_FRAME} bytes"),
            PeerError::Beat(e) => write!(f, "{e}"),
            PeerError::NotTheSender => {
                f.write_str("a heartbeat passed on by another node than its sender")
            }
            PeerError::RefusedThere => f.write_str("the other node refused the heartbeat"),
        }
    }
}

impl std::error::Error for PeerError {}

/// This node's side of the heartbeats: its state folder, UUID and node key,
/// its clock, and what it has heard.
pub struct PeerDesk {
    dir: StateDir,
    me: String,
    key: NodeKey,
    now: fn() -> Option<u64>,
    beats: Mutex<Beats>,
}

impl fmt::Debug for PeerDesk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PeerDesk").field("me", &self.me).finish()
    }
}

impl PeerDesk {
    pub fn new(dir: StateDir, me: &str, key: NodeKey, now: fn() -> Option<u64>) -> Arc<Self> {
        Arc::new(PeerDesk {
            dir,
            me: me.to_owned(),
            key,
            now,
            beats: Mutex::new(Beats::new()),
        })
    }

    /// What has been heard, as the election reads it.
    pub fn beats(&self) -> Beats {
        self.beats.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The registry as it is on disk now.
    pub fn registry(&self) -> Result<Registry, PeerError> {
        let _ = (&self.dir, &self.key, self.now);
        Err(PeerError::NoHousehold)
    }

    /// The listener's TLS configuration for a peer's connection, made from
    /// the registry as it is now.
    pub fn server_config(&self, _registry: Registry) -> Result<Arc<ServerConfig>, PeerError> {
        Err(PeerError::NoHousehold)
    }
}

/// The listener's side, after the handshake proved `proved`: reads one
/// frame, opens the heartbeat, records it, answers.
pub async fn receive<S>(
    _desk: &PeerDesk,
    _registry: &Registry,
    _stream: &mut S,
    _proved: &str,
) -> Result<String, PeerError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    Err(PeerError::NoHousehold)
}

/// Sends this node's heartbeat to the node `to`, listening at `addr`.
pub async fn send(
    _desk: &PeerDesk,
    _addr: SocketAddr,
    _to: &str,
    _hosting: bool,
) -> Result<(), PeerError> {
    Err(PeerError::NoHousehold)
}
