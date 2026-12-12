//! The node join (household plan P4, D31; the owner's option 1 of 2026-12-11:
//! "build the join from ring"): a fresh key exchange inside the TLS connection
//! between the two nodes, the host's key committed before it is revealed, a
//! 6-digit check derived from the exchange that the owner compares on both
//! screens, and the 8-digit code proved by an HMAC keyed by the code over the
//! whole exchange, with a 5-try limit on the new node.
//!
//! The **host** is the signed-in node where the owner types the code; the
//! **joiner** is the new node whose screen shows it. Messages, in order:
//! `Commit` (host), `Offer` (joiner), `Reveal` (host), then, after the owner
//! confirmed that both screens show the same check, the host's `Proof` and the
//! joiner's `Proof`. Both sides feed in the same `channel` bytes: the TLS
//! exporter value of the connection that carries the messages.
//!
//! What it buys and what it does not (written up in the Build Record): a relay
//! that runs the exchange with both sides sees two different checks (the
//! commitment stops it searching for keys that make them equal, one chance in
//! a million); an observer cannot test code guesses against a proof, because
//! the proofs also depend on the ECDH secret; but a relay that the owner lets
//! through by confirming two different checks would learn the code from the
//! host's proof. The comparison of the check is therefore the step that stops
//! a relay; the code proves that the owner stands at the new node.
//!
//! Algorithms (threat model T27's inventory): ECDH P-384 for the exchange,
//! SHA-384 for the commitment and the transcript, HKDF-SHA-384 for the check
//! and the keys, HMAC-SHA-384 for the proofs; all from ring.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

use std::fmt;
use std::sync::Mutex;

use ring::agreement::{ECDH_P384, EphemeralPrivateKey, UnparsedPublicKey, agree_ephemeral};
use ring::digest::{Context, SHA384};
use ring::hkdf::{self, HKDF_SHA384};
use ring::hmac;
use ring::rand::SystemRandom;

use crate::random::{self, RandomError};

/// The code on the new node's screen: 8 digits, shown as `1234-5678` (D31).
pub const CODE_DIGITS: usize = 8;
/// The check both screens show.
pub const CHECK_DIGITS: usize = 6;
/// Tries per code in all, counted on the new node.
pub const MAX_TRIES: u32 = 5;
/// A code is dead this long after it was made.
pub const CODE_LIFETIME_SECS: u64 = 10 * 60;
/// An uncompressed P-384 point.
pub const PUBLIC_LEN: usize = 97;
pub const NONCE_LEN: usize = 32;
/// An HMAC-SHA-384 tag.
pub const PROOF_LEN: usize = 48;

const COMMIT_LABEL: &[u8] = b"rikuri-join-commit-v1\0";
const TRANSCRIPT_LABEL: &[u8] = b"rikuri-join-transcript-v1\0";
const CHECK_INFO: &[u8] = b"rikuri-join-check-v1";
const BIND_INFO: &[u8] = b"rikuri-join-bind-v1";
const SESSION_INFO: &[u8] = b"rikuri-join-session-v1";
const HOST_ROLE: &[u8] = b"rikuri-join-proof-host-v1\0";
const JOINER_ROLE: &[u8] = b"rikuri-join-proof-joiner-v1\0";
/// The largest multiple of 10^8 below 2^32: random values at or above it are
/// drawn again, so every code is equally likely.
const CODE_DRAW_LIMIT: u32 = 4_200_000_000;

/// The 8 digits, as ASCII. Never printed by `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct Code([u8; CODE_DIGITS]);

impl fmt::Debug for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Code(..)")
    }
}

impl Code {
    /// A new code, every one of the 10^8 equally likely.
    pub fn new() -> Result<Code, RandomError> {
        loop {
            if let Some(code) = Code::from_draw(u32::from_be_bytes(random::bytes::<4>()?)) {
                return Ok(code);
            }
        }
    }

