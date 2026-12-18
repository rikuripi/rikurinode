//! The control plane daemon. Serves the API over TLS (and, if configured, the
//! CA certificate and a redirect in the clear) until SIGTERM or SIGINT, and
//! offers two console subcommands: `rearm-claim`, and `claim-screen`, the
//! claim screen on `tty1` (stage 1 change 5c.1; owner directive 11); and `smoke`, the smoke run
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
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use std::process::ExitCode;

use rikuri_control::config::{Config, ConfigError};
use rikuri_control::peer_link::PeerDesk;
use rikuri_control::responder::{self, Link, Timing};
use rikuri_control::state::StateDir;
use rikuri_control::status::{self, Started};
use rikuri_control::{
    address, api_router, boot, claim, console, heartbeat, host_loop, hosting, identity, join_desk,
    key_lost, node_key, owner, peer_beat, plain_router, serve_plain, serve_tls_household, smoke,
};
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::LevelFilter;

const USAGE: &str = "usage: rikuri-control-plane             serve (the default)\n       rikuri-control-plane rearm-claim   arm a new claim code at the console\n       rikuri-control-plane claim-screen  the claim screen (its unit runs it on tty1)\n       rikuri-control-plane smoke         probe the running daemon (its timer runs it weekly)\n";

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
        // Household task 3, part 5c (a): after this node installs a
        // household it starts again here, under the household's CA.
        loop {
        // #186 H8: with its identity lost the node serves no pages and makes
        // no new CA by itself; it waits for the owner's at the claim screen,
        // then boots again.
        let booted = loop {
            let error = match boot::boot(&config, Started::now(), console::lan_address()) {
                Ok(booted) => break booted,
                Err(e) => e,
            };
            let Some(lost) = error.lost() else {
                return Err(error.into());
            };
            match &lost {
                boot::Lost::Identity(missing) => error!(
                    %missing,
                    "the node's identity is lost: it serves no pages and makes no new CA by itself; \
                     the owner makes one at the node's screen"
                ),
                // Household task 3 (task 2's flagged concern 2): a lost or
                // damaged node key is answered, never a stop that greenboot
                // would count toward a rollback.
                boot::Lost::NodeKey(wrong) => error!(
                    %wrong,
                    "the node key is lost or damaged: the node serves no pages and makes no new \
                     node key by itself; the node's screen says what happened"
                ),
            }
            let plain = match config.http {
                Some(addr) => Some(TcpListener::bind(addr).await?),
                None => None,
            };
            let stop = wait(stopped.clone());
            let dir = StateDir::open(&config.state_dir)?;
            match lost {
                boot::Lost::Identity(_) => {
                    match identity::serve_until_whole(dir, plain, identity::EVERY, stop).await? {
                        identity::Waited::Whole => {}
                        identity::Waited::Stopped => return Ok(()),
                    }
                }
                boot::Lost::NodeKey(_) => {
                    match key_lost::serve_until_whole(dir, plain, key_lost::EVERY, stop).await? {
                        key_lost::Waited::Whole | key_lost::Waited::Left => {}
                        key_lost::Waited::Stopped => return Ok(()),
                    }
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
                 (the node's screen) for a code to use; it replaces this one"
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

        // This start's servers end when the daemon stops or this node joins
        // a household (`join_desk::until_joined`).
        let (halt, halted) = tokio::sync::watch::channel(false);

        // The certificate follows the node's address (5c.2) and its name
        // (5c.4b-1).
        tokio::spawn(address::follow(
            booted.follower.clone(),
            console::lan_address,
            address::EVERY,
            wait(halted.clone()),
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
            wait(halted.clone()),
        ));
        // The join desk (household task 3): the screen asks it for a join
        // code over a socket in the state folder; a host reaches it on the
        // HTTPS port by the join's ALPN protocol.
        // The node's desk: on a node with an owner it arms no code and takes
        // no join, whatever the screen asks.
        let desk_dir = StateDir::open(&config.state_dir)?;
        let console_socket = join_desk::bind_console(&desk_dir)?;
        let desk = join_desk::JoinDesk::for_node(desk_dir, status::unix_now, config.bus_socket.clone());
        info!(socket = join_desk::SOCKET, "join desk: the screen's socket");
        tokio::spawn(join_desk::serve_console(
            console_socket,
            desk.clone(),
            wait(halted.clone()),
        ));
        let ended = tokio::spawn({
            let desk = desk.clone();
            let stop = wait(stopped.clone());
            async move {
                let ended = join_desk::until_joined(desk, stop).await;
                let _ = halt.send(true);
                ended
            }
        });
        // Household task 4 (P3, P5, P8): the heartbeats on the HTTPS port by
        // their ALPN protocol, the loop that decides whether this node
        // answers rikuri.local and answers it, and the household's page.
        // A node with no ID yet (neither claimed nor joined) takes, sends
        // and hosts nothing until the claim or the join makes one.
        let peers = PeerDesk::for_node(
            StateDir::open(&config.state_dir)?,
            booted.node_key,
            status::unix_now,
        );
        booted.app.serve_household(peers.clone());
        let (hosting, front_door) = tokio::sync::watch::channel(false);
        booted.app.open_front_door(front_door);
        let started = status::unix_now().unwrap_or_else(|| {
            warn!("the clock cannot be read at start: the election does not wait for a host first");
            0
        });
        tokio::spawn(host_loop::run(
            host_loop::Setup {
                desk: peers.clone(),
                started,
                peer_port: https_bound.port(),
                host_of: hosting::local_name,
                own: lan_ipv4,
                links: system_links,
                timing: Timing::RFC,
                tick: host_loop::TICK,
                beat_every: peer_beat::EVERY,
            },
            hosting,
            wait(halted.clone()),
        ));
        let api = serve_tls_household(
            https,
            booted.identity.config.clone(),
            api_router(booted.app.clone()),
            desk,
            peers,
            wait(halted.clone()),
        );
        match plain {
            Some(listener) => {
                // The redirect names the port really bound: the configured
                // one may be 0, the system's choice (the smoke run uses it).
                let redirect = serve_plain(
                    listener,
                    plain_router(booted.app.clone(), https_bound.port()),
                    wait(halted.clone()),
                );
                tokio::try_join!(api, redirect)?;
            }
            None => api.await?,
        }
        match ended.await? {
            join_desk::Ended::Joined(name) => info!(
                name = %name.as_str(),
                "this node joined a household: starting again under the household's CA"
            ),
            join_desk::Ended::Stopped => return Ok::<(), Box<dyn Error>>(()),
        }
        }
    })?;
    Ok(())
}

/// This node's IPv4 address on the LAN, as the claim screen shows it: the
/// one rikuri.local is answered with (IPv6 is not answered, P8).
fn lan_ipv4() -> Option<Ipv4Addr> {
    match console::lan_address() {
        Some(IpAddr::V4(a)) => Some(a),
        _ => None,
    }
}

/// The links rikuri.local is answered on: `mdns-links`'s rule.
fn system_links() -> std::io::Result<Vec<Link>> {
    responder::allowed_links(Path::new("/sys/class/net"))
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

/// `DRILL` on the claim screen: asks systemd over the system bus to start
/// the update drill's unit (owner directive 4).
fn start_drill() -> Result<(), String> {
    rikuri_control::hostname::start_update_drill_now(Path::new(
        rikuri_control::hostname::BUS_SOCKET,
    ))
}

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
    // Every decision is console::ClaimLoop's; this only draws and reads.
    let (tx, rx) = std::sync::mpsc::channel::<console::Input>();
    let keys = tx.clone();
    std::thread::spawn(move || console::read_keys(std::io::stdin().lock(), &keys));
    let mut screen = console::ClaimLoop::new(dir, tx, status::unix_now, start_drill);
    loop {
        let drawn = console::render(
            console::lan_address(),
            &console::ca_fingerprint(screen.dir()),
            screen.shown(),
        );
        let mut out = std::io::stdout().lock();
        if write!(out, "{CLEAR}{drawn}")
            .and_then(|()| out.flush())
            .is_err()
        {
            return ExitCode::FAILURE;
        }
        drop(out);
        let Ok(input) = rx.recv() else {
            return ExitCode::FAILURE;
        };
        match screen.step(input) {
            console::Next::Draw => {}
            console::Next::End => return ExitCode::SUCCESS,
            console::Next::Failed(e) => {
                let _ = writeln!(std::io::stderr(), "claim-screen: reading the console: {e}");
                return ExitCode::FAILURE;
            }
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
