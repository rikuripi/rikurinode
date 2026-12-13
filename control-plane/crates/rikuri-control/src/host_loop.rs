//! The loop that hosts `rikuri.local` (household plan P5, P8, D30): every
//! tick it reads the election's choice (`hosting::decide`) and starts or
//! stops the responder on each allowed link; every beat interval it sends
//! this node's heartbeat to every peer (`hosting::beat_round`), saying
//! whether it answers the name.
//!
//! - A responder that withdraws (another device answers the name, or a
//!   simultaneous prober won) stops every link's run; this node does not
//!   rename (P8) and does not try again for one silence window, so a name
//!   held elsewhere is not probed every tick. Logged at warn.
//! - Every failure is logged when it starts and when it ends, not every
//!   tick: a peer's beat failing or coming back, the choice turning into an
//!   error (an unreadable clock or registry: this node then does not host),
//!   no address on the LAN or no link to answer on (it does not host), a
//!   socket error ending a run.
//! - The front door's flag (`hosting`) opens only once every link's run has
//!   announced the name, and is shut by the run itself the moment it stops
//!   owning the name (a conflict, a lost tie, a stop), before any goodbye;
//!   never at the next tick (verifier r1 I1 of #223).
//! - Stopped: each run sends its goodbye if it had announced.
//!
//! The daemon (`main.rs`) starts this loop on every start, with the node's
//! LAN address, `/sys/class/net`'s allowed links and RFC 6762's timing, and
//! hands its flag to the front door (`App::open_front_door`).
//!
//! Record: docs/build-records/2026-12-13-household-t4b-election.md

use std::collections::HashMap;
use std::future::Future;
use std::io;
use std::net::Ipv4Addr;
use std::pin::pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::net::UdpSocket;
use tokio::sync::watch;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::{Instant, MissedTickBehavior, interval, timeout};
use tracing::{info, warn};

use crate::election::{Choice, SILENT_AFTER};
use crate::hosting::{self, Round};
use crate::household::Member;
use crate::peer_link::{PeerDesk, PeerError};
use crate::responder::{self, Ended, Link, Owned, Timing};

/// The daemon's ticks: the choice every 5 seconds.
pub const TICK: Duration = Duration::from_secs(5);

/// How long the runs get to send their goodbyes when stopped.
const STOP_TIMEOUT: Duration = Duration::from_secs(3);

/// What the loop needs. The address and the links are read each time this
/// node starts to answer, so a node that moved answers with where it is.
pub struct Setup {
    pub desk: Arc<PeerDesk>,
    /// When this daemon started (the desk's clock).
    pub started: u64,
    /// The peers' HTTPS port, and where each is found.
    pub peer_port: u16,
    pub host_of: fn(&Member) -> String,
    /// This node's address on the LAN, and the links mDNS may use.
    pub own: fn() -> Option<Ipv4Addr>,
    pub links: fn() -> io::Result<Vec<Link>>,
    pub timing: Timing,
    pub tick: Duration,
    pub beat_every: Duration,
}

/// The front door's flag for one start of the runs: open only once every
/// link's run has announced the name, and shut, for good, the moment any
/// run stops owning it, from inside that run, not at the next tick.
struct Door {
    hosting: watch::Sender<bool>,
    links: usize,
    state: Mutex<DoorState>,
}

#[derive(Default)]
struct DoorState {
    announced: usize,
    shut: bool,
}

impl Door {
    fn owned(&self, yes: bool) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.shut {
            return;
        }
        if yes {
            state.announced += 1;
            if state.announced == self.links {
                self.hosting.send_replace(true);
                info!(
                    "rikuri.local: announced; this node now answers the name and opens the front door"
                );
            }
        } else {
            state.shut = true;
            self.hosting.send_replace(false);
            info!("rikuri.local: the front door is shut");
        }
    }
}

/// The responder's runs, one per link, under one stop signal. Each run
/// shuts the door itself before its goodbye.
struct Runs {
    stop: watch::Sender<bool>,
    tasks: JoinSet<io::Result<Ended>>,
}

impl Runs {
    async fn stop(mut self) {
        let _ = self.stop.send(true);
        let drained = timeout(STOP_TIMEOUT, async {
            while let Some(done) = self.tasks.join_next().await {
                if let Ok(Err(e)) = done {
                    warn!(error = %e, "rikuri.local: the responder failed while stopping");
                }
            }
        })
        .await;
        if drained.is_err() {
            warn!("rikuri.local: the responder did not stop in time; ended");
            self.tasks.abort_all();
        }
    }
}

/// Opens every link's socket and starts its run, or says why not. The runs
/// open and shut `hosting` themselves (`Door`).
fn start(setup: &Setup, hosting: &watch::Sender<bool>) -> Result<(Runs, Ipv4Addr), String> {
    let own = (setup.own)().ok_or("this node has no address on the home network")?;
    let links = (setup.links)().map_err(|e| format!("no link to answer on: {e}"))?;
    let sockets = links
        .iter()
        .map(|link| {
            responder::open(link, setup.timing.port).map_err(|e| format!("link {}: {e}", link.name))
        })
        .collect::<Result<Vec<UdpSocket>, String>>()?;
    let door = Arc::new(Door {
        hosting: hosting.clone(),
        links: sockets.len(),
        state: Mutex::new(DoorState::default()),
    });
    let (stop, stopped) = watch::channel(false);
    let mut tasks = JoinSet::new();
    for socket in sockets {
        let mut stopped = stopped.clone();
        let timing = setup.timing;
        let to_door = Arc::clone(&door);
        let owned: Owned = Arc::new(move |yes| to_door.owned(yes));
        tasks
            .spawn(async move { responder::run(&socket, own, timing, &mut stopped, &owned).await });
    }
    Ok((Runs { stop, tasks }, own))
}

