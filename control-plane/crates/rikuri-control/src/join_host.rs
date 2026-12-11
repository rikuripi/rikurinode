//! The host's side of a node join (household plan P4, task 3 part 4): one
//! attempt at a time from this signed-in node to a new node's address, with
//! the code the owner typed. The attempt connects with the join's TLS client,
//! runs the exchange, and stops at the 6-digit check until the owner confirms
//! it or not; every refusal ends the attempt with words for the page.
//! RED STUB: refuses everything.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

use std::fmt;
use std::sync::Arc;

use tokio::sync::watch;

use crate::join::Code;

/// Where an attempt stands, for the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostState {
    /// Connecting to the new node and exchanging keys.
    Connecting,
    /// The check to compare with the new node's screen; waiting for the
    /// owner's answer.
    Check(String),
    /// The owner confirmed; the code is being proven.
    Confirmed,
    /// The new node accepted the code.
    Proven,
    /// The attempt ended without joining; why, in words.
    Refused(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostError {
    /// Another attempt is running.
    Busy,
    /// No check is waiting for an answer.
    NoCheck,
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("stub")
    }
}

impl std::error::Error for HostError {}

pub struct HostJoins;

impl HostJoins {
    pub fn new() -> Arc<HostJoins> {
        Arc::new(HostJoins)
    }

    /// Starts an attempt to `target` (`host:port`) with `code`.
    pub fn start(
        self: &Arc<Self>,
        target: String,
        code: Code,
    ) -> Result<watch::Receiver<HostState>, HostError> {
        let _ = (target, code);
        Err(HostError::Busy)
    }

    /// The owner's answer to the check.
    pub fn confirm(&self, same: bool) -> Result<(), HostError> {
        let _ = same;
        Err(HostError::NoCheck)
    }
}
