//! The transfer's sealed channel (household task 3, part 5c; the draft spec
//! in the Build Record, §0c): after both code proofs, the household passes
//! between the host and the new node sealed under the join's session key,
//! not only under TLS, whose server the host could not authenticate. Each
//! direction has its own AES-256-GCM key from HKDF-SHA-384 over the session
//! key, and a counter nonce, so a message is opened only once, in order, in
//! the direction it was sent, and as the kind it was sealed as.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

use std::fmt;

use crate::join::SessionKey;

/// The longest sealed message either side sends or opens.
pub const MAX_SEALED: usize = 64 * 1024;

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
    // RED STUB: no keys.
    sent: u64,
    received: u64,
}

impl Channel {
    pub fn new(key: &SessionKey, role: Role) -> Result<Channel, SealError> {
        // RED STUB: nothing derived.
        let _ = (key, role);
        Ok(Channel {
            sent: 0,
            received: 0,
        })
    }

    /// Seals `plain` as a message of `kind`, the next in this direction.
    pub fn seal(&mut self, kind: &str, plain: &[u8]) -> Result<Vec<u8>, SealError> {
        // RED STUB: sent in the clear.
        let _ = kind;
        self.sent += 1;
        Ok(plain.to_vec())
    }

    /// Opens the next message from the other side, which must be of `kind`.
    pub fn open(&mut self, kind: &str, sealed: &[u8]) -> Result<Vec<u8>, SealError> {
        // RED STUB: taken as it is.
        let _ = kind;
        self.received += 1;
        Ok(sealed.to_vec())
    }
}
