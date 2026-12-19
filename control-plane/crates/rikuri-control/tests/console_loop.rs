//! The claim screen's loop (`console::ClaimLoop`): every decision the
//! binary's `claim-screen` leaves to it. Carried from `console_join.rs`,
//! whose join tests went with the join (household-https-plan.md §11 R9, W1;
//! the refusal of `JOIN` is in `single_node.rs`).
//! Records: docs/build-records/2026-12-11-household-t3-join.md,
//! docs/build-records/2026-12-18-w1w2-switch-off.md

mod common;

// The tests sit in a `#[cfg(test)]` module so that clippy.toml's
// `allow-unwrap-in-tests` covers their helpers too, with no `#[allow]`.
#[cfg(test)]
mod tests {
    use std::io::{BufReader, Cursor};
    use std::sync::mpsc;
    use std::time::Duration;

    use rikuri_control::console::{
        self, ClaimLoop, Fingerprint, Input, Next, Shown, render, wants_drill,
    };
    use rikuri_control::state::StateDir;
    use rikuri_control::{boot, claim, household, identity, key_lost, owner};

    use super::common::Scratch;

    fn clock() -> Option<u64> {
        Some(1_800_000_000)
    }

    // CI's mutants on 9f070b3 found the loop's decisions untested while they
    // sat in main.rs; these reach each one.

    fn no_clock() -> Option<u64> {
        None
    }

    /// The update drill's start, for screens that never reach it: a test
    /// that does reach it fails on this answer.
    fn no_drill() -> Result<(), String> {
        Err("this test never starts the drill".to_owned())
    }

    static DRILL_STARTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    fn counted_drill() -> Result<(), String> {
        DRILL_STARTS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    fn refused_drill() -> Result<(), String> {
        Err("systemd did not start rikuri-update-drill.service: AccessDenied".to_owned())
    }

    fn line(text: &str) -> Input {
        Input::Line(text.to_owned())
    }

    // ---- DRILL (owner directive 4, 2026-12-11) ------------------------------
    // One test reaches counted_drill, so its count is this test's alone.

    #[test]
    fn drill_starts_the_unit_once_and_arms_nothing() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let mut screen = ClaimLoop::new(dir.clone(), clock, counted_drill);
        let before = DRILL_STARTS.load(std::sync::atomic::Ordering::SeqCst);
        assert_eq!(screen.step(line(" drill \n")), Next::Draw);
        assert!(
            matches!(screen.shown(), Shown::DrillStarted),
            "{:?}",
            screen.shown()
        );
        assert_eq!(
            DRILL_STARTS.load(std::sync::atomic::Ordering::SeqCst),
            before + 1
        );
        assert!(!dir.exists(claim::FILE), "DRILL armed a claim code");
        // Other words near it are Enter, as before: they arm a code and
        // start nothing.
        for typed in ["DRILLS", "D RILL", "drill now", "\n"] {
            screen.step(line(typed));
            assert!(
                matches!(screen.shown(), Shown::Code(_)),
                "{typed:?}: {:?}",
                screen.shown()
            );
        }
        assert_eq!(
            DRILL_STARTS.load(std::sync::atomic::Ordering::SeqCst),
            before + 1
        );
        let text = render(None, &Fingerprint::NotYet, &Shown::DrillStarted);
        assert!(
            text.contains("The update drill is starting on this screen"),
            "{text}"
        );
    }

