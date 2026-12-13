//! Who hosts `rikuri.local`, in the daemon (household plan P5, P8, D30):
//! the round of heartbeats to every current peer, and the decision read
//! from what was heard.
//!
//! RED STUB: refuses everything; the tests in `tests/hosting.rs` fail.
//! Record: docs/build-records/2026-12-13-household-t4b-election.md

use std::sync::Arc;

use crate::election::Choice;
use crate::household::Member;
use crate::peer_link::{PeerDesk, PeerError};

/// One round: each peer's UUID and how its beat went, sorted by UUID.
pub type Round = Vec<(String, Result<(), PeerError>)>;

/// Where a peer is found: `<name>.local` on the node.
pub fn local_name(member: &Member) -> String {
    format!("{}.local", member.name)
}

/// Sends this node's beat to every other current node of the registry at
/// once, each found at `host_of(member)` on `port`.
pub async fn beat_round(
    desk: Arc<PeerDesk>,
    hosting: bool,
    host_of: fn(&Member) -> String,
    port: u16,
) -> Result<Round, PeerError> {
    let _ = (desk, hosting, host_of, port);
    Err(PeerError::NoHousehold)
}

/// The election's choice now, from the registry as it is on disk and the
/// beats heard. An unreadable clock or registry is an error: the caller
/// does not host and says why.
pub fn decide(desk: &PeerDesk, started: u64, hosting: bool) -> Result<Choice, PeerError> {
    let _ = (desk, started, hosting);
    Err(PeerError::NoHousehold)
}
