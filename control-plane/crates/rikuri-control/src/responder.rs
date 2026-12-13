//! The `rikuri.local` responder on the network (household HTTPS plan P8,
//! D30 option B, part (b) of task 4): one socket per allowed link, beside
//! systemd-resolved on UDP 5353, and the timing around `mdns.rs`'s decisions.
//!
//! RED PHASE STUB: refuses everything. Nothing calls it.
//! Record: docs/build-records/2026-12-13-household-t4b-election.md

use std::io;
use std::net::Ipv4Addr;
use std::path::Path;
use std::time::Duration;

use tokio::net::UdpSocket;
use tokio::sync::watch;

/// Probes before the name is ours (RFC 6762 §8.1).
pub const PROBES: usize = 3;
/// Announcements once it is (§8.3).
pub const ANNOUNCEMENTS: usize = 2;

/// The port and the pauses. Production uses [`Timing::RFC`]; tests shorten
/// the pauses and move the port so they can run side by side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    /// The group's port: 5353 on a node.
    pub port: u16,
    /// Between probes, and after the last one before announcing (§8.1: 250 ms).
    pub probe_gap: Duration,
    /// Between the two announcements (§8.3: at least one second).
    pub announce_gap: Duration,
}

impl Timing {
    /// RFC 6762's timing on port 5353.
    pub const RFC: Timing = Timing {
        port: crate::mdns::PORT,
        probe_gap: Duration::from_millis(250),
        announce_gap: Duration::from_secs(1),
    };
}

/// A link the responder may use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// The interface's name.
    pub name: String,
    /// Its index.
    pub index: u32,
}

/// How a run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// Asked to stop: a goodbye was sent if the name had been announced.
    Stopped,
    /// Someone else holds the name: withdrawn, no goodbye (P8: never rename).
    Conflict,
    /// A simultaneous prober won the tie-break (§8.2): withdrawn.
    LostTie,
}

fn not_built() -> io::Error {
    io::Error::other("responder not built")
}

/// The links mDNS may use, by the same rule as `mdns-links`.
pub fn allowed_links(_sysfs: &Path) -> io::Result<Vec<Link>> {
    Err(not_built())
}

/// The responder's socket on one link.
pub fn open(_link: &Link, _port: u16) -> io::Result<UdpSocket> {
    Err(not_built())
}

/// Probes, announces, answers, until stopped or withdrawn.
pub async fn run(
    _socket: &UdpSocket,
    _own: Ipv4Addr,
    _timing: Timing,
    _stop: &mut watch::Receiver<bool>,
) -> io::Result<Ended> {
    Err(not_built())
}