    /// One random draw as a code, or `None` for a draw at or above
    /// [`CODE_DRAW_LIMIT`], which would make the lower codes more likely.
    fn from_draw(draw: u32) -> Option<Code> {
        if draw >= CODE_DRAW_LIMIT {
            return None;
        }
        let text = format!("{:08}", draw % 100_000_000);
        let mut digits = [0u8; CODE_DIGITS];
        digits.copy_from_slice(text.as_bytes());
        Some(Code(digits))
    }

    /// A typed code: 8 ASCII digits, optionally split 4 and 4 by one `-` or
    /// one space, with spaces around the whole allowed.
    pub fn parse(text: &str) -> Option<Code> {
        let text = text.trim_matches(' ');
        let bytes = text.as_bytes();
        let compact: Vec<u8> = match bytes.len() {
            8 => bytes.to_vec(),
            9 if bytes[4] == b'-' || bytes[4] == b' ' => [&bytes[..4], &bytes[5..]].concat(),
            _ => return None,
        };
        if !compact.iter().all(u8::is_ascii_digit) {
            return None;
        }
        let mut digits = [0u8; CODE_DIGITS];
        digits.copy_from_slice(&compact);
        Some(Code(digits))
    }

    /// `1234-5678`.
    pub fn display(&self) -> String {
        let text = String::from_utf8_lossy(&self.0);
        format!("{}-{}", &text[..4], &text[4..])
    }
}

/// The 6-digit check, shown with leading zeros.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Check(u32);

impl fmt::Display for Check {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:06}", self.0)
    }
}

/// Host → joiner: SHA-384 of the host's key and nonce.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit(pub [u8; 48]);

/// Joiner → host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub public: Vec<u8>,
    pub nonce: [u8; NONCE_LEN],
}

/// Host → joiner: what the commitment hid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reveal {
    pub public: Vec<u8>,
    pub nonce: [u8; NONCE_LEN],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proof(pub [u8; PROOF_LEN]);

/// The key both sides hold after a join, for what the host sends next.
pub struct SessionKey([u8; 32]);

impl SessionKey {
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// A key from fixed bytes, for unit tests in this crate only.
    #[cfg(test)]
    pub(crate) fn from_test_bytes(bytes: [u8; 32]) -> SessionKey {
        SessionKey(bytes)
    }
}

impl fmt::Debug for SessionKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SessionKey(..)")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinError {
    /// The system's random source failed.
    Random,
    /// A public key of the wrong length.
    BadKey,
    /// The host's reveal does not match its commitment.
    CommitMismatch,
    /// The ECDH agreement refused the peer's key (not a P-384 point).
    KeyExchange,
    /// The joiner refused the host's proof; the try counted.
    WrongCode { tries_left: u32 },
    /// The code already joined a node.
    CodeUsed,
    /// The code is older than its lifetime, or the clock reads earlier than
    /// when it was made.
    CodeExpired,
    /// Five tries were made with this code.
    NoTriesLeft,
    /// The host refused the joiner's proof.
    ProofRefused,
}

impl fmt::Display for JoinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JoinError::Random => f.write_str("the system's random source failed"),
            JoinError::BadKey => f.write_str("the other node sent a key of the wrong length"),
            JoinError::CommitMismatch => {
                f.write_str("the other node's key does not match what it committed to")
            }
            JoinError::KeyExchange => f.write_str("the other node's key is not a P-384 point"),
            JoinError::WrongCode { tries_left } => {
                write!(f, "the code is wrong; {tries_left} tries left")
            }
            JoinError::CodeUsed => f.write_str("this code has already been used"),
            JoinError::CodeExpired => f.write_str("this code has expired"),
            JoinError::NoTriesLeft => f.write_str("this code has had its five tries"),
            JoinError::ProofRefused => f.write_str("the new node did not prove the code"),
        }
    }
}

impl std::error::Error for JoinError {}

