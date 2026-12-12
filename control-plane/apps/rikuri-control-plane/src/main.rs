//! The control plane daemon. Serves the API over TLS (and, if configured, the
//! CA certificate and a redirect in the clear) until SIGTERM or SIGINT, and
//! offers two console subcommands: `rearm-claim`, and `claim-screen`, the
//! claim screen on `tty2` (stage 1 change 5c.1); and `smoke`, the smoke run
//! against the daemon its environment names (B1; the image's weekly
//! `rikuri-smoke.timer`). Logs go to stderr (the
//! journal, under systemd), filtered by `RUST_LOG` (default `info`).
//!
//! Environment: `RIKURI_LISTEN` (HTTPS, default `127.0.0.1:8443`),
//! `RIKURI_HTTP_LISTEN` (plain, off unless set), `RIKURI_NAMES` (the node's
//! extra names, comma-separated; `localhost` is always one, and the node's own
//! `<hostname>.local` is read from `/etc/hostname`), `RIKURI_STATE_DIR`
//! (default `/var/lib/rikuri/control-plane`).

use std::error::Error;
use std::io::{BufRead, Write};
use std::process::ExitCode;

use rikuri_control::config::{Config, ConfigError};
use rikuri_control::state::StateDir;
use rikuri_control::status::{self, Started};
use rikuri_control::{
    address, api_router, boot, claim, console, heartbeat, identity, join_desk, key_lost, node_key,
    owner, plain_router, serve_plain, serve_tls_with_join, smoke,
};
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tracing::{error, info};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::LevelFilter;

