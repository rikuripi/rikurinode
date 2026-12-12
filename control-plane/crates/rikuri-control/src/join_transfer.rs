//! The transfer's sealed channel (household task 3, part 5c; the draft spec
//! in the Build Record, §0c): after both code proofs, the household passes
//! between the host and the new node sealed under the join's session key,
//! not only under TLS, whose server the host could not authenticate. Each
//! direction has its own AES-256-GCM key from HKDF-SHA-384 over the session
//! key, and a counter nonce, so a message is opened only once, in order, in
//! the direction it was sent, and as the kind it was sealed as.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

use std::fmt;

use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::hkdf::{HKDF_SHA384, Salt};

use crate::join::SessionKey;

/// The longest sealed message either side sends or opens.
pub const MAX_SEALED: usize = 64 * 1024;

const SALT: &[u8] = b"rikuri-join-transfer-v1";
const HOST_SENDS: &[u8] = b"host";
const JOINER_SENDS: &[u8] = b"joiner";

/// Which side of the join this channel is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Host,
    Joiner,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SealError {
    /// The message is longer than [`MAX_SEALED`].
    TooLarge,
    /// The counter reached its end: no more messages on this channel.
    Exhausted,
    /// The message did not open: tampered, replayed, out of order, sent the
    /// other way, of another kind, or under another session.
    Opened,
    /// The keys could not be derived.
    Key,
}

impl fmt::Display for SealError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SealError::TooLarge => write!(f, "a transfer message is longer than {MAX_SEALED} bytes"),
            SealError::Exhausted => f.write_str("the transfer channel has sent all it may"),
            SealError::Opened => f.write_str(
                "a transfer message did not open: it was changed, repeated, out of order, or not from this join",
            ),
            SealError::Key => f.write_str("the transfer keys could not be derived"),
        }
    }
}

impl std::error::Error for SealError {}

/// One side's sealed channel.
pub struct Channel {
    send: LessSafeKey,
    recv: LessSafeKey,
    sent: u64,
    received: u64,
}

fn direction_key(key: &SessionKey, info: &[u8]) -> Result<LessSafeKey, SealError> {
    let prk = Salt::new(HKDF_SHA384, SALT).extract(key.as_bytes());
    let info = [info];
    let okm = prk
        .expand(&info, &AES_256_GCM)
        .map_err(|_| SealError::Key)?;
    Ok(LessSafeKey::new(UnboundKey::from(okm)))
}

/// The nonce of message number `n` in one direction: four zero bytes, then
/// `n` big-endian. Each direction has its own key, so a nonce never repeats
/// under one key.
fn nonce(n: u64) -> Nonce {
    let mut bytes = [0u8; NONCE_LEN];
    bytes[4..].copy_from_slice(&n.to_be_bytes());
    Nonce::assume_unique_for_key(bytes)
}

impl Channel {
    pub fn new(key: &SessionKey, role: Role) -> Result<Channel, SealError> {
        let (send, recv) = match role {
            Role::Host => (HOST_SENDS, JOINER_SENDS),
            Role::Joiner => (JOINER_SENDS, HOST_SENDS),
        };
        Ok(Channel {
            send: direction_key(key, send)?,
            recv: direction_key(key, recv)?,
            sent: 0,
            received: 0,
        })
    }

    /// Seals `plain` as a message of `kind`, the next in this direction.
    pub fn seal(&mut self, kind: &str, plain: &[u8]) -> Result<Vec<u8>, SealError> {
        if plain.len() + AES_256_GCM.tag_len() > MAX_SEALED {
            return Err(SealError::TooLarge);
        }
        if self.sent == u64::MAX {
            return Err(SealError::Exhausted);
        }
        let mut sealed = plain.to_vec();
        self.send
            .seal_in_place_append_tag(nonce(self.sent), Aad::from(kind.as_bytes()), &mut sealed)
            .map_err(|_| SealError::Opened)?;
        self.sent += 1;
        Ok(sealed)
    }

    /// Opens the next message from the other side, which must be of `kind`.
    /// A message that does not open uses up nothing: the next try expects
    /// the same message number.
    pub fn open(&mut self, kind: &str, sealed: &[u8]) -> Result<Vec<u8>, SealError> {
        if sealed.len() > MAX_SEALED {
            return Err(SealError::TooLarge);
        }
        if self.received == u64::MAX {
            return Err(SealError::Exhausted);
        }
        let mut buf = sealed.to_vec();
        let plain = self
            .recv
            .open_in_place(nonce(self.received), Aad::from(kind.as_bytes()), &mut buf)
            .map_err(|_| SealError::Opened)?;
        let plain = plain.to_vec();
        self.received += 1;
        Ok(plain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The counters' end cannot be reached through messages (2^64 of them);
    // set it directly.
    #[test]
    fn a_channel_at_its_counters_end_seals_and_opens_nothing() {
        let key = SessionKey::from_test_bytes([5; 32]);
        let mut host = Channel::new(&key, Role::Host).unwrap();
        let mut joiner = Channel::new(&key, Role::Joiner).unwrap();
        host.sent = u64::MAX - 1;
        joiner.received = u64::MAX - 1;
        let last = host.seal("k", b"last").unwrap();
        assert_eq!(joiner.open("k", &last).unwrap(), b"last");
        assert_eq!(host.seal("k", b"more"), Err(SealError::Exhausted));
        assert_eq!(joiner.open("k", &last), Err(SealError::Exhausted));
    }

    // A known answer: the labels, the salt, the key per direction, the
    // nonce and the additional data are the wire format two versions must
    // share. Both sides of every other test run the same code, so only a
    // fixed answer catches a change to any of them. The three values were
    // computed independently (Python's `cryptography` AES-GCM and an RFC 5869
    // HKDF from `hmac`; the script is quoted in the Build Record).
    #[test]
    fn a_known_key_seals_a_known_message_to_known_bytes() {
        let key = SessionKey::from_test_bytes([5; 32]);
        let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
        let mut host = Channel::new(&key, Role::Host).unwrap();
        let mut joiner = Channel::new(&key, Role::Joiner).unwrap();
        assert_eq!(
            hex(&host.seal("household", b"abc").unwrap()),
            "9a53a6eb72eea17d73eb38f7273e0162b6879d"
        );
        assert_eq!(
            hex(&host.seal("household", b"abc").unwrap()),
            "9aaa08897eddd7c97157e523438df80153fa31"
        );
        assert_eq!(
            hex(&joiner.seal("hello", b"abc").unwrap()),
            "0a804df799088d1bcb3c9fc7bb75c61e9ca8b5"
        );
    }

    #[test]
    fn the_nonce_is_the_message_number_after_four_zero_bytes() {
        let n = nonce(0x0102_0304_0506_0708);
        assert_eq!(n.as_ref(), &[0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
    }
}