    #[test]
    fn a_refused_drill_says_why() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let mut screen = ClaimLoop::new(dir.clone(), clock, refused_drill);
        screen.step(line("DRILL"));
        let Shown::DrillProblem(why) = screen.shown() else {
            panic!("{:?}", screen.shown())
        };
        assert!(why.contains("AccessDenied"), "{why}");
        let text = render(None, &Fingerprint::NotYet, screen.shown());
        assert!(text.contains("could not be started"), "{text}");
        assert!(text.contains("AccessDenied"), "{text}");
        assert!(!dir.exists(claim::FILE));
    }

    // Changed with W1 (2026-12-18): it began with a join, which is gone; a
    // DRILL right after the not-offered screen goes back, as Enter does.
    #[test]
    fn drill_after_join_or_with_the_identity_lost_starts_nothing() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let mut screen = ClaimLoop::new(dir.clone(), clock, no_drill);
        screen.step(line("JOIN"));
        assert!(matches!(screen.shown(), Shown::NotOffered));
        screen.step(line("DRILL"));
        assert!(
            matches!(screen.shown(), Shown::Prompt),
            "{:?}",
            screen.shown()
        );
        // The identity lost: only NEW does anything.
        assert!(wants_drill(&dir, "DRILL"));
        identity::mark_lost(&dir, "ca-key.der").unwrap();
        assert!(!wants_drill(&dir, "DRILL"));
        // The node key lost (in a household, as the screen's own test sets
        // it up): only LEAVE does anything.
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        dir.write(household::FILE, b"{}").unwrap();
        key_lost::mark_lost(&dir, "node-key.der is missing").unwrap();
        assert!(!wants_drill(&dir, "DRILL"));
    }

    #[test]
    fn with_the_clock_unreadable_enter_arms_nothing_and_says_why() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let mut screen = ClaimLoop::new(dir.clone(), no_clock, no_drill);
        screen.step(line("\n"));
        let Shown::Problem(why) = screen.shown() else {
            panic!("{:?}", screen.shown())
        };
        assert!(why.contains("clock cannot be read"), "{why}");
        assert!(!dir.exists(claim::FILE));
    }

    #[test]
    fn after_leave_nothing_typed_arms_until_the_daemon_started_over() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        dir.write(owner::FILE, b"{}").unwrap();
        dir.write(household::FILE, b"{}").unwrap();
        key_lost::mark_lost(&dir, "node-key.der is missing").unwrap();
        let mut screen = ClaimLoop::new(dir.clone(), clock, no_drill);
        assert!(matches!(screen.shown(), Shown::NodeKeyLost(_)));
        screen.step(line("LEAVE\n"));
        assert!(
            matches!(screen.shown(), Shown::Left),
            "{:?}",
            screen.shown()
        );
        for typed in ["JOIN\n", "\n", "LEAVE\n"] {
            screen.step(line(typed));
            assert!(
                matches!(screen.shown(), Shown::Left),
                "{typed:?}: {:?}",
                screen.shown()
            );
        }
        assert!(!dir.exists(claim::FILE), "a claim code was armed");
        dir.write(boot::NODE_FILE, b"{}").unwrap();
        screen.step(line("\n"));
        assert!(
            matches!(screen.shown(), Shown::Prompt),
            "{:?}",
            screen.shown()
        );
    }

    #[test]
    fn the_end_of_the_keys_ends_the_screen_and_a_read_error_fails_it() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let mut screen = ClaimLoop::new(dir, clock, no_drill);
        assert_eq!(screen.step(Input::End), Next::End);
        assert_eq!(
            screen.step(Input::ReadError("tty gone".to_owned())),
            Next::Failed("tty gone".to_owned())
        );
    }

    /// A reader whose every read fails.
    struct Failing;

    impl std::io::Read for Failing {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("tty gone"))
        }
    }

    /// Everything a reader sent until it stopped; a reader still sending
    /// after more than ten inputs fails the test (it never stops).
    fn drained(rx: &mpsc::Receiver<Input>) -> Vec<Input> {
        let mut got = Vec::new();
        loop {
            match rx.recv_timeout(Duration::from_secs(5)) {
                Ok(input) => got.push(input),
                Err(mpsc::RecvTimeoutError::Disconnected) => return got,
                Err(mpsc::RecvTimeoutError::Timeout) => panic!("still sending: {got:?}"),
            }
            assert!(got.len() <= 10, "the reader never stops: {:?}", &got[..3]);
        }
    }

    #[test]
    fn the_key_reader_sends_each_line_then_how_the_keys_ended_and_stops() {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || console::read_keys(Cursor::new("a\nb"), &tx));
        assert_eq!(drained(&rx), vec![line("a\n"), line("b"), Input::End]);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || console::read_keys(BufReader::new(Failing), &tx));
        assert_eq!(drained(&rx), vec![Input::ReadError("tty gone".to_owned())]);
    }
}
