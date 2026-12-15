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
        let mut want = NAME.split('.');
        self.0.iter().all(|label| {
            want.next()
                .is_some_and(|w| label.eq_ignore_ascii_case(w.as_bytes()))
        }) && want.next().is_none()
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

impl Record {
    /// Exactly the record this responder publishes for `own`, at any TTL.
    fn is_own(&self, own: Ipv4Addr) -> bool {
        self.rtype == TYPE_A && self.class == CLASS_IN && self.data == own.octets()
    }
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

/// The longest name on the wire (RFC 1035 §2.3.4).
const MAX_NAME: usize = 255;

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], MdnsError> {
        let end = self.at.checked_add(n).ok_or(MdnsError::Truncated)?;
        let out = self.bytes.get(self.at..end).ok_or(MdnsError::Truncated)?;
        self.at = end;
        Ok(out)
    }

    fn u16(&mut self) -> Result<u16, MdnsError> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, MdnsError> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// A name at the cursor, following compression pointers (RFC 1035
    /// §4.1.4) only strictly backwards from each pointer, so every jump
    /// shortens the walk and no loop is possible.
    fn name(&mut self) -> Result<Name, MdnsError> {
        let bytes = self.bytes;
        let mut labels = Vec::new();
        let mut pos = self.at;
        let mut after: Option<usize> = None;
        let mut wire = 1usize; // the root label
        loop {
            let len = *bytes.get(pos).ok_or(MdnsError::Truncated)?;
            match len & 0xC0 {
                0x00 if len == 0 => {
                    pos += 1;
                    break;
                }
                0x00 => {
                    let n = usize::from(len);
                    wire += n + 1;
                    if wire > MAX_NAME {
                        return Err(MdnsError::BadName);
                    }
                    let label = bytes
                        .get(pos + 1..pos + 1 + n)
                        .ok_or(MdnsError::Truncated)?;
                    labels.push(label.to_vec());
                    pos += 1 + n;
                }
                0xC0 => {
                    let low = *bytes.get(pos + 1).ok_or(MdnsError::Truncated)?;
                    let target = (usize::from(len & 0x3F) << 8) | usize::from(low);
                    if after.is_none() {
                        after = Some(pos + 2);
                    }
                    if target >= pos {
                        return Err(MdnsError::BadName);
                    }
                    pos = target;
                }
                _ => return Err(MdnsError::BadName),
            }
        }
        self.at = after.unwrap_or(pos);
        Ok(Name(labels))
    }

    fn question(&mut self) -> Result<Question, MdnsError> {
        let name = self.name()?;
        let qtype = self.u16()?;
        let class = self.u16()?;
        Ok(Question {
            name,
            qtype,
            class: class & !TOP_BIT,
            unicast: class & TOP_BIT != 0,
        })
    }

    fn record(&mut self) -> Result<Record, MdnsError> {
        let name = self.name()?;
        let rtype = self.u16()?;
        let class = self.u16()?;
        let ttl = self.u32()?;
        let len = usize::from(self.u16()?);
        let data = self.take(len)?.to_vec();
        Ok(Record {
            name,
            rtype,
            class: class & !TOP_BIT,
            flush: class & TOP_BIT != 0,
            ttl,
            data,
        })
    }

    fn records(&mut self, count: u16) -> Result<Vec<Record>, MdnsError> {
        (0..count).map(|_| self.record()).collect()
    }
}

/// Parses one received packet. Bounded: at most [`MAX_PACKET`] bytes, and
/// nothing allocated for an entry the packet does not hold.
/// Bytes after the last record are ignored.
pub fn parse(bytes: &[u8]) -> Result<Packet, MdnsError> {
    if bytes.len() > MAX_PACKET {
        return Err(MdnsError::TooLong);
    }
    let mut r = Reader { bytes, at: 0 };
    let id = r.u16()?;
    let flags = r.u16()?;
    let qd = r.u16()?;
    let an = r.u16()?;
    let ns = r.u16()?;
    let ar = r.u16()?;
    // Each entry is read before the next is allocated, and every entry
    // consumes at least five bytes, so a count larger than the packet stops
    // at the first entry that runs out: memory stays bounded by the packet.
    let questions = (0..qd)
        .map(|_| r.question())
        .collect::<Result<Vec<_>, _>>()?;
    let answers = r.records(an)?;
    let authority = r.records(ns)?;
    let additional = r.records(ar)?;
    let [high, low] = flags.to_be_bytes();
    Ok(Packet {
        id,
        response: high & 0x80 != 0,
        opcode: (high >> 3) & 0x0F,
        rcode: low & 0x0F,
        questions,
        answers,
        authority,
        additional,
    })
}

/// The flags of an authoritative response (QR and AA).
const RESPONSE: u16 = 0x8400;
/// A pointer to the name at offset 12, right after the header: where every
/// packet built here writes its first name.
const POINTER_TO_FIRST_NAME: [u8; 2] = [0xC0, 12];

fn header(id: u16, flags: u16, counts: [u16; 4]) -> Vec<u8> {
    let mut out = Vec::with_capacity(64);
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(&flags.to_be_bytes());
    for c in counts {
        out.extend_from_slice(&c.to_be_bytes());
    }
    out
}

