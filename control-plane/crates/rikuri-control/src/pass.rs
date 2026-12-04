//! The sign-in pass (#186 H7): proof that whoever signs in stands at the
//! node, so a peer on the network sending wrong passwords cannot keep the
//! owner out. Enter on the claim screen of a claimed node arms one and shows
//! it there, the one place it is in clear. It lifts only the sign-in's wait:
//! the password is still needed.
//! Record: docs/build-records/2026-12-04-owner-console-pass.md

use std::fmt;

use serde::{Deserialize, Serialize};

use subtle::ConstantTimeEq;

use crate::claim::{self, Code};
use crate::clock::SLACK_SECS;
use crate::random::{self, RandomError};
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

/// Arms a new pass at `now_unix`, replacing any old one: writes its hash and
/// returns the pass, the one time it is in clear.
pub fn arm(dir: &StateDir, now_unix: u64) -> Result<Code, PassError> {
    let pass = claim::generate()?;
    let sha256 = digest(&pass.formatted());
    let _lock = dir.lock(LOCK)?;
    dir.write_json(
        FILE,
        &PassFile {
            sha256,
            created_unix: now_unix,
            expires_unix: now_unix.saturating_add(LIFETIME_SECS),
            wrong_passwords: 0,
        },
    )?;
    Ok(pass)
}

pub fn load(dir: &StateDir) -> Result<Option<PassFile>, PassError> {
    Ok(dir.read_json(FILE)?)
}

/// The pass on disk, if `input` is it and it is live at `now_unix` (within
/// its 15 minutes, and not read on a clock more than the slack before it was
/// armed: #186 H6). One SHA-256 and a constant-time compare: cheap, so a
/// flood of wrong passes costs the node little, and it counts nothing.
pub fn check(dir: &StateDir, input: &str, now_unix: u64) -> Result<Option<PassFile>, PassError> {
    let Some(file) = load(dir)? else {
        return Ok(None);
    };
    let live = now_unix.saturating_add(SLACK_SECS) >= file.created_unix
        && now_unix < file.expires_unix
        && file.wrong_passwords < RETIRE_AT;
    let same: bool = digest(input)
        .as_bytes()
        .ct_eq(file.sha256.as_bytes())
        .into();
    Ok((live && same).then_some(file))
}

/// A wrong password presented with the right pass: counted on the pass on
/// disk if it is still the one judged; the fifth retires it (the file goes).
pub fn count_wrong_password(dir: &StateDir, judged: &PassFile) -> Result<(), PassError> {
    let _lock = dir.lock(LOCK)?;
    let Some(mut file) = load(dir)? else {
        return Ok(());
    };
    if file.sha256 != judged.sha256 {
        return Ok(());
    }
    file.wrong_passwords = file.wrong_passwords.saturating_add(1);
    if file.wrong_passwords >= RETIRE_AT {
        dir.remove(FILE)?;
    } else {
        dir.write_json(FILE, &file)?;
    }
    Ok(())
}

/// The pass used: removed if it is still the one judged. Says whether this
/// caller removed it, so of two sign-ins with one pass only one goes on.
pub fn finish(dir: &StateDir, judged: &PassFile) -> Result<bool, PassError> {
    let _lock = dir.lock(LOCK)?;
    match load(dir)? {
        Some(file) if file.sha256 == judged.sha256 => Ok(dir.remove(FILE)?),
        _ => Ok(false),
    }
}

/// SHA-256 of the pass as normalized, in hex.
fn digest(input: &str) -> String {
    random::sha256_hex(claim::normalize(input).as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::testing::Scratch;

    const NOW: u64 = 1_800_000_000;

    fn open() -> (Scratch, StateDir) {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        (scratch, dir)
    }

    #[test]
    fn a_pass_is_live_for_its_lifetime_in_any_typed_form() {
        let (_scratch, dir) = open();
        let pass = arm(&dir, NOW).unwrap();
        let typed = pass.formatted().to_lowercase().replace('-', " ");
        assert!(check(&dir, &typed, NOW).unwrap().is_some());
        assert!(
            check(&dir, &pass.formatted(), NOW + LIFETIME_SECS - 1)
                .unwrap()
                .is_some()
        );
        assert!(
            check(&dir, &pass.formatted(), NOW + LIFETIME_SECS)
                .unwrap()
                .is_none()
        );
        assert!(
            check(&dir, &pass.formatted(), NOW - SLACK_SECS)
                .unwrap()
                .is_some()
        );
        assert!(
            check(&dir, &pass.formatted(), NOW - SLACK_SECS - 1)
                .unwrap()
                .is_none(),
            "a clock moved back beyond the slack"
        );
        assert!(check(&dir, "AAAA-AAAA-AA", NOW).unwrap().is_none());
        assert!(check(&dir, "", NOW).unwrap().is_none());
    }

    #[test]
    fn no_pass_armed_refuses_everything() {
        let (_scratch, dir) = open();
        assert!(check(&dir, "AAAA-AAAA-AA", NOW).unwrap().is_none());
    }

    #[test]
    fn wrong_passwords_count_and_the_fifth_retires_the_pass() {
        let (_scratch, dir) = open();
        let pass = arm(&dir, NOW).unwrap();
        for n in 1..RETIRE_AT {
            let judged = check(&dir, &pass.formatted(), NOW).unwrap().unwrap();
            count_wrong_password(&dir, &judged).unwrap();
            assert_eq!(load(&dir).unwrap().unwrap().wrong_passwords, n);
        }
        let judged = check(&dir, &pass.formatted(), NOW).unwrap().unwrap();
        count_wrong_password(&dir, &judged).unwrap();
        assert_eq!(load(&dir).unwrap(), None, "retired");
        assert!(check(&dir, &pass.formatted(), NOW).unwrap().is_none());
    }

    #[test]
    fn a_file_counted_to_retirement_refuses_even_if_left_on_disk() {
        let (_scratch, dir) = open();
        let pass = arm(&dir, NOW).unwrap();
        let mut file = load(&dir).unwrap().unwrap();
        file.wrong_passwords = RETIRE_AT;
        dir.write_json(FILE, &file).unwrap();
        assert!(check(&dir, &pass.formatted(), NOW).unwrap().is_none());
    }

    #[test]
    fn a_pass_finishes_once_and_a_stale_judgement_touches_a_newer_pass_not() {
        let (_scratch, dir) = open();
        let old = arm(&dir, NOW).unwrap();
        let judged = check(&dir, &old.formatted(), NOW).unwrap().unwrap();
        let new = arm(&dir, NOW + 1).unwrap();
        count_wrong_password(&dir, &judged).unwrap();
        assert!(!finish(&dir, &judged).unwrap(), "the old pass is gone");
        assert_eq!(load(&dir).unwrap().unwrap().wrong_passwords, 0);

        let judged = check(&dir, &new.formatted(), NOW + 2).unwrap().unwrap();
        assert!(finish(&dir, &judged).unwrap());
        assert!(!finish(&dir, &judged).unwrap(), "used once");
        assert_eq!(load(&dir).unwrap(), None);
    }

    #[test]
    fn the_file_keeps_only_the_hash() {
        let (_scratch, dir) = open();
        let pass = arm(&dir, NOW).unwrap();
        let raw = claim::normalize(&pass.formatted());
        let on_disk = String::from_utf8(dir.read(FILE).unwrap().unwrap()).unwrap();
        assert!(!on_disk.contains(&raw));
        assert!(!on_disk.contains(&pass.formatted()));
        assert_eq!(
            load(&dir).unwrap().unwrap().sha256,
            random::sha256_hex(raw.as_bytes())
        );
    }
}
