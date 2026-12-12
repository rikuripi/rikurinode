//! Signed node-to-node messages (household plan P5; lessons register G10,
//! EXEC-07). A message names its sender and recipient by UUID, carries the
//! time it was sent and a random nonce, and is signed with the sender's node
//! key. [`open`] accepts it only when every check holds, in this order: size,
//! form, the sender a registered and not removed peer, the signature under
//! that peer's pinned key, this node the recipient, the time within
//! [`WINDOW`], this node's clock not behind the latest time it accepted a
//! message at, and the (sender, nonce) never seen before. Seen nonces are kept
//! in [`SEEN_FILE`] for as long as their message could still be accepted, so
//! a replay is refused across a restart too.
//!
//! No message kind is defined here and nothing in the daemon sends or
//! accepts one yet: the first sender and receiver come with the household
//! join (plan §8 item 3), with the transport between nodes.
//! Record: docs/build-records/2026-12-11-household-t2-node-key.md

use std::fmt;

use base64ct::{Base64, Encoding};
use ring::signature::{ECDSA_P384_SHA384_FIXED, UnparsedPublicKey};
use serde::{Deserialize, Serialize};

use crate::household::{NotAPeer, Registry};
use crate::node_key::{NodeKey, NodeKeyError};
use crate::random::{self, RandomError};
use crate::state::{StateDir, StateError};

/// A larger envelope is refused before it is parsed.
pub const MAX_BYTES: usize = 64 * 1024;
/// How far a message's time may lie from this node's clock, either way.
pub const WINDOW: u64 = 60;
pub const SEEN_FILE: &str = "seen-messages.json";
const SEEN_LOCK: &str = "seen-messages.lock";
/// More nonces than the window can hold from a household: refused, never
/// evicted, since an evicted nonce could be replayed.
pub const MAX_SEEN: usize = 4096;
/// Signed before the body, so a node-key signature over anything else (a
/// later message format, a ticket) can never pass as a message.
const CONTEXT: &[u8] = b"rikuri-node-message-v1\0";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Message {
    pub from: String,
    pub to: String,
    pub sent_unix: u64,
    /// 32 random bytes in lower-case hex.
    pub nonce: String,
    pub kind: String,
    pub payload: serde_json::Value,
}

/// What travels: the body as signed, and the signature in base64.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    body: String,
    signature: String,
}

/// Why a message was refused.
#[derive(Debug)]
pub enum Refused {
    TooLarge,
    Malformed,
    UnknownSender,
    RemovedSender,
    PendingSender,
    FromThisNode,
    BadSignature,
    NotForThisNode,
    TooOld,
    TooNew,
    ClockBehind,
    Replayed,
    SeenFull,
    State(StateError),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::TooLarge => write!(f, "the message is larger than {MAX_BYTES} bytes"),
            Refused::Malformed => f.write_str("the message is not in the expected form"),
            Refused::UnknownSender => f.write_str("the sender is not a node of this household"),
            Refused::RemovedSender => f.write_str("the sender was removed from this household"),
            Refused::PendingSender => {
                f.write_str("the sender has not finished joining this household")
            }
            Refused::FromThisNode => f.write_str("the message claims to come from this node"),
            Refused::BadSignature => {
                f.write_str("the signature does not verify under the sender's pinned key")
            }
            Refused::NotForThisNode => f.write_str("the message is addressed to another node"),
            Refused::TooOld => write!(f, "the message was sent more than {WINDOW} s ago"),
            Refused::TooNew => write!(f, "the message is dated more than {WINDOW} s ahead"),
            Refused::ClockBehind => f.write_str(
                "this node's clock is behind the latest message it accepted: nothing is accepted \
                 until it catches up",
            ),
            Refused::Replayed => f.write_str("the message was seen before"),
            Refused::SeenFull => write!(f, "{MAX_SEEN} messages within the window: refused"),
            Refused::State(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Refused {}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SeenFile {
    latest_unix: u64,
    seen: Vec<Seen>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Seen {
    from: String,
    nonce: String,
    sent_unix: u64,
}

/// A new message from `from` to `to`, dated `now_unix`, with a fresh nonce.
pub fn new(
    from: &str,
    to: &str,
    now_unix: u64,
    kind: &str,
    payload: serde_json::Value,
) -> Result<Message, RandomError> {
    Ok(Message {
        from: from.to_owned(),
        to: to.to_owned(),
        sent_unix: now_unix,
        nonce: random::token()?,
        kind: kind.to_owned(),
        payload,
    })
}

/// What is signed: [`CONTEXT`], then the body.
fn signed_bytes(body: &str) -> Vec<u8> {
    [CONTEXT, body.as_bytes()].concat()
}

/// Why a message could not be sealed.
#[derive(Debug)]
pub enum SealError {
    Sign(NodeKeyError),
    Json(serde_json::Error),
}

impl fmt::Display for SealError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SealError::Sign(e) => write!(f, "the message could not be signed: {e}"),
            SealError::Json(e) => write!(f, "the message could not be written: {e}"),
        }
    }
}

