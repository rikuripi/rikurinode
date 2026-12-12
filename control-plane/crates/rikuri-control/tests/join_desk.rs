//! The new node's join desk (household plan P4; the owner's answers 1a and 2A
//! of 2026-12-11): a code armed for the screen over the Unix socket, held only
//! while the screen holds the socket, one join at a time, and each check and
//! refusal sent to the screen.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

mod common;

// The tests sit in a `#[cfg(test)]` module so that clippy.toml's
// `allow-unwrap-in-tests` covers their helpers too, with no `#[allow]`.
#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use rikuri_control::join::Code;
    use rikuri_control::join_desk::{self, DeskError, JoinDesk, Screen, Ticket};
    use rikuri_control::join_link::{self, LinkError};
    use rikuri_control::state::StateDir;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

    use super::common::Scratch;

    fn clock() -> Option<u64> {
        Some(1_800_000_000)
    }

    fn no_clock() -> Option<u64> {
        None
    }

    fn code_of(ticket: &mut Ticket) -> Code {
        match ticket.screen.try_recv().unwrap() {
            Screen::Code(text) => Code::parse(&text).unwrap(),
            other => panic!("expected the code first, got {other:?}"),
        }
    }

    /// The host's side over an in-memory pipe, with `typed` as the code.
    async fn join(
        desk: &Arc<JoinDesk>,
        typed: &Code,
    ) -> (
        Result<rikuri_control::join::SessionKey, LinkError>,
        Result<rikuri_control::join::SessionKey, DeskError>,
        Option<String>,
    ) {
        let (mut a, mut b) = tokio::io::duplex(8192);
        let seen = Arc::new(std::sync::Mutex::new(None));
        let seen2 = seen.clone();
        // Each side owns its end, so it closes when that side is done, as a
        // real connection does.
        let host = async move {
            join_link::host(&mut a, [7; 48], typed, move |check| {
                *seen2.lock().unwrap() = Some(check.to_string());
                async { true }
            })
            .await
        };
        let joiner = async move { desk.serve(&mut b, [7; 48]).await };
        let (h, j) = tokio::join!(host, joiner);
        let check = seen.lock().unwrap().clone();
        (h, j, check)
    }

    #[tokio::test]
    async fn an_armed_code_joins_once_and_the_screen_sees_the_check_then_proven() {
        let desk = JoinDesk::new(clock);
        let mut ticket = desk.arm().unwrap();
        let code = code_of(&mut ticket);
        let (host, joiner, check) = join(&desk, &code).await;
        assert!(host.is_ok() && joiner.is_ok(), "{host:?} {joiner:?}");
        let check = check.unwrap();
        assert_eq!(check.len(), 6);
        assert_eq!(ticket.screen.try_recv().unwrap(), Screen::Check(check));
        assert_eq!(ticket.screen.try_recv().unwrap(), Screen::Proven);
        // The code is used: a second join with it is refused.
        let (host, joiner, _) = join(&desk, &code).await;
        assert_eq!(host.err(), Some(LinkError::Refused));
        assert!(matches!(joiner, Err(DeskError::Link(_))));
    }

    #[tokio::test]
    async fn a_wrong_code_is_refused_on_the_screen_with_the_tries_left() {
        let desk = JoinDesk::new(clock);
        let mut ticket = desk.arm().unwrap();
        let right = code_of(&mut ticket);
        let wrong = if right == Code::parse("00000000").unwrap() {
            Code::parse("11111111").unwrap()
        } else {
            Code::parse("00000000").unwrap()
        };
        let (host, joiner, _) = join(&desk, &wrong).await;
        assert_eq!(host.err(), Some(LinkError::Refused));
        assert!(matches!(joiner, Err(DeskError::Link(_))));
        assert!(matches!(
            ticket.screen.try_recv().unwrap(),
            Screen::Check(_)
        ));
        assert_eq!(
            ticket.screen.try_recv().unwrap(),
            Screen::Refused("the code is wrong; 4 tries left".to_owned())
        );
    }

    #[tokio::test]
    async fn nothing_joins_without_an_armed_code() {
        let desk = JoinDesk::new(clock);
        assert!(!desk.armed());
        let any = Code::parse("12345678").unwrap();
        let (host, joiner, check) = join(&desk, &any).await;
        assert_eq!(joiner.err(), Some(DeskError::NotArmed));
        assert!(host.is_err());
        assert_eq!(check, None, "no check without a code");
    }

    #[tokio::test]
    async fn dropping_the_ticket_withdraws_the_code() {
        let desk = JoinDesk::new(clock);
        let mut ticket = desk.arm().unwrap();
        let code = code_of(&mut ticket);
        assert!(desk.armed());
        drop(ticket);
        assert!(!desk.armed());
        let (_, joiner, _) = join(&desk, &code).await;
        assert_eq!(joiner.err(), Some(DeskError::NotArmed));
    }

    #[tokio::test]
    async fn a_new_code_replaces_the_old_one_and_the_old_ticket_withdraws_nothing() {
        let desk = JoinDesk::new(clock);
        let mut old = desk.arm().unwrap();
        let old_code = code_of(&mut old);
        let mut new = desk.arm().unwrap();
        let new_code = code_of(&mut new);
        drop(old);
        assert!(
            desk.armed(),
            "the old ticket must not withdraw the new code"
        );
        if old_code != new_code {
            let (host, _, _) = join(&desk, &old_code).await;
            assert_eq!(host.err(), Some(LinkError::Refused));
        }
        let (host, joiner, _) = join(&desk, &new_code).await;
        // The old code's wrong try counted against the new gate at most once;
        // the right code still joins.
        assert!(host.is_ok() && joiner.is_ok(), "{host:?} {joiner:?}");
    }

    #[tokio::test]
    async fn a_second_join_while_one_runs_is_refused_and_shown() {
        let desk = JoinDesk::new(clock);
        let mut ticket = desk.arm().unwrap();
        let code = code_of(&mut ticket);
        // The first join waits at the owner's confirmation.
        let (mut a, mut b) = tokio::io::duplex(8192);
        let (release, wait) = tokio::sync::oneshot::channel::<()>();
        let host = tokio::spawn(async move {
            join_link::host(&mut a, [7; 48], &code, |_| async {
                let _ = wait.await;
                true
            })
            .await
        });
        let desk2 = desk.clone();
        let first = tokio::spawn(async move { desk2.serve(&mut b, [7; 48]).await });
        // Wait until the first join shows its check.
        let check = tokio::time::timeout(Duration::from_secs(5), ticket.screen.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(check, Screen::Check(_)), "{check:?}");
        let (_c, mut d) = tokio::io::duplex(8192);
        assert_eq!(
            desk.serve(&mut d, [9; 48]).await.err(),
            Some(DeskError::Busy)
        );
        assert_eq!(
            ticket.screen.try_recv().unwrap(),
            Screen::Refused(
                "another node tried to join while a join was running: it was refused".to_owned()
            )
        );
        release.send(()).unwrap();
        assert!(host.await.unwrap().is_ok());
        assert!(first.await.unwrap().is_ok());
        assert_eq!(ticket.screen.try_recv().unwrap(), Screen::Proven);
    }

    #[tokio::test]
    async fn an_unreadable_clock_arms_no_code() {
        let desk = JoinDesk::new(no_clock);
        assert_eq!(desk.arm().err(), Some(DeskError::Clock));
        assert!(!desk.armed());
    }

    #[test]
    fn the_screen_lines_round_trip() {
        for screen in [
            Screen::Code("1234-5678".to_owned()),
            Screen::Check("012345".to_owned()),
            Screen::Refused("this code has expired".to_owned()),
            Screen::Proven,
        ] {
            let line = screen.line();
            assert_eq!(Screen::parse(&format!("{line}\n")), Some(screen));
        }
        assert_eq!(
            Screen::Code("1234-5678".to_owned()).line(),
            "code 1234-5678"
        );
        assert_eq!(Screen::Check("012345".to_owned()).line(), "check 012345");
        assert_eq!(Screen::Refused("x y".to_owned()).line(), "refused x y");
        assert_eq!(Screen::Proven.line(), "proven");
        assert_eq!(Screen::parse("hello there"), None);
        assert_eq!(Screen::parse("proven extra"), None);
    }

    #[test]
    fn every_desk_error_says_what_happened() {
        for (error, text) in [
            (
                DeskError::NotArmed,
                "no join code is shown on this node's screen",
            ),
            (
                DeskError::Busy,
                "another node is joining: try again when it ends",
            ),
            (DeskError::Clock, "this node's clock could not be read"),
            (DeskError::Random, "the system's random source failed"),
            (
                DeskError::Link(LinkError::Timeout),
                "the other node did not answer in time",
            ),
        ] {
            assert_eq!(error.to_string(), text);
        }
    }

    async fn next_line(reader: &mut tokio::io::BufReader<tokio::net::UnixStream>) -> Screen {
        let mut line = String::new();
        tokio::time::timeout(Duration::from_secs(5), reader.read_line(&mut line))
            .await
            .unwrap()
            .unwrap();
        Screen::parse(&line).unwrap_or_else(|| panic!("not a screen line: {line:?}"))
    }

    async fn wait_until(desk: &JoinDesk, armed: bool) {
        for _ in 0..100 {
            if desk.armed() == armed {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the desk never became armed={armed}");
    }

    #[tokio::test]
    async fn the_screen_asks_over_the_socket_and_holds_the_code_while_it_stays() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        // A leftover socket file from a crash is replaced.
        std::fs::write(dir.path(join_desk::SOCKET), b"stale").unwrap();
        let listener = join_desk::bind_console(&dir).unwrap();
        // Only the daemon's own user may ask for a code, whatever the umask.
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.path(join_desk::SOCKET))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        let desk = JoinDesk::new(clock);
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::spawn(join_desk::serve_console(listener, desk.clone(), async {
            let _ = stopped.await;
        }));
        let mut screen = join_desk::ask(&scratch.0).await.unwrap();
        let Screen::Code(text) = next_line(&mut screen).await else {
            panic!("no code")
        };
        let code = Code::parse(&text).unwrap();
        assert_eq!(text, code.display());
        assert!(desk.armed());
        let (host, joiner, check) = join(&desk, &code).await;
        assert!(host.is_ok() && joiner.is_ok());
        assert_eq!(next_line(&mut screen).await, Screen::Check(check.unwrap()));
        assert_eq!(next_line(&mut screen).await, Screen::Proven);
        // The screen going away withdraws the code.
        drop(screen);
        wait_until(&desk, false).await;
        stop.send(()).unwrap();
        server.await.unwrap();
    }

    #[tokio::test]
    async fn the_socket_refuses_anything_but_join_and_arms_nothing() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let listener = join_desk::bind_console(&dir).unwrap();
        let desk = JoinDesk::new(clock);
        let server = tokio::spawn(join_desk::serve_console(
            listener,
            desk.clone(),
            std::future::pending(),
        ));
        for request in [&b"HELLO\n"[..], b"JOIN NOW PLEASE!!\n", b"\n"] {
            let mut stream = tokio::net::UnixStream::connect(dir.path(join_desk::SOCKET))
                .await
                .unwrap();
            stream.write_all(request).await.unwrap();
            let mut reader = tokio::io::BufReader::new(stream);
            assert_eq!(
                next_line(&mut reader).await,
                Screen::Refused("unknown request".to_owned()),
                "{request:?}"
            );
            assert!(!desk.armed());
        }
        // A request longer than the cap, with no newline, is refused at the
        // cap rather than read without end.
        let mut stream = tokio::net::UnixStream::connect(dir.path(join_desk::SOCKET))
            .await
            .unwrap();
        stream.write_all(&[b'J'; 64]).await.unwrap();
        let mut reader = tokio::io::BufReader::new(stream);
        assert_eq!(
            next_line(&mut reader).await,
            Screen::Refused("unknown request".to_owned())
        );
        assert!(!desk.armed());
        // Lower case and spaces around it are the same word.
        let mut stream = tokio::net::UnixStream::connect(dir.path(join_desk::SOCKET))
            .await
            .unwrap();
        stream.write_all(b" join \n").await.unwrap();
        let mut reader = tokio::io::BufReader::new(stream);
        assert!(matches!(next_line(&mut reader).await, Screen::Code(_)));
        assert!(desk.armed());
        server.abort();
    }

    // A node with an owner joins no household: its desk arms no code, and a
    // code armed before the owner claimed the node takes no join. The screen
    // offers JOIN only on an unclaimed node; this is the daemon's own refusal.
    #[tokio::test]
    async fn a_claimed_node_arms_no_code_and_takes_no_join() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let desk = JoinDesk::for_node(dir.clone(), clock, scratch.0.with_extension("bus"));
        let mut early = desk.arm().unwrap();
        let code = code_of(&mut early);
        rikuri_control::owner::set_password(&dir, "a long owner password", 1_800_000_000).unwrap();
        assert_eq!(desk.arm().err(), Some(DeskError::Claimed));
        let (host, joiner, check) = join(&desk, &code).await;
        assert_eq!(joiner.err(), Some(DeskError::Claimed));
        assert!(host.is_err());
        assert_eq!(check, None, "no check on a claimed node");
        assert_eq!(
            early.screen.try_recv().unwrap(),
            Screen::Refused(
                "this node already has an owner, so it cannot join a household".to_owned()
            )
        );
    }

    #[tokio::test]
    async fn the_socket_tells_the_screen_a_claimed_node_joins_nothing() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        rikuri_control::owner::set_password(&dir, "a long owner password", 1_800_000_000).unwrap();
        let listener = join_desk::bind_console(&dir).unwrap();
        let desk = JoinDesk::for_node(dir, clock, scratch.0.with_extension("bus"));
        let server = tokio::spawn(join_desk::serve_console(
            listener,
            desk.clone(),
            std::future::pending(),
        ));
        let mut screen = join_desk::ask(&scratch.0).await.unwrap();
        assert_eq!(
            next_line(&mut screen).await,
            Screen::Refused(
                "this node already has an owner, so it cannot join a household".to_owned()
            )
        );
        assert!(!desk.armed());
        server.abort();
    }

    #[tokio::test]
    async fn the_socket_tells_the_screen_when_no_code_can_be_armed() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let listener = join_desk::bind_console(&dir).unwrap();
        let desk = JoinDesk::new(no_clock);
        let server = tokio::spawn(join_desk::serve_console(
            listener,
            desk.clone(),
            std::future::pending(),
        ));
        let mut screen = join_desk::ask(&scratch.0).await.unwrap();
        assert_eq!(
            next_line(&mut screen).await,
            Screen::Refused("this node's clock could not be read".to_owned())
        );
        server.abort();
    }
}