/// Logs a message once when `now` differs from what was logged last.
fn on_change(last: &mut Option<String>, now: Option<String>, ended: &str) {
    if *last == now {
        return;
    }
    match &now {
        Some(problem) => warn!(problem = %problem, "rikuri.local"),
        None => info!("rikuri.local: {ended}"),
    }
    *last = now;
}

/// Logs each peer's beat when it starts or stops failing.
fn log_round(round: Result<Round, PeerError>, peers: &mut HashMap<String, String>) {
    let round = match round {
        Ok(round) => round,
        // No household, an unreadable clock or registry: the choice says
        // the same every tick, and is logged there.
        Err(_) => return,
    };
    for (uuid, sent) in round {
        let now = sent.err().map(|e| e.to_string()).unwrap_or_default();
        let before = peers.insert(uuid.clone(), now.clone());
        if before.as_deref() == Some(now.as_str()) {
            continue;
        }
        if now.is_empty() {
            info!(peer = %uuid, "heartbeat: the peer hears this node");
        } else {
            warn!(peer = %uuid, error = %now, "heartbeat: the peer did not take this node's beat");
        }
    }
}

/// Runs until `stop`; `hosting` says whether this node answers the name.
pub async fn run(setup: Setup, hosting: watch::Sender<bool>, stop: impl Future<Output = ()>) {
    let mut stop = pin!(stop);
    let mut ticks = interval(setup.tick);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut next_beat = Instant::now();
    let mut beating: Option<JoinHandle<Result<Round, PeerError>>> = None;
    let mut peers: HashMap<String, String> = HashMap::new();
    let mut runs: Option<Runs> = None;
    // After a withdrawal: no new try before this time (the desk's clock).
    let mut held_off_until = 0u64;
    let mut problem: Option<String> = None;
    loop {
        tokio::select! {
            () = &mut stop => break,
            _ = ticks.tick() => {}
        }
        // A run that ended by itself: withdrawn, or a socket error.
        if let Some(active) = runs.as_mut()
            && let Some(done) = active.tasks.try_join_next()
        {
            match done {
                Ok(Ok(Ended::Conflict)) => warn!(
                    "rikuri.local: another device answers the name; this node withdrew and does not rename"
                ),
                Ok(Ok(Ended::LostTie)) => warn!(
                    "rikuri.local: another node claimed the name at the same moment and won; this node withdrew"
                ),
                Ok(Ok(Ended::Stopped)) => {}
                Ok(Err(e)) => {
                    warn!(error = %e, "rikuri.local: the responder failed; this node withdrew")
                }
                Err(e) => {
                    warn!(error = %e, "rikuri.local: the responder's task failed; this node withdrew")
                }
            }
            if let Some(active) = runs.take() {
                active.stop().await;
            }
            hosting.send_replace(false);
            held_off_until = setup
                .desk
                .clock()
                .unwrap_or(u64::MAX)
                .saturating_add(SILENT_AFTER);
        }
        // The beats, in the background: a slow peer never holds the tick.
        if beating.as_ref().is_some_and(JoinHandle::is_finished)
            && let Some(done) = beating.take()
        {
            match done.await {
                Ok(round) => log_round(round, &mut peers),
                Err(e) => warn!(error = %e, "heartbeat: the round's task failed"),
            }
        }
        if beating.is_none() && Instant::now() >= next_beat {
            next_beat = Instant::now() + setup.beat_every;
            beating = Some(tokio::spawn(hosting::beat_round(
                setup.desk.clone(),
                runs.is_some(),
                setup.host_of,
                setup.peer_port,
            )));
        }
        let choice = hosting::decide(&setup.desk, setup.started, runs.is_some());
        let now = setup.desk.clock().ok();
        let wants = matches!(choice, Ok(Choice::Host)) && now.is_some_and(|n| n >= held_off_until);
        let mut why = match &choice {
            Err(e) => Some(format!("this node does not answer the name: {e}")),
            Ok(_) => None,
        };
        if wants && runs.is_none() {
            match start(&setup, &hosting) {
                Ok((started, own)) => {
                    info!(address = %own, "rikuri.local: this node now claims the name; the front door opens once it is announced");
                    runs = Some(started);
                }
                Err(e) => why = Some(format!("this node should answer the name but cannot: {e}")),
            }
        } else if !wants && let Some(active) = runs.take() {
            active.stop().await;
            hosting.send_replace(false);
            info!("rikuri.local: this node no longer answers the name");
        }
        on_change(&mut problem, why, "the problem above is over");
    }
    if let Some(active) = runs.take() {
        active.stop().await;
        hosting.send_replace(false);
        info!("rikuri.local: stopped; this node said goodbye to the name");
    }
    if let Some(round) = beating.take() {
        round.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn door(links: usize) -> (Door, watch::Receiver<bool>) {
        let (hosting, open) = watch::channel(false);
        let door = Door {
            hosting,
            links,
            state: Mutex::new(DoorState::default()),
        };
        (door, open)
    }

    #[test]
    fn the_door_opens_when_every_link_announced_and_never_again_once_shut() {
        let (door, open) = door(2);
        door.owned(true);
        assert!(!*open.borrow(), "open with one link of two announced");
        door.owned(true);
        assert!(*open.borrow());
        door.owned(false);
        assert!(!*open.borrow());
        // A late announcement on another link does not reopen it.
        door.owned(true);
        door.owned(true);
        assert!(!*open.borrow(), "reopened after it was shut");
    }

    #[test]
    fn a_link_that_withdraws_before_the_others_announce_keeps_it_shut() {
        let (door, open) = door(2);
        door.owned(false);
        door.owned(true);
        door.owned(true);
        assert!(!*open.borrow());
    }
}
