//! The clock, read so that sign-in fails closed (#186 H6; T5): the floor is
//! the latest time this node has seen. A reading more than [`SLACK_SECS`]
//! under it means the clock moved back, which could make expired sessions and
//! claim codes valid again; the caller then revokes them all and rebases the
//! floor. A clock that cannot be read gives no time at all, never 0.
//!
//! The floor survives a restart through the heartbeat (D22), which records the
//! latest time every minute and is read here as untrusted input: decimal
//! digits and one newline, as the boot service reads it.
//! Record: docs/build-records/2026-12-04-clock-fail-closed.md

use std::sync::{Mutex, PoisonError};

use tracing::warn;

use crate::heartbeat;
use crate::state::StateDir;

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

    /// The floor the last run left: the heartbeat's time, or none (0) when
    /// there is no heartbeat or it is not a time (logged).
    pub fn from_heartbeat(dir: &StateDir) -> Self {
        let latest = match dir.read(heartbeat::FILE) {
            Ok(None) => 0,
            Ok(Some(bytes)) => parse(&bytes).unwrap_or_else(|| {
                warn!("the heartbeat is not a time: no clock floor until the next beat");
                0
            }),
            Err(e) => {
                warn!(error = %e, "the heartbeat could not be read: no clock floor until the next beat");
                0
            }
        };
        Floor::new(latest)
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
    fn the_floor_comes_from_the_heartbeat() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        assert_eq!(
            Floor::from_heartbeat(&dir).latest(),
            0,
            "no heartbeat, no floor"
        );
        heartbeat::beat(&dir, NOW).unwrap();
        assert_eq!(Floor::from_heartbeat(&dir).latest(), NOW);
    }

    #[test]
    fn a_heartbeat_that_is_not_a_time_gives_no_floor() {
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
            dir.write(heartbeat::FILE, bad).unwrap();
            assert_eq!(Floor::from_heartbeat(&dir).latest(), 0, "{bad:?}");
        }
        dir.write(heartbeat::FILE, b"1800000000").unwrap();
        assert_eq!(
            Floor::from_heartbeat(&dir).latest(),
            NOW,
            "the newline is optional"
        );
    }
}
