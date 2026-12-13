//! The loop that hosts `rikuri.local` (household plan P5, P8, D30): every
//! tick it reads the election's choice (`hosting::decide`) and starts or
//! stops the responder on each allowed link; every beat interval it sends
//! this node's heartbeat to every peer (`hosting::beat_round`), saying
//! whether it answers the name.
//!
//! RED STUB: never hosts; the tests in `tests/host_loop.rs` fail.
//! Record: docs/build-records/2026-12-13-household-t4b-election.md

use std::future::Future;
use std::io;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;

use crate::household::Member;
use crate::peer_link::PeerDesk;
use crate::responder::{Link, Timing};

/// The daemon's ticks: the choice every 5 seconds.
pub const TICK: Duration = Duration::from_secs(5);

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

/// Runs until `stop`; `hosting` says whether this node answers the name.
pub async fn run(setup: Setup, hosting: watch::Sender<bool>, stop: impl Future<Output = ()>) {
    let _ = (setup, hosting);
    stop.await;
}
