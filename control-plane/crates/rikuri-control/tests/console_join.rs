//! The claim screen's side of the join desk (household task 3; the owner's
//! answer 1a of 2026-12-11): `console::JoinLink`, blocking as the screen is,
//! against the daemon's real socket server; the code held while the link
//! stays open and withdrawn when it is dropped; no daemon is a visible error.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

mod common;

// The tests sit in a `#[cfg(test)]` module so that clippy.toml's
// `allow-unwrap-in-tests` covers their helpers too, with no `#[allow]`.
#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Cursor};
    use std::sync::Arc;
    use std::sync::mpsc;
    use std::time::Duration;

    use rikuri_control::console::{
        self, ClaimLoop, Fingerprint, Input, JoinLink, JoinView, Next, Shown, render, wants_drill,
    };
    use rikuri_control::join_desk::{self, JoinDesk, Screen};
    use rikuri_control::state::StateDir;
    use rikuri_control::{boot, claim, household, identity, key_lost, owner};

    use super::common::Scratch;

    fn clock() -> Option<u64> {
        Some(1_800_000_000)
    }

    /// The daemon's socket server on its own runtime thread, as the daemon
    /// runs it beside the screen's process.
    fn daemon(dir: &StateDir) -> (Arc<JoinDesk>, tokio::runtime::Runtime) {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let desk = JoinDesk::new(clock);
        let listener = {
            let _guard = runtime.enter();
            join_desk::bind_console(dir).unwrap()
        };
        runtime.spawn(join_desk::serve_console(
            listener,
            desk.clone(),
            std::future::pending(),
        ));
        (desk, runtime)
    }

    fn wait_until(desk: &JoinDesk, armed: bool) {
        for _ in 0..100 {
            if desk.armed() == armed {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("the desk never became armed={armed}");
    }

    #[test]
    fn the_screen_gets_a_code_holds_it_and_withdraws_it_by_letting_go() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let (desk, _runtime) = daemon(&dir);
        let (link, mut lines) = JoinLink::open(&dir).unwrap();
        lines
            .get_ref()
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut line = String::new();
        lines.read_line(&mut line).unwrap();
        let Some(Screen::Code(code)) = Screen::parse(&line) else {
            panic!("not a code: {line:?}")
        };
        assert_eq!(code.len(), 9);
        assert!(desk.armed());
        let shown = console::on_desk(console::Shown::Prompt, Screen::Code(code.clone()));
        let console::Shown::Join(view) = shown else {
            panic!("not the join screen")
        };
        assert_eq!(view.code, code);
        // Letting go of the link withdraws the code even while the reader
        // (a clone of the socket, on the screen's reader thread) lives on.
        drop(link);
        wait_until(&desk, false);
        let mut rest = String::new();
        assert_eq!(lines.read_line(&mut rest).unwrap(), 0, "{rest:?}");
        drop(lines);
    }

    #[test]
    fn with_no_daemon_the_link_fails_and_says_why() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let error = JoinLink::open(&dir).err().unwrap();
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "{error}");
    }

    // ---- the claim screen's loop (console::ClaimLoop) ----------------------
    // CI's mutants on 9f070b3 found its decisions untested while they sat in
    // main.rs; these reach each one.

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

    // ---- DRILL (owner directive 4, 2026-12-11) ------------------------------
    // One test reaches counted_drill, so its count is this test's alone.

    #[test]
    fn drill_starts_the_unit_once_and_arms_nothing() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let (tx, _rx) = mpsc::channel();
        let mut screen = ClaimLoop::new(dir.clone(), tx, clock, counted_drill);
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
        assert!(!screen.linked());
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
        let (tx, _rx) = mpsc::channel();
        let mut screen = ClaimLoop::new(dir.clone(), tx, clock, refused_drill);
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

    #[test]
    fn drill_while_joining_or_with_the_identity_lost_starts_nothing() {
        // Joining: the line ends the join, as any line does.
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let (tx, _rx) = mpsc::channel();
        let mut screen = ClaimLoop::new(dir.clone(), tx, clock, no_drill);
        screen.step(line("JOIN"));
        assert!(matches!(screen.shown(), Shown::JoinProblem(_)));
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

    fn next(rx: &mpsc::Receiver<Input>) -> Input {
        rx.recv_timeout(Duration::from_secs(5))
            .expect("no input within 5 s")
    }

    fn line(text: &str) -> Input {
        Input::Line(text.to_owned())
    }

    #[test]
    fn only_the_open_links_lines_are_shown_and_enter_stops_joining() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let (desk, _runtime) = daemon(&dir);
        let (tx, rx) = mpsc::channel();
        let mut screen = ClaimLoop::new(dir.clone(), tx, clock, no_drill);
        assert!(matches!(screen.shown(), Shown::Prompt));
        assert_eq!(screen.step(line("join\n")), Next::Draw);
        assert!(screen.linked());
        let Input::Desk(first, code_line) = next(&rx) else {
            panic!("no desk line")
        };
        assert!(code_line.starts_with("code "), "{code_line:?}");
        screen.step(Input::Desk(first, code_line.clone()));
        let Shown::Join(view) = screen.shown() else {
            panic!("the code was not shown: {:?}", screen.shown())
        };
        assert_eq!(format!("code {}\n", view.code), code_line);
        // Enter while joining lets the link go: the daemon withdraws the
        // code, and no claim code is armed.
        screen.step(line("\n"));
        assert!(!screen.linked());
        assert!(
            matches!(screen.shown(), Shown::Prompt),
            "{:?}",
            screen.shown()
        );
        wait_until(&desk, false);
        let gone = next(&rx);
        assert!(
            matches!(&gone, Input::DeskGone(id, _) if *id == first),
            "{gone:?}"
        );
        screen.step(gone);
        assert!(
            matches!(screen.shown(), Shown::Prompt),
            "{:?}",
            screen.shown()
        );
        // JOIN again: a new link, with its own tag.
        screen.step(line("JOIN"));
        assert!(screen.linked());
        let second = next(&rx);
        let Input::Desk(second_id, _) = &second else {
            panic!("{second:?}")
        };
        assert_ne!(*second_id, first, "both links carry the same tag");
        let second_id = *second_id;
        // The first link's lines, arriving late, are not shown and do not
        // end the open link.
        screen.step(Input::Desk(first, code_line));
        assert!(
            matches!(screen.shown(), Shown::Prompt),
            "{:?}",
            screen.shown()
        );
        screen.step(Input::DeskGone(first, "late".to_owned()));
        assert!(screen.linked(), "a late end let the open link go");
        assert!(
            matches!(screen.shown(), Shown::Prompt),
            "{:?}",
            screen.shown()
        );
        screen.step(second);
        assert!(
            matches!(screen.shown(), Shown::Join(_)),
            "{:?}",
            screen.shown()
        );
        // A line the screen does not know is shown as a problem.
        screen.step(Input::Desk(second_id, "nonsense\n".to_owned()));
        let Shown::JoinProblem(why) = screen.shown() else {
            panic!("{:?}", screen.shown())
        };
        assert!(why.contains("does not know"), "{why}");
        // The open link's end is shown, and lets it go.
        screen.step(Input::DeskGone(
            second_id,
            "it ended the connection".to_owned(),
        ));
        assert!(!screen.linked());
        let Shown::JoinProblem(why) = screen.shown() else {
            panic!("{:?}", screen.shown())
        };
        assert!(
            why.contains("closed the join (it ended the connection)"),
            "{why}"
        );
        // Enter on that problem goes back to the prompt; nothing armed.
        screen.step(line("\n"));
        assert!(
            matches!(screen.shown(), Shown::Prompt),
            "{:?}",
            screen.shown()
        );
        assert!(!dir.exists(claim::FILE), "a claim code was armed");
    }

    #[test]
    fn join_with_no_daemon_says_why_and_enter_then_arms_nothing() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let (tx, _rx) = mpsc::channel();
        let mut screen = ClaimLoop::new(dir.clone(), tx, clock, no_drill);
        screen.step(line(" Join \n"));
        assert!(!screen.linked());
        let Shown::JoinProblem(why) = screen.shown() else {
            panic!("{:?}", screen.shown())
        };
        assert!(why.contains("join desk could not be reached"), "{why}");
        screen.step(line("\n"));
        assert!(
            matches!(screen.shown(), Shown::Prompt),
            "{:?}",
            screen.shown()
        );
        assert!(!dir.exists(claim::FILE), "a claim code was armed");
        // Not joining, Enter arms a claim code as before.
        screen.step(line("\n"));
        assert!(
            matches!(screen.shown(), Shown::Code(_)),
            "{:?}",
            screen.shown()
        );
    }

    #[test]
    fn with_the_clock_unreadable_enter_arms_nothing_and_says_why() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let (tx, _rx) = mpsc::channel();
        let mut screen = ClaimLoop::new(dir.clone(), tx, no_clock, no_drill);
        screen.step(line("\n"));
        let Shown::Problem(why) = screen.shown() else {
            panic!("{:?}", screen.shown())
        };
        assert!(why.contains("clock cannot be read"), "{why}");
        assert!(!dir.exists(claim::FILE));
    }

    #[test]
    fn after_leave_nothing_typed_joins_or_arms_until_the_daemon_started_over() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        dir.write(owner::FILE, b"{}").unwrap();
        dir.write(household::FILE, b"{}").unwrap();
        key_lost::mark_lost(&dir, "node-key.der is missing").unwrap();
        let (tx, _rx) = mpsc::channel();
        let mut screen = ClaimLoop::new(dir.clone(), tx, clock, no_drill);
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
            assert!(!screen.linked());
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
        let (tx, _rx) = mpsc::channel();
        let mut screen = ClaimLoop::new(dir, tx, clock, no_drill);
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

    #[test]
    fn the_desk_reader_tags_each_line_then_says_how_the_link_ended_and_stops() {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            console::read_desk(Cursor::new("code 1234-5678\nproven\n"), 7, &tx);
        });
        assert_eq!(
            drained(&rx),
            vec![
                Input::Desk(7, "code 1234-5678\n".to_owned()),
                Input::Desk(7, "proven\n".to_owned()),
                Input::DeskGone(7, "it ended the connection".to_owned()),
            ]
        );
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || console::read_desk(BufReader::new(Failing), 7, &tx));
        assert_eq!(
            drained(&rx),
            vec![Input::DeskGone(7, "tty gone".to_owned())]
        );
    }

    // CI's mutant in render_join (`&&` -> `||`, on 9f070b3): only six digits
    // are split into two groups; any other check is shown as it came.
    #[test]
    fn only_a_six_digit_check_is_shown_in_two_groups() {
        let shown = |check: &str| {
            console::render(
                None,
                &console::Fingerprint::NotYet,
                &Shown::Join(JoinView {
                    code: "1234-5678".to_owned(),
                    check: Some(check.to_owned()),
                    outcome: None,
                }),
            )
        };
        assert!(shown("123456").contains("Check:  123 456\n"));
        assert!(
            shown("12345").contains("Check:  12345\n"),
            "{}",
            shown("12345")
        );
        assert!(shown("12345a").contains("Check:  12345a\n"));
    }

    // ---- part 5c (a): the household name taken, or not -------------------

    #[test]
    fn the_name_not_taken_is_a_line_of_its_own_with_the_name_and_why() {
        let unnamed = Screen::Unnamed("kitchen".to_owned(), "no bus: refused".to_owned());
        assert_eq!(unnamed.line(), "unnamed kitchen no bus: refused");
        assert_eq!(
            Screen::parse("unnamed kitchen no bus: refused\n"),
            Some(unnamed)
        );
        assert_eq!(Screen::parse("unnamed kitchen"), None, "a why is required");
    }

    // Hand mutant 97e (`unnamed` shown as joined) survived the first tests.
    #[test]
    fn the_name_not_taken_reaches_the_join_screen_with_its_reason() {
        let joining = Shown::Join(JoinView {
            code: "1234-5678".to_owned(),
            check: Some("123456".to_owned()),
            outcome: Some(console::JoinOutcome::Proven),
        });
        let shown = console::on_desk(
            joining,
            Screen::Unnamed("kitchen".to_owned(), "the bus refused".to_owned()),
        );
        let Shown::Join(view) = shown else {
            panic!("{shown:?}")
        };
        assert_eq!(
            view.outcome,
            Some(console::JoinOutcome::Unnamed(
                "kitchen".to_owned(),
                "the bus refused".to_owned()
            ))
        );
        // With no code on the screen it is a problem, never a join.
        let lost = console::on_desk(
            Shown::Prompt,
            Screen::Unnamed("kitchen".to_owned(), "the bus refused".to_owned()),
        );
        assert!(matches!(lost, Shown::JoinProblem(_)), "{lost:?}");
    }

    #[test]
    fn after_joining_the_screen_says_so_with_or_without_the_name() {
        let shown = |outcome: console::JoinOutcome| {
            console::render(
                None,
                &console::Fingerprint::NotYet,
                &Shown::Join(JoinView {
                    code: "1234-5678".to_owned(),
                    check: Some("123456".to_owned()),
                    outcome: Some(outcome),
                }),
            )
        };
        let unnamed = shown(console::JoinOutcome::Unnamed(
            "kitchen".to_owned(),
            "the bus refused".to_owned(),
        ));
        assert!(unnamed.contains("its name there is kitchen."), "{unnamed}");
        assert!(
            unnamed.contains("keeps its present one: the bus refused"),
            "{unnamed}"
        );
        for screen in [
            unnamed,
            shown(console::JoinOutcome::Joined("kitchen".to_owned())),
        ] {
            assert!(
                screen.contains("Press Enter for this node's own screen."),
                "{screen}"
            );
            assert!(!screen.contains("stop joining"), "{screen}");
        }
        let joining = shown(console::JoinOutcome::Proven);
        assert!(joining.contains("Press Enter to stop joining"), "{joining}");
    }

    #[test]
    fn the_join_closed_after_an_install_keeps_saying_the_node_joined() {
        for outcome in ["joined kitchen\n", "unnamed kitchen the bus refused\n"] {
            let scratch = Scratch::new();
            let dir = StateDir::open(&scratch.0).unwrap();
            let (_desk, _runtime) = daemon(&dir);
            let (tx, rx) = mpsc::channel();
            let mut screen = ClaimLoop::new(dir.clone(), tx, clock, no_drill);
            screen.step(line("JOIN\n"));
            let Input::Desk(id, code) = next(&rx) else {
                panic!("no desk line")
            };
            screen.step(Input::Desk(id, code));
            screen.step(Input::Desk(id, outcome.to_owned()));
            screen.step(Input::DeskGone(id, "it ended the connection".to_owned()));
            assert!(!screen.linked());
            let Shown::Join(view) = screen.shown() else {
                panic!("{outcome:?}: {:?}", screen.shown())
            };
            assert!(
                matches!(
                    view.outcome,
                    Some(console::JoinOutcome::Joined(_) | console::JoinOutcome::Unnamed(..))
                ),
                "{outcome:?}: {view:?}"
            );
            // Enter: the node's own screen.
            screen.step(line("\n"));
            assert!(
                matches!(screen.shown(), Shown::Prompt),
                "{:?}",
                screen.shown()
            );
        }
    }

    // CI's mutant in bind_console (the NotFound guard -> true, on 9f070b3):
    // only a missing leftover is passed over; any other failure to remove
    // it is the error returned, not a later bind's.
    #[test]
    fn a_leftover_that_cannot_be_removed_is_the_error_returned() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        std::fs::create_dir(dir.path(join_desk::SOCKET)).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let _guard = runtime.enter();
        let error = join_desk::bind_console(&dir).err().unwrap();
        assert_eq!(error.kind(), std::io::ErrorKind::IsADirectory, "{error}");
    }
}