impl From<RandomError> for JoinError {
    fn from(_: RandomError) -> Self {
        JoinError::Random
    }
}

/// What both sides derive once the exchange is complete.
struct Secrets {
    check: Check,
    transcript: [u8; 48],
    bind: [u8; 48],
    session: [u8; 32],
}

struct Len(usize);

impl hkdf::KeyType for Len {
    fn len(&self) -> usize {
        self.0
    }
}

fn expand<const N: usize>(prk: &hkdf::Prk, info: &[u8]) -> Result<[u8; N], JoinError> {
    let mut out = [0u8; N];
    prk.expand(&[info], Len(N))
        .and_then(|okm| okm.fill(&mut out))
        .map_err(|_| JoinError::KeyExchange)?;
    Ok(out)
}

fn commitment(public: &[u8], nonce: &[u8; NONCE_LEN]) -> [u8; 48] {
    let mut ctx = Context::new(&SHA384);
    ctx.update(COMMIT_LABEL);
    ctx.update(public);
    ctx.update(nonce);
    let mut out = [0u8; 48];
    out.copy_from_slice(ctx.finish().as_ref());
    out
}

fn put(ctx: &mut Context, part: &[u8]) {
    ctx.update(&(part.len() as u64).to_be_bytes());
    ctx.update(part);
}

fn ephemeral() -> Result<(EphemeralPrivateKey, Vec<u8>), JoinError> {
    let private = EphemeralPrivateKey::generate(&ECDH_P384, &SystemRandom::new())
        .map_err(|_| JoinError::Random)?;
    let public = private
        .compute_public_key()
        .map_err(|_| JoinError::Random)?
        .as_ref()
        .to_vec();
    Ok((private, public))
}

struct Exchange<'a> {
    channel: &'a [u8],
    commit: &'a [u8; 48],
    joiner_public: &'a [u8],
    joiner_nonce: &'a [u8; NONCE_LEN],
    host_public: &'a [u8],
    host_nonce: &'a [u8; NONCE_LEN],
}

/// SHA-384 over a label and every part of the exchange, each length-prefixed.
fn transcript(parts: &Exchange<'_>) -> [u8; 48] {
    let mut ctx = Context::new(&SHA384);
    ctx.update(TRANSCRIPT_LABEL);
    for part in [
        parts.channel,
        &parts.commit[..],
        parts.joiner_public,
        &parts.joiner_nonce[..],
        parts.host_public,
        &parts.host_nonce[..],
    ] {
        put(&mut ctx, part);
    }
    let mut out = [0u8; 48];
    out.copy_from_slice(ctx.finish().as_ref());
    out
}

/// The transcript, the ECDH secret and what HKDF derives from them.
fn derive(
    private: EphemeralPrivateKey,
    peer: &[u8],
    parts: &Exchange<'_>,
) -> Result<Secrets, JoinError> {
    if peer.len() != PUBLIC_LEN {
        return Err(JoinError::BadKey);
    }
    let transcript = transcript(parts);
    let salt = hkdf::Salt::new(HKDF_SHA384, &transcript);
    let prk = agree_ephemeral(
        private,
        &UnparsedPublicKey::new(&ECDH_P384, peer),
        |shared| salt.extract(shared),
    )
    .map_err(|_| JoinError::KeyExchange)?;
    let check_bytes: [u8; 8] = expand(&prk, CHECK_INFO)?;
    let check = Check((u64::from_be_bytes(check_bytes) % 1_000_000) as u32);
    Ok(Secrets {
        check,
        transcript,
        bind: expand(&prk, BIND_INFO)?,
        session: expand(&prk, SESSION_INFO)?,
    })
}

fn proof_message(role: &[u8], secrets: &Secrets) -> Vec<u8> {
    [role, &secrets.transcript[..], &secrets.bind[..]].concat()
}

