//! Who hosts `rikuri.local` (household HTTPS plan P8, D30): every node runs
//! the same pure rule over the registry and the signed heartbeats it has
//! heard, so no voting protocol is needed.
//!
//! - A node that hosts keeps the name while it is heard (no flapping).
//! - When no running node hosts, the running node with the lowest join
//!   number takes it; a node that comes back does not take it back.
//! - A node silent for 90 seconds is not running (P5).
//! - A node that has just started waits one silence window before taking
//!   the name, so that it hears whether someone else already hosts.
//! - Two hosts heard at once (a network that was split): the lower join
//!   number keeps the name, the other yields.
//! - A node with no registry is a household of one and hosts (P10).
//!
//! Pure: the clock, the heartbeats and the registry are passed in.
//! Record: docs/build-records/2026-12-13-household-t4b-election.md

use std::collections::HashMap;

use crate::household::Member;

/// A node not heard for this long is not running (P5: 90 seconds).
pub const SILENT_AFTER: u64 = 90;

/// The last signed heartbeat heard from a node: when, and whether it said
/// it hosts `rikuri.local`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Beat {
    pub at: u64,
    pub hosting: bool,
}

/// What this node knows when it decides.
#[derive(Clone, Copy, Debug)]
pub struct View<'a> {
    /// This node's UUID.
    pub me: &'a str,
    /// The registry's nodes, or `None` when this node has no registry (a
    /// household of one).
    pub members: Option<&'a [Member]>,
    /// The last heartbeat heard from each other node, by UUID.
    pub beats: &'a HashMap<String, Beat>,
    /// Whether this node hosts the name now.
    pub hosting: bool,
    /// When this daemon started, and now (Unix seconds).
    pub started: u64,
    pub now: u64,
}

/// The decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Host `rikuri.local` (or keep hosting it).
    Host,
    /// Do not host it: another node does, or should.
    Yield,
    /// Do not host it yet: just started, still listening for a host.
    Wait,
}

fn eligible(m: &&Member) -> bool {
    !m.removed && !m.pending
}

fn running(view: &View<'_>, m: &Member) -> bool {
    m.uuid == view.me
        || view
            .beats
            .get(&m.uuid)
            .is_some_and(|b| view.now.saturating_sub(b.at) < SILENT_AFTER)
}

/// The node this node sees hosting `rikuri.local` now: of the current
/// running nodes that say they host (this node by `view.hosting`), the one
/// with the lowest join number. `None` when none is heard hosting, or with
/// no registry. It decides only who keeps the name ([`choose`]): a peer's
/// claim to host grants it no authority on this node, and opens no owner
/// session here (owner, 2026-12-15).
pub fn heard_host<'a>(view: &View<'a>) -> Option<&'a Member> {
    // A removed, pending or unlisted node is never among the eligible
    // nodes, so it never hosts.
    let hosts = |m: &&Member| {
        if m.uuid == view.me {
            view.hosting
        } else {
            view.beats.get(&m.uuid).is_some_and(|b| b.hosting)
        }
    };
    view.members?
        .iter()
        .filter(eligible)
        .filter(|m| running(view, m))
        .filter(hosts)
        .min_by_key(|m| m.joined)
}

/// Decides whether this node hosts `rikuri.local`.
pub fn choose(view: &View<'_>) -> Choice {
    let Some(members) = view.members else {
        return Choice::Host;
    };
    let is_me = |m: Option<&Member>| m.is_some_and(|m| m.uuid == view.me);
    // A host heard now keeps the name: the lowest join number if two are.
    let host = heard_host(view);
    if host.is_some() {
        return if is_me(host) {
            Choice::Host
        } else {
            Choice::Yield
        };
    }
    // Nobody hosts. Just started among other nodes: listen one window first.
    let company = members.iter().filter(eligible).any(|m| m.uuid != view.me);
    if company && view.now.saturating_sub(view.started) < SILENT_AFTER {
        return Choice::Wait;
    }
    let first = members
        .iter()
        .filter(eligible)
        .filter(|m| running(view, m))
        .min_by_key(|m| m.joined);
    if is_me(first) {
        Choice::Host
    } else {
        Choice::Yield
    }
}
