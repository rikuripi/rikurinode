//! Who hosts `rikuri.local`, in the daemon (household plan P5, P8, D30):
//! the round of heartbeats to every current peer, and the decision read
//! from what was heard.
//!
//! - [`beat_round`] sends this node's beat to every other current node of
//!   the registry (not removed, not pending) at once, each found by name
//!   (`<name>.local` through the system's resolver on a node), and reports
//!   each peer's outcome on its own line, so one silent peer never hides
//!   another's answer and every failure can be logged.
//! - [`decide`] runs `election.rs`'s rule over the registry as it is on
//!   disk now and the beats `peer_link.rs` recorded. The clock is read
//!   first, and an unreadable clock or registry decides nothing (an error:
//!   the caller does not host, and says why).
//!
//! `host_loop.rs` runs these; the daemon (`main.rs`) starts that loop.
//! Record: docs/build-records/2026-12-13-household-t4b-election.md

use std::net::SocketAddr;
use std::sync::Arc;

use tokio::net::lookup_host;
use tokio::task::JoinSet;

use crate::election::{self, Choice, View};
use crate::household::{Member, Registry};
use crate::peer_link::{self, PeerDesk, PeerError};

/// One round: each peer's UUID and how its beat went, sorted by UUID.
pub type Round = Vec<(String, Result<(), PeerError>)>;

/// Where a peer is found: `<name>.local` on the node.
pub fn local_name(member: &Member) -> String {
    format!("{}.local", member.name)
}

/// The first IPv4 address `host` resolves to on `port`.
async fn find(host: &str, port: u16) -> Result<SocketAddr, PeerError> {
    let found = lookup_host((host, port))
        .await
        .map_err(|_| PeerError::Unresolved)?;
    found
        .into_iter()
        .find(SocketAddr::is_ipv4)
        .ok_or(PeerError::Unresolved)
}

/// Sends this node's beat to every other current node of the registry at
/// once, each found at `host_of(member)` on `port`.
pub async fn beat_round(
    desk: Arc<PeerDesk>,
    hosting: bool,
    host_of: fn(&Member) -> String,
    port: u16,
) -> Result<Round, PeerError> {
    desk.clock()?;
    let registry = desk.registry()?;
    let me = desk.me()?;
    let mut sends = JoinSet::new();
    for member in registry.members() {
        if member.uuid == me || member.removed || member.pending {
            continue;
        }
        let desk = desk.clone();
        let host = host_of(&member);
        sends.spawn(async move {
            let sent = match find(&host, port).await {
                Ok(addr) => peer_link::send(&desk, addr, &member.uuid, hosting).await,
                Err(e) => Err(e),
            };
            (member.uuid, sent)
        });
    }
    let mut round = Round::new();
    while let Some(done) = sends.join_next().await {
        // A send that panicked is a bug; it cannot be told to a peer's line.
        round.push(done.map_err(|e| PeerError::Io(format!("a heartbeat task failed: {e}")))?);
    }
    round.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(round)
}

/// The UUID of the node this node sees hosting `rikuri.local` at `now`
/// (`election::heard_host`), from `registry` and the beats heard;
/// `hosting` says whether this node hosts it itself. A sign-in ticket is
/// taken only from that node (verifier I1 at cb2dd57, owner 2026-12-14).
pub fn heard_host(
    desk: &PeerDesk,
    registry: &Registry,
    hosting: bool,
    now: u64,
) -> Result<Option<String>, PeerError> {
    let me = desk.me()?;
    let members = registry.members();
    let beats = desk.beats();
    Ok(election::heard_host(&View {
        me,
        members: Some(&members),
        beats: &beats,
        hosting,
        started: now,
        now,
    })
    .map(|m| m.uuid.clone()))
}

/// The election's choice now, from the registry as it is on disk and the
/// beats heard. An unreadable clock or registry is an error: the caller
/// does not host and says why. So is a node with no UUID yet (neither
/// claimed nor joined): only a node with an owner is a household of one.
pub fn decide(desk: &PeerDesk, started: u64, hosting: bool) -> Result<Choice, PeerError> {
    let now = desk.clock()?;
    let me = desk.me()?;
    let members = match desk.registry() {
        Ok(registry) => Some(registry.members()),
        Err(PeerError::NoHousehold) => None,
        Err(e) => return Err(e),
    };
    let beats = desk.beats();
    Ok(election::choose(&View {
        me,
        members: members.as_deref(),
        beats: &beats,
        hosting,
        started,
        now,
    }))
}