fn prove(role: &[u8], code: &Code, secrets: &Secrets) -> Proof {
    let key = hmac::Key::new(hmac::HMAC_SHA384, &code.0);
    let tag = hmac::sign(&key, &proof_message(role, secrets));
    let mut out = [0u8; PROOF_LEN];
    out.copy_from_slice(tag.as_ref());
    Proof(out)
}

/// Constant-time, through ring.
fn verify(role: &[u8], code: &Code, secrets: &Secrets, proof: &Proof) -> bool {
    let key = hmac::Key::new(hmac::HMAC_SHA384, &code.0);
    hmac::verify(&key, &proof_message(role, secrets), &proof.0).is_ok()
}

/// The host after sending its commitment.
pub struct HostStart {
    private: EphemeralPrivateKey,
    public: Vec<u8>,
    nonce: [u8; NONCE_LEN],
    commit: [u8; 48],
    channel: Vec<u8>,
}

/// The host once the exchange is complete: shows the check.
pub struct HostKeyed {
    secrets: Secrets,
}

/// The host after the owner confirmed that both screens show the same check.
pub struct HostConfirmed {
    secrets: Secrets,
}

/// The joiner after sending its offer.
pub struct JoinerStart {
    private: EphemeralPrivateKey,
    public: Vec<u8>,
    nonce: [u8; NONCE_LEN],
    commit: [u8; 48],
    channel: Vec<u8>,
}

/// The joiner once the exchange is complete: shows the check.
pub struct JoinerKeyed {
    secrets: Secrets,
}

pub fn host_start(channel: &[u8]) -> Result<(HostStart, Commit), JoinError> {
    let (private, public) = ephemeral()?;
    let nonce = random::bytes::<NONCE_LEN>()?;
    let commit = commitment(&public, &nonce);
    Ok((
        HostStart {
            private,
            public,
            nonce,
            commit,
            channel: channel.to_vec(),
        },
        Commit(commit),
    ))
}

impl HostStart {
    pub fn offer(self, offer: &Offer) -> Result<(HostKeyed, Reveal), JoinError> {
        let parts = Exchange {
            channel: &self.channel,
            commit: &self.commit,
            joiner_public: &offer.public,
            joiner_nonce: &offer.nonce,
            host_public: &self.public,
            host_nonce: &self.nonce,
        };
        let secrets = derive(self.private, &offer.public, &parts)?;
        Ok((
            HostKeyed { secrets },
            Reveal {
                public: self.public,
                nonce: self.nonce,
            },
        ))
    }
}

impl HostKeyed {
    pub fn check(&self) -> Check {
        self.secrets.check
    }

    /// The owner saw the same check on both screens.
    pub fn confirm(self) -> HostConfirmed {
        HostConfirmed {
            secrets: self.secrets,
        }
    }
}

impl HostConfirmed {
    /// The host's proof of the code the owner typed.
    pub fn prove(&self, code: &Code) -> Proof {
        prove(HOST_ROLE, code, &self.secrets)
    }

    /// The joiner's proof: the session key only if it proves the same code
    /// over the same exchange.
    pub fn finish(self, code: &Code, joiner: &Proof) -> Result<SessionKey, JoinError> {
        if verify(JOINER_ROLE, code, &self.secrets, joiner) {
            Ok(SessionKey(self.secrets.session))
        } else {
            Err(JoinError::ProofRefused)
        }
    }
}

pub fn joiner_start(channel: &[u8], commit: &Commit) -> Result<(JoinerStart, Offer), JoinError> {
    let (private, public) = ephemeral()?;
    let nonce = random::bytes::<NONCE_LEN>()?;
    let offer = Offer {
        public: public.clone(),
        nonce,
    };
    Ok((
        JoinerStart {
            private,
            public,
            nonce,
            commit: commit.0,
            channel: channel.to_vec(),
        },
        offer,
    ))
}

