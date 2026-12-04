//! The clock, read so that sign-in fails closed (#186 H6; T5): the floor is
//! the latest time this node has seen. A reading more than [`SLACK_SECS`]
//! under it means the clock moved back, which could make expired sessions and
//! claim codes valid again; the caller then revokes them all and rebases the
//! floor. A clock that cannot be read gives no time at all, never 0.
//!
//! The floor survives a restart in its own file, [`FILE`], saved with each
//! heartbeat (D22); the heartbeat itself cannot carry it, because the boot
//! service reads and removes it at every boot, before this daemon starts.
//! Both are read as untrusted input: decimal digits and one newline.
//! Record: docs/build-records/2026-12-04-clock-fail-closed.md

use std::sync::{Mutex, PoisonError};

use tracing::warn;

use crate::heartbeat;
use crate::state::{StateDir, StateError};

/// The floor's file in the state folder.
pub const FILE: &str = "clock-floor";

/// How far under the floor a reading may be before it counts as moved back:
/// chrony's small steps at boot must not sign the owner out.
pub const SLACK_SECS: u64 = 5 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    /// The time, at or above the floor less the slack.
    Now(u64),
    /// The clock reads `now`, more than the slack under `floor`.
    MovedBack { floor: u64, now: u64 },
    /// The clock could not be read.
    Unreadable,
}

#[derive(Debug, Default)]
pub struct Floor(Mutex<u64>);

impl Floor {
    pub fn new(latest: u64) -> Self {
        Floor(Mutex::new(latest))
    }

    /// The floor the last run left: the later of [`FILE`] and a heartbeat
    /// still on disk (a restart without a reboot); a file that is not a time
    /// counts as none (logged).
    pub fn load(dir: &StateDir) -> Self {
        Floor::new(read_time(dir, FILE).max(read_time(dir, heartbeat::FILE)))
    }

    /// Saves the floor, so the next start compares the clock with it.
    pub fn save(&self, dir: &StateDir) -> Result<(), StateError> {
        dir.write(FILE, format!("{}\n", self.latest()).as_bytes())
    }

    pub fn latest(&self) -> u64 {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Judges a reading of the clock against the floor; a good reading raises
    /// the floor. A reading moved back leaves the floor as it is, so every
    /// caller sees it moved back until [`Floor::rebase`].
    pub fn read(&self, now: Option<u64>) -> Reading {
        let Some(now) = now else {
            return Reading::Unreadable;
        };
        let mut floor = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if now.saturating_add(SLACK_SECS) < *floor {
            return Reading::MovedBack { floor: *floor, now };
        }
        *floor = (*floor).max(now);
        Reading::Now(now)
    }

    /// After a rollback has been handled: the floor is the new time.
    pub fn rebase(&self, now: u64) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = now;
    }
}

fn read_time(dir: &StateDir, name: &str) -> u64 {
    match dir.read(name) {
        Ok(None) => 0,
        Ok(Some(bytes)) => parse(&bytes).unwrap_or_else(|| {
            warn!(file = name, "not a time: it gives no clock floor");
            0
        }),
        Err(e) => {
            warn!(file = name, error = %e, "unreadable: it gives no clock floor");
            0
        }
    }
}

/// Decimal digits and at most one trailing newline, nothing else.
fn parse(bytes: &[u8]) -> Option<u64> {
    let digits = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    // `parse` alone would take a leading `+`; it refuses empty and overflow.
    if !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(digits).ok()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::testing::Scratch;

    const NOW: u64 = 1_800_000_000;

    #[test]
    fn a_reading_at_or_above_the_floor_raises_it() {
        let floor = Floor::new(NOW);
        assert_eq!(floor.read(Some(NOW)), Reading::Now(NOW));
        assert_eq!(floor.read(Some(NOW + 60)), Reading::Now(NOW + 60));
        assert_eq!(floor.latest(), NOW + 60);
    }

    #[test]
    fn a_reading_within_the_slack_is_a_time_and_leaves_the_floor() {
        let floor = Floor::new(NOW);
        assert_eq!(
            floor.read(Some(NOW - SLACK_SECS)),
            Reading::Now(NOW - SLACK_SECS)
        );
        assert_eq!(floor.latest(), NOW);
    }

    #[test]
    fn a_reading_beyond_the_slack_moved_back_until_rebased() {
        let floor = Floor::new(NOW);
        let back = NOW - SLACK_SECS - 1;
        let moved = Reading::MovedBack {
            floor: NOW,
            now: back,
        };
        assert_eq!(floor.read(Some(back)), moved);
        assert_eq!(
            floor.read(Some(back)),
            moved,
            "every caller sees it until rebased"
        );
        floor.rebase(back);
        assert_eq!(floor.read(Some(back)), Reading::Now(back));
        assert_eq!(floor.latest(), back);
    }

    #[test]
    fn no_reading_is_unreadable_never_zero() {
        let floor = Floor::new(NOW);
        assert_eq!(floor.read(None), Reading::Unreadable);
        assert_eq!(Floor::default().read(None), Reading::Unreadable);
        assert_eq!(floor.latest(), NOW);
    }

    #[test]
    fn the_floor_is_saved_and_loaded_without_the_heartbeat() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        assert_eq!(Floor::load(&dir).latest(), 0, "nothing saved, no floor");
        let floor = Floor::new(NOW);
        floor.read(Some(NOW - 60));
        floor.save(&dir).unwrap();
        assert_eq!(
            dir.read(FILE).unwrap().unwrap(),
            format!("{NOW}\n").into_bytes(),
            "the floor, not the reading"
        );
        assert_eq!(Floor::load(&dir).latest(), NOW);
    }

    #[test]
    fn the_later_of_the_floor_and_a_heartbeat_left_on_disk_counts() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        heartbeat::beat(&dir, NOW).unwrap();
        assert_eq!(Floor::load(&dir).latest(), NOW);
        Floor::new(NOW + 60).save(&dir).unwrap();
        assert_eq!(Floor::load(&dir).latest(), NOW + 60);
        heartbeat::beat(&dir, NOW + 120).unwrap();
        assert_eq!(Floor::load(&dir).latest(), NOW + 120);
    }

    #[test]
    fn a_file_that_is_not_a_time_gives_no_floor() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        for bad in [
            &b""[..],
            b"\n",
            b"12 34\n",
            b"-5\n",
            b"+5\n",
            b"1800000000\n\n",
            b"0x10",
            b"99999999999999999999999\n",
        ] {
            dir.write(FILE, bad).unwrap();
            assert_eq!(Floor::load(&dir).latest(), 0, "{bad:?}");
        }
        dir.write(FILE, b"1800000000").unwrap();
        assert_eq!(Floor::load(&dir).latest(), NOW, "the newline is optional");
    }
}
