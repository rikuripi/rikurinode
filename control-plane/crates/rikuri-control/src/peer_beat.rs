//! The signed heartbeat between nodes (household plan P5, P8): every 30
//! seconds each node tells each other current node that it is running and
//! whether it hosts `rikuri.local`. A sealed node-to-node message
//! (`message.rs`) of kind [`KIND`] whose payload is exactly
//! `{"hosting": <bool>}`.
//!
//! RED PHASE STUB: refuses everything. Nothing calls it.
//! Record: docs/build-records/2026-12-13-household-t4b-election.md

use std::fmt;
use std::time::Duration;

use crate::election::Beat;
use crate::household::Registry;
use crate::node_key::NodeKey;
use crate::state::StateDir;

/// The message kind.
pub const KIND: &str = "heartbeat";
/// How often a node beats (P5: 30 seconds).
pub const EVERY: Duration = Duration::from_secs(30);

/// Why a heartbeat could not be made or was refused.
#[derive(Debug)]
pub enum BeatError {
    NotBuilt,
    Refused(crate::message::Refused),
    WrongKind,
    BadPayload,
}

impl fmt::Display for BeatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("heartbeat not built")
    }
}

impl std::error::Error for BeatError {}

/// This node's heartbeat to `to`, sealed with its node key.
pub fn make(
    _key: &NodeKey,
    _from: &str,
    _to: &str,
    _now_unix: u64,
    _hosting: bool,
) -> Result<Vec<u8>, BeatError> {
    Err(BeatError::NotBuilt)
}

/// A heartbeat received at `now_unix`: who sent it, and the beat as the
/// election reads it, dated by this node's clock.
pub fn read(
    _dir: &StateDir,
    _registry: &Registry,
    _envelope: &[u8],
    _now_unix: u64,
) -> Result<(String, Beat), BeatError> {
    Err(BeatError::NotBuilt)
}