impl JoinerStart {
    pub fn reveal(self, reveal: &Reveal) -> Result<JoinerKeyed, JoinError> {
        let expected = commitment(&reveal.public, &reveal.nonce);
        if !bool::from(subtle::ConstantTimeEq::ct_eq(
            &expected[..],
            &self.commit[..],
        )) {
            return Err(JoinError::CommitMismatch);
        }
        let parts = Exchange {
            channel: &self.channel,
            commit: &self.commit,
            joiner_public: &self.public,
            joiner_nonce: &self.nonce,
            host_public: &reveal.public,
            host_nonce: &reveal.nonce,
        };
        let secrets = derive(self.private, &reveal.public, &parts)?;
        Ok(JoinerKeyed { secrets })
    }
}

impl JoinerKeyed {
    pub fn check(&self) -> Check {
        self.secrets.check
    }

    /// Checks the host's proof against this node's code, counting the try
    /// first, under the gate's lock; answers with this node's proof only if
    /// the host's passed. Every call ends this exchange: a new try needs a new
    /// exchange.
    pub fn answer(
        self,
        gate: &CodeGate,
        now: u64,
        host: &Proof,
    ) -> Result<(Proof, SessionKey), JoinError> {
        let mut state = gate.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.used {
            return Err(JoinError::CodeUsed);
        }
        if now < state.made || now - state.made >= CODE_LIFETIME_SECS {
            return Err(JoinError::CodeExpired);
        }
        if state.tries >= MAX_TRIES {
            return Err(JoinError::NoTriesLeft);
        }
        state.tries += 1;
        if !verify(HOST_ROLE, &state.code, &self.secrets, host) {
            return Err(JoinError::WrongCode {
                tries_left: MAX_TRIES - state.tries,
            });
        }
        state.used = true;
        let proof = prove(JOINER_ROLE, &state.code, &self.secrets);
        Ok((proof, SessionKey(self.secrets.session)))
    }
}

struct GateState {
    code: Code,
    made: u64,
    tries: u32,
    used: bool,
}

/// The new node's code and its tries, in memory only: a restart makes a new
/// code with five new tries, which takes the person at the machine.
pub struct CodeGate {
    state: Mutex<GateState>,
}

impl CodeGate {
    /// A new random code, made at `now` (seconds since 1970).
    pub fn new(now: u64) -> Result<CodeGate, RandomError> {
        Ok(CodeGate::with_code(Code::new()?, now))
    }

    pub fn with_code(code: Code, now: u64) -> CodeGate {
        CodeGate {
            state: Mutex::new(GateState {
                code,
                made: now,
                tries: 0,
                used: false,
            }),
        }
    }

    /// For the new node's screen.
    pub fn code(&self) -> Code {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .code
            .clone()
    }

    pub fn tries_used(&self) -> u32 {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).tries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_check_below_100000_keeps_its_leading_zeros() {
        assert_eq!(Check(42).to_string(), "000042");
        assert_eq!(Check(999_999).to_string(), "999999");
    }

    /// Every code equally likely: the draw limit is the largest multiple of
    /// 10^8 that fits in 32 bits.
    #[test]
    fn the_code_draw_limit_is_the_last_whole_multiple() {
        assert_eq!(CODE_DRAW_LIMIT % 100_000_000, 0);
        assert!(u64::from(CODE_DRAW_LIMIT) + 100_000_000 > u64::from(u32::MAX) + 1);
    }

    #[test]
    fn the_code_lifetime_is_ten_minutes() {
        assert_eq!(CODE_LIFETIME_SECS, 600);
    }

    fn secrets(transcript: u8, bind: u8) -> Secrets {
        Secrets {
            check: Check(0),
            transcript: [transcript; 48],
            bind: [bind; 48],
            session: [0; 32],
        }
    }

