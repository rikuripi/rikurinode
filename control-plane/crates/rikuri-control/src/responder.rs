//! The `rikuri.local` responder on the network (household HTTPS plan P8,
//! D30 option B, part (b) of task 4): one socket per allowed link, beside
//! systemd-resolved on UDP 5353, and the timing around `mdns.rs`'s decisions.
//!
//! - The links are those `mdns-links` allows (a `device` entry in sysfs,
//!   never loopback): the same rule, read by the same means.
//! - Each socket is bound to its link (`SO_BINDTODEVICE`) and to the group's
//!   address, so it hears only group traffic on that link, never the unicast
//!   that resolved receives on 5353; it shares the port with `SO_REUSEADDR`,
//!   as resolved does; it joins the group on that link alone (binding to the
//!   link already drops what arrives on any other, so `IP_MULTICAST_ALL`
//!   needs no change). Multicast TTL 255 (RFC 6762 §11).
//! - A run probes three times a probe gap apart after a random start of up to
//!   one gap (§8.1), announces twice an announce gap apart (§8.3), then
//!   answers until it is stopped (a goodbye, §10.1, if it had announced) or
//!   withdrawn (a conflict or a lost tie: no goodbye, never a rename, P8).
//!   Malformed packets are LAN noise and change nothing.
//! - A run tells its caller when the name becomes its own (after the first
//!   announcement) and when it stops being so (before a goodbye, at once on
//!   a conflict or a lost tie): the front door opens and shuts on that.
//!
//! Errors from the sockets end the run and go to the caller, which logs them;
//! nothing here retries quietly.
//! Record: docs/build-records/2026-12-13-household-t4b-election.md

use std::fs;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use socket2::{Domain, InterfaceIndexOrAddress, Protocol, Socket, Type};
use tokio::net::UdpSocket;
use tokio::sync::watch;
use tokio::time::{Instant, sleep_until};

use crate::mdns::{self, GROUP, Heard, MAX_PACKET, Reply, TTL};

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
        port: mdns::PORT,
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

/// The links mDNS may use, by the same rule as `mdns-links`: a `device`
/// entry under `sysfs` (`/sys/class/net`), never `lo`, sorted by name. A
/// link whose index cannot be read is an error, not a skipped link, and so
/// is an empty list: a node with no physical link has no LAN to answer.
pub fn allowed_links(sysfs: &Path) -> io::Result<Vec<Link>> {
    let mut links = Vec::new();
    for entry in fs::read_dir(sysfs)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "lo" || fs::symlink_metadata(entry.path().join("device")).is_err() {
            continue;
        }
        let text = fs::read_to_string(entry.path().join("ifindex"))?;
        let index = text.trim().parse::<u32>().map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("link {name}: index {text:?} is not a number"),
            )
        })?;
        links.push(Link { name, index });
    }
    if links.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "no link with hardware behind it: nothing to answer on",
        ));
    }
    links.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(links)
}

/// The responder's socket on one link, on the group's `port`.
pub fn open(link: &Link, port: u16) -> io::Result<UdpSocket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    socket.bind_device(Some(link.name.as_bytes()))?;
    socket.bind(&SocketAddr::V4(SocketAddrV4::new(GROUP, port)).into())?;
    socket.join_multicast_v4_n(&GROUP, &InterfaceIndexOrAddress::Index(link.index))?;
    socket.set_multicast_ttl_v4(255)?;
    socket.set_nonblocking(true)?;
    UdpSocket::from_std(socket.into())
}

/// Where a run stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Probes sent so far.
    Probing(usize),
    /// Announcements sent so far.
    Announcing(usize),
    /// The name is ours; answering.
    Published,
}

/// Told by a run, before it does anything else, when the name becomes its
/// own (`true`: the probes met no claim and the first announcement went
/// out) and when it stops being so (`false`: a conflict, a lost tie, a
/// stop, or a socket error), so the front door follows the name exactly
/// (verifier r1 I1 of #223).
pub type Owned = Arc<dyn Fn(bool) + Send + Sync>;

/// Probes, announces and answers for `own`, until stopped or withdrawn,
/// telling `owned` when the name is and stops being this run's.
pub async fn run(
    socket: &UdpSocket,
    own: Ipv4Addr,
    timing: Timing,
    stop: &mut watch::Receiver<bool>,
    owned: &Owned,
) -> io::Result<Ended> {
    let ended = answer(socket, own, timing, stop, owned).await;
    owned(false);
    ended
}

async fn answer(
    socket: &UdpSocket,
    own: Ipv4Addr,
    timing: Timing,
    stop: &mut watch::Receiver<bool>,
    owned: &Owned,
) -> io::Result<Ended> {
    let to_group = SocketAddr::V4(SocketAddrV4::new(GROUP, timing.port));
    let [roll] = crate::random::bytes::<1>()
        .map_err(|_| io::Error::other("no randomness for the probe's start"))?;
    let mut next = Instant::now() + timing.probe_gap.mul_f64(f64::from(roll) / 255.0);
    let mut phase = Phase::Probing(0);
    let mut buf = vec![0u8; MAX_PACKET + 1];
    loop {
        tokio::select! {
            changed = async { stop.wait_for(|s| *s).await.map(|_| ()) } => {
                changed.map_err(|_| io::Error::other("the responder's stop signal was dropped"))?;
                owned(false);
                if !matches!(phase, Phase::Probing(_)) {
                    socket.send_to(&mdns::announce(own, 0), to_group).await?;
                }
                return Ok(Ended::Stopped);
            }
            got = socket.recv_from(&mut buf) => {
                let (n, from) = got?;
                let Ok(packet) = mdns::parse(&buf[..n]) else { continue };
                // The group's port is 5353 on a node; a test moves it.
                let port = if from.port() == timing.port { mdns::PORT } else { from.port() };
                let probing = matches!(phase, Phase::Probing(_));
                match mdns::hear(&packet, port, own, probing) {
                    Heard::Nothing => {}
                    Heard::Answer(Reply::Multicast(p)) => {
                        socket.send_to(&p, to_group).await?;
                    }
                    Heard::Answer(Reply::Unicast(p)) => {
                        socket.send_to(&p, from).await?;
                    }
                    Heard::Conflict => return Ok(Ended::Conflict),
                    Heard::LostTie => return Ok(Ended::LostTie),
                }
            }
            () = sleep_until(next), if phase != Phase::Published => {
                phase = match phase {
                    Phase::Probing(sent) if sent < PROBES => {
                        socket.send_to(&mdns::probe(own), to_group).await?;
                        next += timing.probe_gap;
                        Phase::Probing(sent + 1)
                    }
                    Phase::Probing(_) => {
                        socket.send_to(&mdns::announce(own, TTL), to_group).await?;
                        owned(true);
                        next += timing.announce_gap;
                        Phase::Announcing(1)
                    }
                    Phase::Announcing(sent) if sent < ANNOUNCEMENTS => {
                        socket.send_to(&mdns::announce(own, TTL), to_group).await?;
                        next += timing.announce_gap;
                        Phase::Announcing(sent + 1)
                    }
                    Phase::Announcing(_) | Phase::Published => Phase::Published,
                };
            }
        }
    }
}