const USAGE: &str = "usage: rikuri-control-plane             serve (the default)\n       rikuri-control-plane rearm-claim   arm a new claim code at the console\n       rikuri-control-plane claim-screen  the claim screen (its unit runs it on tty2)\n       rikuri-control-plane smoke         probe the running daemon (its timer runs it weekly)\n";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    match (args.next().as_deref(), args.next()) {
        (None, _) => daemon(),
        (Some("rearm-claim"), None) => rearm_claim(),
        (Some("claim-screen"), None) => claim_screen(),
        (Some("smoke"), None) => smoke_run(),
        (Some(sub @ ("rearm-claim" | "claim-screen" | "smoke")), Some(extra)) => {
            let _ = write!(
                std::io::stderr(),
                "{sub} takes no argument (got {extra:?})\n{USAGE}"
            );
            ExitCode::from(2)
        }
        (Some(other), _) => {
            let _ = write!(std::io::stderr(), "unknown argument {other:?}\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn daemon() -> ExitCode {
    init_logging();
    match run() {
        Ok(()) => {
            info!("control plane stopped");
            ExitCode::SUCCESS
        }
        Err(e) => {
            error!(error = %e, "control plane cannot continue");
            ExitCode::FAILURE
        }
    }
}

fn init_logging() {
    let filter = EnvFilter::builder()
        .with_default_directive(LevelFilter::INFO.into())
        .from_env();
    let (filter, problem) = match filter {
        Ok(filter) => (filter, None),
        Err(e) => (EnvFilter::new("info"), Some(e)),
    };
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(false)
        .with_writer(std::io::stderr)
        .init();
    if let Some(e) = problem {
        error!(error = %e, "RUST_LOG is not a valid filter; logging at info");
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let config = Config::from_env()?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let mut term = signal(SignalKind::terminate())?;
        let mut int = signal(SignalKind::interrupt())?;
        // #186 H8: with its identity lost the node serves no pages and makes
        // no new CA by itself; it waits for the owner's at the claim screen,
        // then boots again.
        let booted = loop {
            let error = match boot::boot(&config, Started::now(), console::lan_address()) {
                Ok(booted) => break booted,
                Err(e) => e,
            };
            let identity_lost = error.identity_lost().map(str::to_owned);
            let key_lost = error.node_key_lost();
            if identity_lost.is_none() && key_lost.is_none() {
                return Err(error.into());
            }
            if let Some(missing) = &identity_lost {
                error!(
                    %missing,
                    "the node's identity is lost: it serves no pages and makes no new CA by itself; \
                     the owner makes one at the claim screen (Ctrl+Alt+F2)"
                );
            }
            // Household task 3 (task 2's flagged concern 2): a lost or
            // damaged node key is answered, never a stop that greenboot
            // would count toward a rollback.
            if let Some(wrong) = &key_lost {
                error!(
                    %wrong,
                    "the node key is lost or damaged: the node serves no pages and makes no new \
                     node key by itself; its screen (Ctrl+Alt+F2) says what happened"
                );
            }
            let plain = match config.http {
                Some(addr) => Some(TcpListener::bind(addr).await?),
                None => None,
            };
            let stop = async {
                tokio::select! {
                    _ = term.recv() => info!("SIGTERM received: stopping"),
                    _ = int.recv() => info!("SIGINT received: stopping"),
                }
            };
            let dir = StateDir::open(&config.state_dir)?;
            if identity_lost.is_some() {
                match identity::serve_until_whole(dir, plain, identity::EVERY, stop).await? {
                    identity::Waited::Whole => {}
                    identity::Waited::Stopped => return Ok(()),
                }
            } else {
                match key_lost::serve_until_whole(dir, plain, key_lost::EVERY, stop).await? {
                    key_lost::Waited::Whole | key_lost::Waited::Left => {}
                    key_lost::Waited::Stopped => return Ok(()),
                }
            }
        };
        info!(
            instance = %booted.node.instance_id,
            ca_fingerprint_sha256 = %booted.identity.ca_fingerprint,
            ca_created = booted.identity.ca_created,
            server_certificate_issued = booted.identity.server_issued,
            server_certificate_names = ?booted.identity.server_meta.names,
            node_key_sha256 = %node_key::fingerprint(booted.node_key.public()),
            node_key_made = booted.node_key_made,
            "node identity: compare the fingerprint with the one the browser shows"
        );
        if booted.armed.is_some() {
            // Never the code itself: the journal is kept on disk. The owner
            // gets a code to use from the claim screen at the node, which
            // replaces this one (stage 1 change 5c.1).
            info!(
                "claim code armed and not shown: press Enter on the claim screen at the node \
                 (Ctrl+Alt+F2) for a code to use; it replaces this one"
            );
        }
        let https = TcpListener::bind(config.https).await?;
        let https_bound = https.local_addr()?;
        info!(bound = %https_bound, version = env!("CARGO_PKG_VERSION"), "HTTPS listener: the API");
        let plain = match config.http {
            Some(addr) => {
                let listener = TcpListener::bind(addr).await?;
                info!(bound = %listener.local_addr()?, "plain listener: the CA certificate and a redirect, nothing else");
                Some(listener)
            }
            None => None,
        };

        let (stop, stopped) = tokio::sync::watch::channel(false);
        tokio::spawn(async move {
            tokio::select! {
                _ = term.recv() => info!("SIGTERM received: stopping"),
                _ = int.recv() => info!("SIGINT received: stopping"),
            }
            let _ = stop.send(true);
        });
        let wait = |mut rx: tokio::sync::watch::Receiver<bool>| async move {
            let _ = rx.changed().await;
        };

        // The certificate follows the node's address (5c.2) and its name
        // (5c.4b-1).
        tokio::spawn(address::follow(
            booted.follower.clone(),
            console::lan_address,
            address::EVERY,
            wait(stopped.clone()),
        ));
        // The heartbeat (D22): the next boot dates a power cut from it. It
        // reads the clock through the floor and saves the floor (#186 H6), so
        // a clock moved back is handled within a minute, never written down
        // unhandled, and seen across a reboot.
        let clock_app = booted.app.clone();
        tokio::spawn(heartbeat::keep(
            StateDir::open(&config.state_dir)?,
            move || clock_app.clock_tick(),
            heartbeat::EVERY,
            wait(stopped.clone()),
        ));
        // The join desk (household task 3): the screen asks it for a join
        // code over a socket in the state folder; a host reaches it on the
        // HTTPS port by the join's ALPN protocol.
        // The node's desk: on a node with an owner it arms no code and takes
        // no join, whatever the screen asks.
        let desk_dir = StateDir::open(&config.state_dir)?;
        let console_socket = join_desk::bind_console(&desk_dir)?;
        let desk = join_desk::JoinDesk::for_node(desk_dir, status::unix_now);
        info!(socket = join_desk::SOCKET, "join desk: the screen's socket");
        tokio::spawn(join_desk::serve_console(
            console_socket,
            desk.clone(),
            wait(stopped.clone()),
        ));
        let api = serve_tls_with_join(
            https,
            booted.identity.config.clone(),
            api_router(booted.app.clone()),
            desk,
            wait(stopped.clone()),
        );
        match plain {
            Some(listener) => {
                // The redirect names the port really bound: the configured
                // one may be 0, the system's choice (the smoke run uses it).
                let redirect = serve_plain(
                    listener,
                    plain_router(booted.app.clone(), https_bound.port()),
                    wait(stopped.clone()),
                );
                tokio::try_join!(api, redirect)?;
            }
            None => api.await?,
        }
        Ok::<(), Box<dyn Error>>(())
    })?;
    Ok(())
}

/// The console subcommand: arms a new claim code on an unclaimed node and
/// prints it. Refused once the node is claimed: the owner signs in with the
/// password, and recovery from a lost password is a later, owner-decided path.
fn rearm_claim() -> ExitCode {
    match rearm() {
        Ok(code) => {
            let mut out = std::io::stdout();
            let _ = writeln!(out, "claim code: {}", code.formatted());
            let _ = writeln!(
                out,
                "enter it on the setup page within 24 hours; twenty wrong tries retire it"
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(std::io::stderr(), "rearm-claim: {e}");
            ExitCode::FAILURE
        }
    }
}

fn rearm() -> Result<claim::Code, Box<dyn Error>> {
    let config = Config::from_env()?;
    let dir = StateDir::open(&config.state_dir)?;
    if owner::exists(&dir) {
        return Err("the node is claimed: a claim code cannot be re-armed".into());
    }
    Ok(claim::arm(&dir, status::unix_now().unwrap_or(0))?)
}

/// The smoke run (B1): probes the daemon at the addresses its environment
/// names (on loopback when it listens on every address), with its state
/// folder's CA, and prints one line per check, the configuration the process
/// reports and the result. Exit 0 only when every check passed. It writes
/// nothing; its unit runs it with the file system read-only.
fn smoke_run() -> ExitCode {
    smoke_with(Config::from_env())
}

/// The smoke run with a configuration already read (the tests' entry).
fn smoke_with(config: Result<Config, ConfigError>) -> ExitCode {
    let config = match config {
        Ok(config) => config,
        Err(e) => {
            let _ = writeln!(std::io::stderr(), "smoke: {e}");
            return ExitCode::FAILURE;
        }
    };
    let Some(http) = config.http else {
        let _ = writeln!(
            std::io::stderr(),
            "smoke: RIKURI_HTTP_LISTEN is not set: the plain listener serves the CA the probes trust"
        );
        return ExitCode::FAILURE;
    };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            let _ = writeln!(std::io::stderr(), "smoke: {e}");
            return ExitCode::FAILURE;
        }
    };
    let report = runtime.block_on(smoke::probe(
        smoke::local(config.https),
        smoke::local(http),
        Some(&config.state_dir),
        None,
    ));
    let mut out = std::io::stdout().lock();
    for line in report.lines() {
        let _ = writeln!(out, "{line}");
    }
    let _ = out.flush();
    ExitCode::from(report.exit_code())
}