    /// The proof covers the ECDH secret (through the binding key): someone
    /// who saw only the messages cannot test code guesses against it.
    #[test]
    fn a_proof_depends_on_the_binding_key_and_the_transcript() {
        let code = Code(*b"12345678");
        let base = prove(HOST_ROLE, &code, &secrets(1, 1));
        assert_ne!(base, prove(HOST_ROLE, &code, &secrets(1, 2)));
        assert_ne!(base, prove(HOST_ROLE, &code, &secrets(2, 1)));
        assert!(verify(HOST_ROLE, &code, &secrets(1, 1), &base));
        assert!(!verify(HOST_ROLE, &code, &secrets(1, 2), &base));
        assert!(!verify(HOST_ROLE, &code, &secrets(2, 1), &base));
    }

    /// Every part of the exchange is in the transcript, and the length
    /// prefixes keep a byte from moving between two parts unseen. (The keys
    /// and the host's nonce are also bound by the ECDH secret and the
    /// commitment; the transcript holds them all the same.)
    #[test]
    fn the_transcript_covers_every_part_of_the_exchange() {
        let (c, k, n) = ([1u8; 48], [2u8; PUBLIC_LEN], [3u8; NONCE_LEN]);
        let base = Exchange {
            channel: b"ab",
            commit: &c,
            joiner_public: &k,
            joiner_nonce: &n,
            host_public: &k,
            host_nonce: &n,
        };
        let t = transcript(&base);
        let (c2, k2, n2) = ([9u8; 48], [8u8; PUBLIC_LEN], [7u8; NONCE_LEN]);
        let variants = [
            Exchange {
                channel: b"ac",
                ..base
            },
            Exchange {
                commit: &c2,
                ..base
            },
            Exchange {
                joiner_public: &k2,
                ..base
            },
            Exchange {
                joiner_nonce: &n2,
                ..base
            },
            Exchange {
                host_public: &k2,
                ..base
            },
            Exchange {
                host_nonce: &n2,
                ..base
            },
        ];
        for (i, variant) in variants.iter().enumerate() {
            assert_ne!(transcript(variant), t, "part {i} left out");
        }
        // Moving a byte from the channel into the next part changes it.
        let short = Exchange {
            channel: b"a",
            ..base
        };
        assert_ne!(transcript(&short), t);
        // Without the length prefixes these two would hash the same bytes:
        // one byte moved along from the channel into the joiner's key.
        let mut moved_commit = [0u8; 48];
        moved_commit[0] = b'b';
        moved_commit[1..].copy_from_slice(&c[..47]);
        let moved_key = [&c[47..], &k[..]].concat();
        let shifted = Exchange {
            channel: b"a",
            commit: &moved_commit,
            joiner_public: &moved_key,
            ..base
        };
        assert_ne!(transcript(&shifted), t);
    }

    /// The session key and the shown check come from different HKDF outputs:
    /// the check, shown on two screens, reveals nothing of the key.
    #[test]
    fn the_session_key_is_not_the_checks_source() {
        let (host, commit) = host_start(b"c").unwrap();
        let (joiner, offer) = joiner_start(b"c", &commit).unwrap();
        let (_host, reveal) = host.offer(&offer).unwrap();
        let keyed = joiner.reveal(&reveal).unwrap();
        let s = &keyed.secrets;
        let mut head = [0u8; 8];
        head.copy_from_slice(&s.session[..8]);
        assert_ne!(
            (u64::from_be_bytes(head) % 1_000_000) as u32,
            s.check.0,
            "chance one in a million"
        );
        assert_ne!(&s.session[..], &s.bind[..32]);
    }

    #[test]
    fn a_draw_at_or_above_the_limit_is_drawn_again() {
        assert_eq!(Code::from_draw(4_200_000_000), None);
        assert_eq!(Code::from_draw(u32::MAX), None);
        assert_eq!(
            Code::from_draw(4_199_999_999).map(|c| c.display()),
            Some("9999-9999".to_owned())
        );
        assert_eq!(
            Code::from_draw(100_000_007).map(|c| c.display()),
            Some("0000-0007".to_owned())
        );
    }
}
