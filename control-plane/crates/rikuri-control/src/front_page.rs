//! What the household's front door shows (household plan P3): the
//! household's nodes, each with what this node last heard from it, read
//! from the registry as it is on disk and the heartbeats this node's
//! listener recorded (`peer_link.rs`), never from a flag of our own.
//!
//! Every node can answer it (each hears the others' beats); at
//! `rikuri.local` it is the host's answer. A node never heard is said to be
//! unheard, never running; a removed node is not listed; a node still
//! pending is listed as pending. "Add a phone or computer" and "Remove a
//! lost node" (household tasks 5 and 6) are not offered: nothing here
//! names them.
//! Record: docs/build-records/2026-12-13-household-t4b-election.md

use serde::Serialize;

use crate::election::SILENT_AFTER;
use crate::household::Member;
use crate::peer_link::Beats;

// What this node knows of one node. (Plain comments on exported types:
// ts-rs copies a doc comment into the generated file.)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum NodeState {
    // The node answering this request.
    Here,
    // A signed heartbeat heard within the last 90 seconds.
    Running,
    // Heard once, not within the last 90 seconds.
    Silent,
    // No heartbeat heard since this node started.
    Unheard,
    // Admitted, not yet told that it installed the household.
    Pending,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct HouseholdNode {
    pub name: String,
    pub joined: u32,
    pub state: NodeState,
    // Seconds since its last heartbeat was heard; none when never heard
    // (and for this node).
    pub heard_ago: Option<u64>,
    // Whether it hosts rikuri.local: this node's own loop, or what the
    // node said in its last heartbeat while running.
    pub hosting: bool,
    // The node's own pages.
    pub page: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct HouseholdReport {
    // Whether this node is in a household (has a registry).
    pub household: bool,
    // Whether this node hosts rikuri.local now.
    pub hosting: bool,
    // The household's nodes in join order; empty without a household.
    pub nodes: Vec<HouseholdNode>,
}

/// The report: `members` is the registry's nodes, or `None` without a
/// household; `beats` what this node heard; `hosting` this node's flag.
pub fn report(
    me: &str,
    members: Option<&[Member]>,
    beats: &Beats,
    hosting: bool,
    now: u64,
) -> HouseholdReport {
    let Some(members) = members else {
        return HouseholdReport {
            household: false,
            hosting,
            nodes: Vec::new(),
        };
    };
    let mut listed: Vec<&Member> = members.iter().filter(|m| !m.removed).collect();
    listed.sort_by_key(|m| m.joined);
    let nodes = listed
        .into_iter()
        .map(|m| {
            let beat = beats.get(&m.uuid);
            let heard_ago = beat.map(|b| now.saturating_sub(b.at));
            let (state, heard_ago, node_hosting) = if m.uuid == me {
                (NodeState::Here, None, hosting)
            } else if m.pending {
                (NodeState::Pending, None, false)
            } else {
                match (beat, heard_ago) {
                    (Some(b), Some(ago)) if ago < SILENT_AFTER => {
                        (NodeState::Running, Some(ago), b.hosting)
                    }
                    (Some(_), Some(ago)) => (NodeState::Silent, Some(ago), false),
                    _ => (NodeState::Unheard, None, false),
                }
            };
            HouseholdNode {
                name: m.name.clone(),
                joined: m.joined,
                state,
                heard_ago,
                hosting: node_hosting,
                page: format!("https://{}.local/", m.name),
            }
        })
        .collect();
    HouseholdReport {
        household: true,
        hosting,
        nodes,
    }
}
