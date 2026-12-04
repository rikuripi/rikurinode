//! The sign-in pass (#186 H7): proof that whoever signs in stands at the
//! node, so a peer on the network sending wrong passwords cannot keep the
//! owner out. Enter on the claim screen of a claimed node arms one and shows
//! it there, the one place it is in clear. It lifts only the sign-in's wait:
//! the password is still needed.
//! Record: docs/build-records/2026-12-04-owner-console-pass.md

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::claim::Code;
use crate::random::RandomError;
use crate::state::{StateDir, StateError};

pub const FILE: &str = "signin-pass.json";
/// The lock every writer of [`FILE`] holds: the claim screen (a new pass) and
/// the daemon (a wrong password, a pass used) are two processes.
pub const LOCK: &str = "signin-pass.lock";
pub const LIFETIME_SECS: u64 = 15 * 60;
/// Wrong passwords presented with the right pass that retire it.
pub const RETIRE_AT: u32 = 5;

/// What the file keeps: never the pass.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassFile {
    /// SHA-256 of the normalized pass, in hex.
    pub sha256: String,
    pub created_unix: u64,
    pub expires_unix: u64,
    pub wrong_passwords: u32,
}

#[derive(Debug)]
pub enum PassError {
    State(StateError),
    Random(RandomError),
}

impl fmt::Display for PassError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PassError::State(e) => write!(f, "sign-in pass: {e}"),
            PassError::Random(e) => write!(f, "sign-in pass: {e}"),
        }
    }
}

impl std::error::Error for PassError {}

impl From<StateError> for PassError {
    fn from(e: StateError) -> Self {
        PassError::State(e)
    }
}

impl From<RandomError> for PassError {
    fn from(e: RandomError) -> Self {
        PassError::Random(e)
    }
}

/// RED STUB: arms nothing yet.
pub fn arm(_dir: &StateDir, _now_unix: u64) -> Result<Code, PassError> {
    Err(PassError::State(StateError::Io {
        path: FILE.into(),
        source: std::io::Error::other("red stub"),
    }))
}

pub fn load(dir: &StateDir) -> Result<Option<PassFile>, PassError> {
    Ok(dir.read_json(FILE)?)
}

/// RED STUB: refuses every pass.
pub fn check(_dir: &StateDir, _input: &str, _now_unix: u64) -> Result<Option<PassFile>, PassError> {
    Ok(None)
}

/// RED STUB.
pub fn count_wrong_password(_dir: &StateDir, _judged: &PassFile) -> Result<(), PassError> {
    Ok(())
}

/// RED STUB.
pub fn finish(_dir: &StateDir, _judged: &PassFile) -> Result<bool, PassError> {
    Ok(false)
}