impl std::error::Error for SealError {}

/// The envelope of `message`, signed with `key`.
pub fn seal(key: &NodeKey, message: &Message) -> Result<Vec<u8>, SealError> {
    let body = serde_json::to_string(message).map_err(SealError::Json)?;
    let signature = key.sign(&signed_bytes(&body)).map_err(SealError::Sign)?;
    let signature = Base64::encode_string(&signature);
    serde_json::to_vec(&Envelope { body, signature }).map_err(SealError::Json)
}

fn is_nonce(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The message in `envelope`, if every check holds at `now_unix`; the nonce
/// is then recorded in `dir`, so the same message is refused from now on.
pub fn open(
    dir: &StateDir,
    registry: &Registry,
    envelope: &[u8],
    now_unix: u64,
) -> Result<Message, Refused> {
    if envelope.len() > MAX_BYTES {
        return Err(Refused::TooLarge);
    }
    let envelope: Envelope = serde_json::from_slice(envelope).map_err(|_| Refused::Malformed)?;
    let signature = Base64::decode_vec(&envelope.signature).map_err(|_| Refused::Malformed)?;
    let message: Message = serde_json::from_str(&envelope.body).map_err(|_| Refused::Malformed)?;
    if !is_nonce(&message.nonce) {
        return Err(Refused::Malformed);
    }
    let key = registry.peer_key(&message.from).map_err(|e| match e {
        NotAPeer::Unknown => Refused::UnknownSender,
        NotAPeer::Removed => Refused::RemovedSender,
        NotAPeer::Pending => Refused::PendingSender,
        NotAPeer::ThisNode => Refused::FromThisNode,
    })?;
    UnparsedPublicKey::new(&ECDSA_P384_SHA384_FIXED, key)
        .verify(&signed_bytes(&envelope.body), &signature)
        .map_err(|_| Refused::BadSignature)?;
    if message.to != registry.me() {
        return Err(Refused::NotForThisNode);
    }
    if now_unix.saturating_sub(message.sent_unix) > WINDOW {
        return Err(Refused::TooOld);
    }
    if message.sent_unix.saturating_sub(now_unix) > WINDOW {
        return Err(Refused::TooNew);
    }
    let _held = dir.lock(SEEN_LOCK).map_err(Refused::State)?;
    let mut seen = dir
        .read_json::<SeenFile>(SEEN_FILE)
        .map_err(Refused::State)?
        .unwrap_or_default();
    if now_unix < seen.latest_unix {
        return Err(Refused::ClockBehind);
    }
    // Only nonces whose message could still be accepted are kept.
    seen.seen
        .retain(|s| now_unix.saturating_sub(s.sent_unix) <= WINDOW);
    if seen
        .seen
        .iter()
        .any(|s| s.from == message.from && s.nonce == message.nonce)
    {
        return Err(Refused::Replayed);
    }
    if seen.seen.len() >= MAX_SEEN {
        return Err(Refused::SeenFull);
    }
    seen.seen.push(Seen {
        from: message.from.clone(),
        nonce: message.nonce.clone(),
        sent_unix: message.sent_unix,
    });
    seen.latest_unix = now_unix;
    dir.write_json(SEEN_FILE, &seen).map_err(Refused::State)?;
    Ok(message)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::household::testing::{ME, PEER, member};
    use crate::household::{self, RegistryFile, VERSION};
    use crate::node_key;
    use crate::state::testing::Scratch;

    const NOW: u64 = 1_800_000_000;
    const THIRD: &str = "33333333-3333-4333-8333-333333333333";

    struct Household {
        _scratch: Vec<Scratch>,
        /// This node's state folder: where seen nonces go.
        dir: StateDir,
        me: NodeKey,
        peer: NodeKey,
        stranger: NodeKey,
        file: RegistryFile,
    }

    impl Household {
        fn registry(&self) -> Registry {
            household::check(self.file.clone(), ME, self.me.public()).unwrap()
        }

        fn open(&self, envelope: &[u8], now: u64) -> Result<Message, Refused> {
            open(&self.dir, &self.registry(), envelope, now)
        }

        fn peer_says(&self, sent: u64) -> Vec<u8> {
            let m = new(PEER, ME, sent, "test", json!({"n": 1})).unwrap();
            seal(&self.peer, &m).unwrap()
        }
    }

    fn household() -> Household {
        let scratch: Vec<Scratch> = (0..3).map(|_| Scratch::new()).collect();
        let key = |s: &Scratch| node_key::ensure(&StateDir::open(&s.0).unwrap()).unwrap().0;
        let (me, peer, stranger) = (key(&scratch[0]), key(&scratch[1]), key(&scratch[2]));
        let file = RegistryFile {
            version: VERSION,
            nodes: vec![
                member(ME, "rikuri01", me.public(), 1),
                member(PEER, "rikuri02", peer.public(), 2),
            ],
        };
        let dir = StateDir::open(&scratch[0].0).unwrap();
        Household {
            _scratch: scratch,
            dir,
            me,
            peer,
            stranger,
            file,
        }
    }

    fn envelope(bytes: &[u8]) -> serde_json::Value {
        serde_json::from_slice(bytes).unwrap()
    }

    fn resealed(body: &str, signature: &str) -> Vec<u8> {
        serde_json::to_vec(&json!({"body": body, "signature": signature})).unwrap()
    }

    #[track_caller]
    fn refused(result: Result<Message, Refused>, want: fn(&Refused) -> bool) {
        match result {
            Err(e) if want(&e) => {}
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn a_message_from_a_peer_to_this_node_is_accepted_once() {
        let h = household();
        let sealed = h.peer_says(NOW);
        let m = h.open(&sealed, NOW).unwrap();
        assert_eq!((m.from.as_str(), m.to.as_str()), (PEER, ME));
        assert_eq!((m.sent_unix, m.kind.as_str()), (NOW, "test"));
        assert_eq!(m.payload, json!({"n": 1}));
        assert_eq!(m.nonce.len(), 64);
        assert!(
            m.nonce
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
        refused(h.open(&sealed, NOW), |e| matches!(e, Refused::Replayed));
        refused(h.open(&sealed, NOW + 30), |e| {
            matches!(e, Refused::Replayed)
        });
        // Another message from the same peer is a new nonce: accepted.
        h.open(&h.peer_says(NOW), NOW).unwrap();
    }

    #[test]
    fn two_messages_never_share_a_nonce() {
        let a = new(PEER, ME, NOW, "test", json!(null)).unwrap();
        let b = new(PEER, ME, NOW, "test", json!(null)).unwrap();
        assert_ne!(a.nonce, b.nonce);
    }

    #[test]
    fn a_replay_is_refused_after_a_restart() {
        let h = household();
        let sealed = h.peer_says(NOW);
        h.open(&sealed, NOW).unwrap();
        // A restart keeps nothing in memory: a fresh registry and folder handle.
        let dir = StateDir::open(h.dir.root()).unwrap();
        refused(open(&dir, &h.registry(), &sealed, NOW + 5), |e| {
            matches!(e, Refused::Replayed)
        });
    }

    #[test]
    fn a_forged_or_tampered_message_is_refused_and_records_nothing() {
        let h = household();
        let sealed = envelope(&h.peer_says(NOW));
        let body = sealed["body"].as_str().unwrap();
        let signature = sealed["signature"].as_str().unwrap();

        // The body changed after signing.
        let tampered = body.replace("\"n\":1", "\"n\":2");
        assert_ne!(tampered, body);
        refused(h.open(&resealed(&tampered, signature), NOW), |e| {
            matches!(e, Refused::BadSignature)
        });
        // One bit of the signature flipped.
        let mut sig = Base64::decode_vec(signature).unwrap();
        sig[10] ^= 1;
        refused(
            h.open(&resealed(body, &Base64::encode_string(&sig)), NOW),
            |e| matches!(e, Refused::BadSignature),
        );
        // Signed by a key the registry does not pin for the sender.
        let m = new(PEER, ME, NOW, "test", json!({"n": 1})).unwrap();
        refused(h.open(&seal(&h.stranger, &m).unwrap(), NOW), |e| {
            matches!(e, Refused::BadSignature)
        });
        // A signature over the body alone, without the context.
        let bare = Base64::encode_string(&h.peer.sign(body.as_bytes()).unwrap());
        refused(h.open(&resealed(body, &bare), NOW), |e| {
            matches!(e, Refused::BadSignature)
        });
        assert!(
            !h.dir.exists(SEEN_FILE),
            "a refused message records nothing"
        );
        // The genuine one is still accepted.
        h.open(&resealed(body, signature), NOW).unwrap();
    }

    #[test]
    fn the_sender_must_be_a_registered_peer_that_is_not_removed() {
        let mut h = household();
        let m = new(THIRD, ME, NOW, "test", json!(null)).unwrap();
        refused(h.open(&seal(&h.stranger, &m).unwrap(), NOW), |e| {
            matches!(e, Refused::UnknownSender)
        });
        let m = new(ME, ME, NOW, "test", json!(null)).unwrap();
        refused(h.open(&seal(&h.me, &m).unwrap(), NOW), |e| {
            matches!(e, Refused::FromThisNode)
        });
        let sealed = h.peer_says(NOW);
        h.file.nodes[1].removed = true;
        refused(h.open(&sealed, NOW), |e| {
            matches!(e, Refused::RemovedSender)
        });
        // A node the host wrote down but that never said it installed the
        // household is no peer either (household task 3, spec §0c item 6).
        h.file.nodes[1].removed = false;
        h.file.nodes[1].pending = true;
        refused(h.open(&sealed, NOW), |e| {
            matches!(e, Refused::PendingSender)
        });
        assert!(!h.dir.exists(SEEN_FILE));
    }

    #[test]
    fn a_message_for_another_node_is_refused() {
        let h = household();
        let m = new(PEER, THIRD, NOW, "test", json!(null)).unwrap();
        refused(h.open(&seal(&h.peer, &m).unwrap(), NOW), |e| {
            matches!(e, Refused::NotForThisNode)
        });
    }

    #[test]
    fn the_time_must_lie_within_the_window_either_way() {
        let h = household();
        // Literals, not the constant: the window is 60 seconds.
        h.open(&h.peer_says(NOW - 60), NOW).unwrap();
        h.open(&h.peer_says(NOW + 60), NOW).unwrap();
        refused(h.open(&h.peer_says(NOW - 61), NOW), |e| {
            matches!(e, Refused::TooOld)
        });
        refused(h.open(&h.peer_says(NOW + 61), NOW), |e| {
            matches!(e, Refused::TooNew)
        });
        refused(h.open(&h.peer_says(0), NOW), |e| {
            matches!(e, Refused::TooOld)
        });
        refused(h.open(&h.peer_says(u64::MAX), NOW), |e| {
            matches!(e, Refused::TooNew)
        });
    }

    #[test]
    fn nothing_is_accepted_while_the_clock_is_behind_the_latest_accepted_time() {
        let h = household();
        h.open(&h.peer_says(NOW), NOW).unwrap();
        // The clock moved back 30 s: a fresh message dated by it is refused.
        refused(h.open(&h.peer_says(NOW - 30), NOW - 30), |e| {
            matches!(e, Refused::ClockBehind)
        });
        refused(h.open(&h.peer_says(NOW - 1), NOW - 1), |e| {
            matches!(e, Refused::ClockBehind)
        });
        // Back at the latest time, messages are accepted again.
        h.open(&h.peer_says(NOW), NOW).unwrap();
    }

    #[test]
    fn a_seen_nonce_is_kept_while_its_message_could_be_accepted() {
        let h = household();
        let sealed = h.peer_says(NOW);
        h.open(&sealed, NOW).unwrap();
        // Another message 60 s later keeps the first nonce: it is still fresh.
        h.open(&h.peer_says(NOW + 60), NOW + 60).unwrap();
        refused(h.open(&sealed, NOW + 60), |e| {
            matches!(e, Refused::Replayed)
        });
        // Once the first could no longer be accepted, its nonce is dropped.
        h.open(&h.peer_says(NOW + 61), NOW + 61).unwrap();
        let seen: serde_json::Value = h.dir.read_json(SEEN_FILE).unwrap().unwrap();
        assert_eq!(seen["seen"].as_array().unwrap().len(), 2, "{seen}");
        assert_eq!(seen["latest_unix"], json!(NOW + 61));
        refused(h.open(&sealed, NOW + 61), |e| matches!(e, Refused::TooOld));
    }

    #[test]
    fn the_seen_list_is_bounded_and_full_refuses() {
        let h = household();
        let seen: Vec<_> = (0..MAX_SEEN)
            .map(|n| json!({"from": PEER, "nonce": format!("{n:064x}"), "sent_unix": NOW}))
            .collect();
        h.dir
            .write_json(SEEN_FILE, &json!({"latest_unix": NOW, "seen": seen}))
            .unwrap();
        refused(h.open(&h.peer_says(NOW), NOW), |e| {
            matches!(e, Refused::SeenFull)
        });
        // One fewer leaves room for one.
        let seen: Vec<_> = (0..MAX_SEEN - 1)
            .map(|n| json!({"from": PEER, "nonce": format!("{n:064x}"), "sent_unix": NOW}))
            .collect();
        h.dir
            .write_json(SEEN_FILE, &json!({"latest_unix": NOW, "seen": seen}))
            .unwrap();
        h.open(&h.peer_says(NOW), NOW).unwrap();
    }

    #[test]
    fn a_broken_seen_file_refuses_and_is_left_as_it_was() {
        let h = household();
        h.dir.write(SEEN_FILE, b"{not json").unwrap();
        refused(h.open(&h.peer_says(NOW), NOW), |e| {
            matches!(e, Refused::State(_))
        });
        assert_eq!(h.dir.read(SEEN_FILE).unwrap().unwrap(), b"{not json");
    }

    #[test]
    fn an_oversized_or_malformed_envelope_is_refused() {
        let h = household();
        let sealed = envelope(&h.peer_says(NOW));
        let body = sealed["body"].as_str().unwrap();
        let signature = sealed["signature"].as_str().unwrap();
        refused(h.open(&vec![b' '; MAX_BYTES + 1], NOW), |e| {
            matches!(e, Refused::TooLarge)
        });
        let big = new(PEER, ME, NOW, "test", json!("x".repeat(MAX_BYTES))).unwrap();
        refused(h.open(&seal(&h.peer, &big).unwrap(), NOW), |e| {
            matches!(e, Refused::TooLarge)
        });
        for bad in [
            b"".to_vec(),
            b"{not json".to_vec(),
            serde_json::to_vec(&json!({"body": body})).unwrap(),
            serde_json::to_vec(&json!({"body": body, "signature": signature, "x": 1})).unwrap(),
            resealed(body, "%%%"),
            resealed("{not json", signature),
        ] {
            refused(h.open(&bad, NOW), |e| matches!(e, Refused::Malformed));
        }
        // A body signed correctly but with a nonce that is not 64 hex.
        // Each fails exactly one half of the check: CI's `&&` → `||` mutant
        // survived the first form, which failed both (verifier round 1, I1).
        for nonce in [
            "short".to_owned(),
            "ab".repeat(16),                     // hex, 32 long
            "a".repeat(63),                      // hex, one short
            "a".repeat(65),                      // hex, one long
            "g".repeat(64),                      // 64 long, not hex
            "A".repeat(64),                      // upper case
            format!("{}z", "0".repeat(63)),      // one bad character
            format!("{}\u{e9}", "0".repeat(62)), // 64 bytes, not ASCII
        ] {
            let mut m = new(PEER, ME, NOW, "test", json!(null)).unwrap();
            m.nonce = nonce;
            refused(h.open(&seal(&h.peer, &m).unwrap(), NOW), |e| {
                matches!(e, Refused::Malformed)
            });
        }
        assert!(!h.dir.exists(SEEN_FILE));
    }

    // CI's `>` → `>=` mutant survived (verifier nit): an envelope of exactly
    // the limit is accepted, one byte more is refused.
    #[test]
    fn an_envelope_of_exactly_the_limit_is_accepted() {
        let h = household();
        let sized = |n: usize| {
            let m = new(PEER, ME, NOW, "test", json!("x".repeat(n))).unwrap();
            seal(&h.peer, &m).unwrap()
        };
        let pad = 65_536 - sized(0).len();
        let exact = sized(pad);
        assert_eq!(exact.len(), 65_536);
        h.open(&exact, NOW).unwrap();
        refused(h.open(&sized(pad + 1), NOW), |e| {
            matches!(e, Refused::TooLarge)
        });
    }

    // Survived CI's mutation run as an empty formatter (verifier nit).
    #[test]
    fn each_seal_error_says_what_went_wrong() {
        assert_eq!(
            SealError::Sign(NodeKeyError::Random).to_string(),
            "the message could not be signed: the system's random source failed"
        );
        let json = serde_json::from_str::<u8>("x").unwrap_err();
        let said = json.to_string();
        assert_eq!(
            SealError::Json(json).to_string(),
            format!("the message could not be written: {said}")
        );
    }

    // Every other copy is refused as a replay, never by a write that raced:
    // without the lock, two copies read the list before either writes it,
    // and the loser fails on the shared temporary file or is accepted too
    // (hand mutant M14 survived the first form of this test).
    #[test]
    fn the_same_message_sent_at_once_is_accepted_exactly_once() {
        let h = household();
        let registry = h.registry();
        for round in 0..20 {
            let sealed = h.peer_says(NOW + round);
            let barrier = std::sync::Barrier::new(8);
            let results: Vec<Result<Message, Refused>> = std::thread::scope(|s| {
                let handles: Vec<_> = (0..8)
                    .map(|_| {
                        let dir = StateDir::open(h.dir.root()).unwrap();
                        let (registry, sealed, barrier) = (&registry, &sealed, &barrier);
                        s.spawn(move || {
                            barrier.wait();
                            open(&dir, registry, sealed, NOW + round)
                        })
                    })
                    .collect();
                handles.into_iter().map(|h| h.join().unwrap()).collect()
            });
            assert_eq!(
                results.iter().filter(|r| r.is_ok()).count(),
                1,
                "round {round}: {results:?}"
            );
            assert!(
                results
                    .iter()
                    .all(|r| matches!(r, Ok(_) | Err(Refused::Replayed))),
                "round {round}: {results:?}"
            );
        }
    }

    #[test]
    fn each_refusal_says_what_went_wrong() {
        assert_eq!(
            Refused::TooOld.to_string(),
            "the message was sent more than 60 s ago"
        );
        assert_eq!(
            Refused::TooLarge.to_string(),
            "the message is larger than 65536 bytes"
        );
        assert_eq!(
            Refused::SeenFull.to_string(),
            "4096 messages within the window: refused"
        );
    }
}