/// Writes a name's labels. Every label written is our own name's or a
/// parsed one's, so at most 63 bytes (the parser refuses longer).
fn put_name<'a>(out: &mut Vec<u8>, labels: impl Iterator<Item = &'a [u8]>) {
    for label in labels {
        out.push(u8::try_from(label.len()).unwrap_or(u8::MAX));
        out.extend_from_slice(label);
    }
    out.push(0);
}

fn put_household_name(out: &mut Vec<u8>) {
    put_name(out, NAME.split('.').map(str::as_bytes));
}

/// An A record for `own`, after its name.
fn put_a(out: &mut Vec<u8>, class: u16, ttl: u32, own: Ipv4Addr) {
    out.extend_from_slice(&TYPE_A.to_be_bytes());
    out.extend_from_slice(&class.to_be_bytes());
    out.extend_from_slice(&ttl.to_be_bytes());
    out.extend_from_slice(&4u16.to_be_bytes());
    out.extend_from_slice(&own.octets());
}

/// The probe for `own` (§8.1): a query for `rikuri.local`, type ANY, and the
/// record we intend to publish in its authority section, for simultaneous
/// probers to compare (§8.2). Without the unicast-response bit, which §8.1
/// makes a SHOULD: the responder's socket is bound to the group's address
/// (beside resolved, which takes the unicast on 5353), so a defender's
/// unicast answer would never reach it and the conflict would go unseen.
pub fn probe(own: Ipv4Addr) -> Vec<u8> {
    let mut out = header(0, 0, [1, 0, 1, 0]);
    put_household_name(&mut out);
    out.extend_from_slice(&TYPE_ANY.to_be_bytes());
    out.extend_from_slice(&CLASS_IN.to_be_bytes());
    out.extend_from_slice(&POINTER_TO_FIRST_NAME);
    put_a(&mut out, CLASS_IN, TTL, own);
    out
}

/// The announcement of `own` with `ttl` (§8.3), a cache-flush A record in an
/// authoritative response. A TTL of 0 is the goodbye (§10.1).
pub fn announce(own: Ipv4Addr, ttl: u32) -> Vec<u8> {
    let mut out = header(0, RESPONSE, [0, 1, 0, 0]);
    put_household_name(&mut out);
    put_a(&mut out, CLASS_IN | TOP_BIT, ttl, own);
    out
}

/// The answer to a legacy resolver (§6.7): its id and question echoed, the
/// record with a TTL of at most 10 seconds and no cache-flush bit.
fn legacy_answer(id: u16, question: &Question, own: Ipv4Addr) -> Vec<u8> {
    let mut out = header(id, RESPONSE, [1, 1, 0, 0]);
    put_name(&mut out, question.name.0.iter().map(Vec::as_slice));
    out.extend_from_slice(&question.qtype.to_be_bytes());
    out.extend_from_slice(&question.class.to_be_bytes());
    out.extend_from_slice(&POINTER_TO_FIRST_NAME);
    put_a(&mut out, CLASS_IN, LEGACY_TTL, own);
    out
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
///
/// - Another opcode or a non-zero rcode: ignored (§18.3, §18.11).
/// - A response with any live record for `rikuri.local` that is not exactly
///   ours (another address, another type): a conflict (§9), probing or not.
///   A goodbye (TTL 0) frees the name and contests nothing.
/// - A query while probing: only its authority section matters, compared
///   with ours as §8.2 says (class without its top bit, then type, then the
///   data's bytes, record by record; a longer set wins a tie).
/// - A query once published: answered when it asks `rikuri.local`, class IN,
///   type A or ANY, unless it already lists our record with at least half our
///   TTL (§7.1). From a port other than 5353 the answer goes back by unicast
///   (§6.7).
pub fn hear(packet: &Packet, from_port: u16, own: Ipv4Addr, probing: bool) -> Heard {
    if packet.opcode != 0 || packet.rcode != 0 {
        return Heard::Nothing;
    }
    if packet.response {
        let contested = packet
            .answers
            .iter()
            .chain(&packet.authority)
            .chain(&packet.additional)
            .any(|r| r.name.is_household() && r.ttl != 0 && !r.is_own(own));
        return if contested {
            Heard::Conflict
        } else {
            Heard::Nothing
        };
    }
    if probing {
        let mut theirs: Vec<(u16, u16, &[u8])> = packet
            .authority
            .iter()
            .filter(|r| r.name.is_household())
            .map(|r| (r.class, r.rtype, r.data.as_slice()))
            .collect();
        theirs.sort_unstable();
        let octets = own.octets();
        let ours: [(u16, u16, &[u8]); 1] = [(CLASS_IN, TYPE_A, &octets)];
        return if theirs.as_slice() > ours.as_slice() {
            Heard::LostTie
        } else {
            Heard::Nothing
        };
    }
    let Some(question) = packet.questions.iter().find(|q| {
        q.name.is_household() && q.class == CLASS_IN && (q.qtype == TYPE_A || q.qtype == TYPE_ANY)
    }) else {
        return Heard::Nothing;
    };
    let known = packet
        .answers
        .iter()
        .any(|r| r.name.is_household() && r.is_own(own) && r.ttl >= TTL / 2);
    if known {
        Heard::Nothing
    } else if from_port != PORT {
        Heard::Answer(Reply::Unicast(legacy_answer(packet.id, question, own)))
    } else {
        Heard::Answer(Reply::Multicast(announce(own, TTL)))
    }
}

#[cfg(test)]
#[path = "properties/mdns.rs"]
mod properties;