/// Clears the console and puts the cursor at its top left.
const CLEAR: &str = "\x1b[H\x1b[2J";

/// The claim screen: draws the node's address, the CA fingerprint and the
/// claim state, then waits for a line. Enter (any line) arms a new claim code
/// on an unclaimed node, or a new sign-in pass on a claimed one (#186 H7), and
/// draws again; with the clock unreadable it arms nothing and says why. While
/// the node's identity is lost (#186 H8), only a typed `NEW` does anything: it
/// makes the new CA. On an unclaimed node, a typed `JOIN` asks the daemon's
/// join desk for a join code (household task 3) and shows it, the host's
/// check and how each join ended, until Enter stops joining. It ends when its
/// input ends; its unit starts it again. Never prints a claim code or pass it
/// did not arm itself, nor a join code the daemon did not send it.
fn claim_screen() -> ExitCode {
    let dir = match Config::from_env()
        .map_err(|e| e.to_string())
        .and_then(|config| StateDir::open(&config.state_dir).map_err(|e| e.to_string()))
    {
        Ok(dir) => dir,
        Err(e) => {
            let _ = writeln!(std::io::stderr(), "claim-screen: {e}");
            return ExitCode::FAILURE;
        }
    };
    let (tx, rx) = std::sync::mpsc::channel::<Input>();
    let keys = tx.clone();
    std::thread::spawn(move || read_keys(&keys));
    let mut shown = console::initial(&dir);
    // The open join link, and which link a desk line came from: a line from
    // a link already let go is never shown.
    let mut link: Option<console::JoinLink> = None;
    let mut generation: u64 = 0;
    loop {
        let screen = console::render(
            console::lan_address(),
            &console::ca_fingerprint(&dir),
            &shown,
        );
        let mut out = std::io::stdout().lock();
        if write!(out, "{CLEAR}{screen}")
            .and_then(|()| out.flush())
            .is_err()
        {
            return ExitCode::FAILURE;
        }
        drop(out);
        let Ok(input) = rx.recv() else {
            return ExitCode::FAILURE;
        };
        match input {
            Input::Line(_) if matches!(shown, console::Shown::Left) => {
                // After LEAVE, until the daemon has started over: nothing
                // typed arms or joins anything.
                shown = console::after_left(&dir);
            }
            Input::Line(line) => {
                let joining = link.is_some()
                    || matches!(
                        shown,
                        console::Shown::Join(_) | console::Shown::JoinProblem(_)
                    );
                if joining || console::wants_join(&dir, &line) {
                    // Enter while joining stops it: the link is let go, so
                    // the daemon withdraws the code. JOIN asks again.
                    link = None;
                    generation += 1;
                    shown = if console::wants_join(&dir, &line) {
                        match console::JoinLink::open(&dir) {
                            Ok((opened, reader)) => {
                                link = Some(opened);
                                let desk = tx.clone();
                                let id = generation;
                                std::thread::spawn(move || read_desk(reader, id, &desk));
                                // The code arrives in a moment, or a refusal.
                                console::initial(&dir)
                            }
                            Err(e) => console::Shown::JoinProblem(format!(
                                "the control plane's join desk could not be reached: {e}"
                            )),
                        }
                    } else {
                        console::initial(&dir)
                    };
                } else {
                    shown = match status::unix_now() {
                        Some(now) => console::line(&dir, &line, now),
                        None => console::Shown::Problem(
                            "the node's clock cannot be read: no code would work".to_owned(),
                        ),
                    }
                }
            }
            Input::Desk(id, line) if id == generation && link.is_some() => {
                shown = match join_desk::Screen::parse(&line) {
                    Some(screen) => console::on_desk(shown, screen),
                    None => console::Shown::JoinProblem(format!(
                        "the control plane sent a line this screen does not know: {line:?}"
                    )),
                };
            }
            Input::DeskGone(id, why) if id == generation && link.is_some() => {
                link = None;
                shown = console::Shown::JoinProblem(format!(
                    "the control plane closed the join ({why}); the code no longer works"
                ));
            }
            // From a link already let go.
            Input::Desk(..) | Input::DeskGone(..) => {}
            Input::End => return ExitCode::SUCCESS,
            Input::ReadError(e) => {
                let _ = writeln!(std::io::stderr(), "claim-screen: reading the console: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
}

/// What the claim screen waits for: a key line, or a line from the join desk.
enum Input {
    Line(String),
    End,
    ReadError(String),
    Desk(u64, String),
    DeskGone(u64, String),
}

fn read_keys(tx: &std::sync::mpsc::Sender<Input>) {
    let stdin = std::io::stdin();
    loop {
        let mut line = String::new();
        let input = match stdin.lock().read_line(&mut line) {
            Ok(0) => Input::End,
            Ok(_) => Input::Line(line),
            Err(e) => Input::ReadError(e.to_string()),
        };
        let last = !matches!(input, Input::Line(_));
        if tx.send(input).is_err() || last {
            return;
        }
    }
}

fn read_desk(
    mut reader: std::io::BufReader<std::os::unix::net::UnixStream>,
    id: u64,
    tx: &std::sync::mpsc::Sender<Input>,
) {
    loop {
        let mut line = String::new();
        let input = match reader.read_line(&mut line) {
            Ok(0) => Input::DeskGone(id, "it ended the connection".to_owned()),
            Ok(_) => Input::Desk(id, line),
            Err(e) => Input::DeskGone(id, e.to_string()),
        };
        let last = matches!(input, Input::DeskGone(..));
        if tx.send(input).is_err() || last {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::ffi::OsString;
    use std::net::TcpListener;

    use super::*;

    /// A loopback address nothing listens on: bound, then released.
    fn closed() -> String {
        TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .to_string()
    }

    fn config(vars: &[(&str, String)]) -> Result<Config, ConfigError> {
        let vars: HashMap<String, OsString> = vars
            .iter()
            .map(|(k, v)| ((*k).to_owned(), OsString::from(v)))
            .collect();
        Config::from_vars(|var| vars.get(var).cloned())
    }

    /// B1 repair 2 (verifier round-2 finding 13): a failed run exits 1, so
    /// the weekly unit is left failed. A passing run's 0 is
    /// `Report::exit_code`'s, held by the library's healthy-node tests.
    #[test]
    fn a_failed_smoke_run_exits_one() {
        let state = std::env::temp_dir().join("rikuri-smoke-exit-test-not-made");
        let nothing = config(&[
            ("RIKURI_LISTEN", closed()),
            ("RIKURI_HTTP_LISTEN", closed()),
            ("RIKURI_STATE_DIR", state.display().to_string()),
        ]);
        assert_eq!(smoke_with(nothing), ExitCode::from(1));
        assert!(!state.exists(), "the smoke run writes nothing");
        let no_plain = config(&[("RIKURI_LISTEN", closed())]);
        assert_eq!(smoke_with(no_plain), ExitCode::FAILURE);
        let bad = config(&[("RIKURI_LISTEN", "not an address".to_owned())]);
        assert!(bad.is_err());
        assert_eq!(smoke_with(bad), ExitCode::FAILURE);
    }

    /// The subcommand's own entry: the test process names no plain listener
    /// (nothing sets `RIKURI_HTTP_LISTEN` for `cargo test`), so the run
    /// refuses and exits 1 rather than reporting success.
    #[test]
    fn the_smoke_subcommand_fails_without_its_environment() {
        assert_eq!(smoke_run(), ExitCode::FAILURE);
    }
}
