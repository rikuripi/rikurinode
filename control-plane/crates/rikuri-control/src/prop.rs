// The one configuration of every property test (THREAT_MODEL.md §6): a fixed
// seed and case count, so the gate runs the same inputs every time, and no
// failure file written into the checkout. A failing case is printed with its
// shrunk input; it becomes a plain unit test (AGENTS.md §5, red first).
// Record: docs/build-records/2026-12-07-proptest-first-targets.md

use std::time::{Duration, Instant};

use proptest::test_runner::{Config, RngAlgorithm, RngSeed};

/// The seed of every property test. Changing it is a test change, with a
/// reason in a Build Record.
pub const SEED: u64 = 0x5249_4b55_5249_0001;

/// Cases per property for the cheap parsers.
pub const CASES: u32 = 512;

/// The longest one case may take. The parsers answer in microseconds; a case
/// near this bound is a loop or a blow-up, not a slow runner.
pub const CASE_LIMIT: Duration = Duration::from_secs(1);

pub fn config(cases: u32) -> Config {
    Config {
        cases,
        failure_persistence: None,
        rng_algorithm: RngAlgorithm::ChaCha,
        rng_seed: RngSeed::Fixed(SEED),
        ..Config::default()
    }
}

/// Runs `f` and returns its result and whether it finished within
/// [`CASE_LIMIT`].
pub fn timed<T>(f: impl FnOnce() -> T) -> (T, bool) {
    let start = Instant::now();
    let out = f();
    (out, start.elapsed() < CASE_LIMIT)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn the_configuration_is_seeded_and_writes_nothing() {
        let c = config(7);
        assert_eq!(c.cases, 7);
        assert!(c.failure_persistence.is_none());
        assert_eq!(c.rng_seed, RngSeed::Fixed(0x5249_4b55_5249_0001));
    }

    // The same seed gives the same inputs: two runners draw the same values.
    #[test]
    fn two_runs_draw_the_same_inputs() {
        let draw = || {
            let seen = std::cell::RefCell::new(Vec::new());
            let mut runner = proptest::test_runner::TestRunner::new(config(16));
            runner
                .run(&any::<u64>(), |v| {
                    seen.borrow_mut().push(v);
                    Ok(())
                })
                .unwrap();
            seen.into_inner()
        };
        let first = draw();
        assert_eq!(first.len(), 16);
        assert_eq!(first, draw());
    }
}
