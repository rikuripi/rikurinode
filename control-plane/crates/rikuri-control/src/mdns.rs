//! The one-name mDNS responder's packet code (household HTTPS plan P8, option
//! B, owner 2026-12-12): the node answers `rikuri.local` itself, beside
//! systemd-resolved, which keeps answering the node's own host name.
//!
//! Everything here is a pure function of a packet, the node's address and
//! whether it is still probing: the parser of untrusted LAN packets, the
//! packets the responder sends (probe, announcement, goodbye, legacy answer),
//! and what one received packet means (answer it, a conflict, a lost probe
//! tie-break, or nothing). The sockets and the timing live elsewhere.
//!
//! P8's rule: probe before publishing (RFC 6762 §8.1), and on any conflict
//! withdraw; never rename (§9 allows either; a renamed `rikuri-2.local` would
//! be a second front door nobody asked for).
//! Record: docs/build-records/2026-12-13-household-t4b-election.md

use std::net::Ipv4Addr;

/// The name this responder answers, and no other.
pub const NAME: &str = crate::tls::HOUSEHOLD_NAME;

/// mDNS's port and IPv4 group (RFC 6762 §3).
pub const PORT: u16 = 5353;
pub const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);

/// The largest packet read (RFC 6762 §17: "a Multicast DNS packet ... MUST
/// NOT exceed 9000 bytes"). Anything longer is refused unread.
pub const MAX_PACKET: usize = 9000;

/// A host record's TTL (RFC 6762 §10: 120 seconds for records that name a
/// host), and a legacy unicast answer's (§6.7: no more than 10 seconds).
pub const TTL: u32 = 120;
pub const LEGACY_TTL: u32 = 10;

pub const TYPE_A: u16 = 1;
pub const TYPE_ANY: u16 = 255;
pub const CLASS_IN: u16 = 1;

/// The top bit of a question's class (unicast response wanted, §5.4) and of
/// a record's class (cache flush, §10.2).
const TOP_BIT: u16 = 0x8000;

/// Why a packet was refused. Each is logged by the caller and the packet
/// dropped; none stops the responder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MdnsError {
    /// Over [`MAX_PACKET`].
    TooLong,
    /// Ends before its header, a question, a record or a name ends, or
    /// claims more entries than its bytes could hold.
    Truncated,
    /// A name longer than 255 bytes, a label over 63, a reserved label type,
    /// or a compression pointer that does not point strictly backwards.
    BadName,
}

/// A domain name as its labels, as sent (case kept).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name(pub Vec<Vec<u8>>);

impl Name {
    /// Whether this is [`NAME`], ignoring ASCII case (RFC 6762 §16).
    pub fn is_household(&self) -> bool {
        let _ = self;
        false
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub name: Name,
    pub qtype: u16,
    /// The class without its top bit.
    pub class: u16,
    /// The top bit: the asker would like a unicast answer (§5.4).
    pub unicast: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub name: Name,
    pub rtype: u16,
    /// The class without its top bit.
    pub class: u16,
    /// The top bit: cache flush (§10.2).
    pub flush: bool,
    pub ttl: u32,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packet {
    pub id: u16,
    pub response: bool,
    pub opcode: u8,
    pub rcode: u8,
    pub questions: Vec<Question>,
    pub answers: Vec<Record>,
    pub authority: Vec<Record>,
    pub additional: Vec<Record>,
}

/// Parses one received packet. Bounded: at most [`MAX_PACKET`] bytes, every
/// count checked against the bytes left before anything is allocated for it.
pub fn parse(bytes: &[u8]) -> Result<Packet, MdnsError> {
    let _ = bytes;
    Err(MdnsError::Truncated)
}

/// The probe for `own` (§8.1): a query for `rikuri.local`, type ANY, with
/// the unicast-response bit, and the record we intend to publish in its
/// authority section, for simultaneous probers to compare (§8.2).
pub fn probe(own: Ipv4Addr) -> Vec<u8> {
    let _ = own;
    Vec::new()
}

/// The announcement of `own` with `ttl` (§8.3), a cache-flush A record in an
/// authoritative response. A TTL of 0 is the goodbye (§10.1).
pub fn announce(own: Ipv4Addr, ttl: u32) -> Vec<u8> {
    let _ = (own, ttl);
    Vec::new()
}

/// What to send back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// To the group.
    Multicast(Vec<u8>),
    /// To the asker's address and port only (a legacy resolver, §6.7).
    Unicast(Vec<u8>),
}

/// What one received packet means for the responder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    /// Not about `rikuri.local`, our own record looped back, or a query we
    /// must not answer (while probing, a known answer, another opcode).
    Nothing,
    /// A query for the name: send this.
    Answer(Reply),
    /// Someone else holds or claims the name: withdraw (P8: never rename).
    Conflict,
    /// A simultaneous prober's data sorts after ours (§8.2): it wins; we
    /// withdraw.
    LostTie,
}

/// Judges one received packet from UDP port `from_port`, given our address
/// and whether we are still probing.
pub fn hear(packet: &Packet, from_port: u16, own: Ipv4Addr, probing: bool) -> Heard {
    let _ = (packet, from_port, own, probing, TOP_BIT);
    Heard::Nothing
}

#[cfg(test)]
#[path = "properties/mdns.rs"]
mod properties;
