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
    use std::io::BufRead;
    use std::sync::Arc;
    use std::time::Duration;

    use rikuri_control::console::{self, JoinLink};
    use rikuri_control::join_desk::{self, JoinDesk, Screen};
    use rikuri_control::state::StateDir;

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
}
