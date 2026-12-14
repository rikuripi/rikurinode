//! One-time sign-in tickets from the household's front door to a node's own
//! pages (household plan P3; §10 question 7, answer 1a, owner 2026-12-12):
//! sessions stay per node, so the link from `rikuri.local` to a node carries
//! a ticket the node exchanges for its own session, sparing the owner a
//! second password.
//!
//! A ticket is a sealed node-to-node message (`message.rs`: the sender's
//! pinned key, the named node the recipient, within the 60 s window, never
//! replayed, so single use across a restart too) of kind [`KIND`] whose
//! payload is exactly `{}`. It travels as unpadded base64url, in the URL's
//! fragment, so no server or log sees it on the way.
//!
//! [`read`] proves only that a current peer sent it; the API
//! (`http.rs`) then takes it only when that peer is the node this node
//! itself sees hosting `rikuri.local` (`election::heard_host`; verifier
//! I1 at cb2dd57, owner 2026-12-14), so no other node's key opens a
//! session here.
//! Record: docs/build-records/2026-12-13-household-t4b-election.md

use std::fmt;

use base64ct::{Base64UrlUnpadded, Encoding};

use crate::household::Registry;
use crate::message::{self, Refused, SealError};
use crate::node_key::NodeKey;
use crate::random::RandomError;
use crate::state::StateDir;

/// The message kind.
pub const KIND: &str = "sign-in-ticket";
/// A longer ticket is refused before it is decoded (a ticket the issuer
/// makes fits, which the tests check); the API's body limit (16 KiB)
/// bounds every request anyway.
pub const MAX_TEXT: usize = 2048;

/// Why a ticket could not be made or was refused.
#[derive(Debug)]
pub enum TicketError {
    /// No randomness for the nonce.
    Random,
    /// The node key could not sign, or the message could not be written.
    Seal(SealError),
    /// Longer than [`MAX_TEXT`].
    TooLong,
    /// Not unpadded base64url.
    NotBase64,
    /// The message layer refused it.
    Refused(Refused),
    /// A valid message of another kind.
    WrongKind,
    /// A ticket whose payload is not exactly `{}`.
    BadPayload,
}

impl fmt::Display for TicketError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TicketError::Random => f.write_str("ticket: the system's random source failed"),
            TicketError::Seal(e) => write!(f, "ticket not sealed: {e}"),
            TicketError::TooLong => write!(f, "ticket refused: longer than {MAX_TEXT} characters"),
            TicketError::NotBase64 => f.write_str("ticket refused: not in the expected encoding"),
            TicketError::Refused(e) => write!(f, "ticket refused: {e}"),
            TicketError::WrongKind => f.write_str("ticket refused: another kind of message"),
            TicketError::BadPayload => f.write_str("ticket refused: its payload is malformed"),
        }
    }
}

impl std::error::Error for TicketError {}

impl From<RandomError> for TicketError {
    fn from(_: RandomError) -> Self {
        TicketError::Random
    }
}

/// A ticket from this node (`from`) for the node `to`, dated `now_unix`.
pub fn make(key: &NodeKey, from: &str, to: &str, now_unix: u64) -> Result<String, TicketError> {
    let m = message::new(from, to, now_unix, KIND, serde_json::json!({}))?;
    let sealed = message::seal(key, &m).map_err(TicketError::Seal)?;
    Ok(Base64UrlUnpadded::encode_string(&sealed))
}

/// The issuer of `ticket` received at `now_unix`, if it is a live ticket
/// for this node; its nonce is then recorded, so it is refused from now on.
pub fn read(
    dir: &StateDir,
    registry: &Registry,
    ticket: &str,
    now_unix: u64,
) -> Result<String, TicketError> {
    if ticket.len() > MAX_TEXT {
        return Err(TicketError::TooLong);
    }
    let envelope = Base64UrlUnpadded::decode_vec(ticket).map_err(|_| TicketError::NotBase64)?;
    let m = message::open(dir, registry, &envelope, now_unix).map_err(TicketError::Refused)?;
    if m.kind != KIND {
        return Err(TicketError::WrongKind);
    }
    if !m.payload.as_object().is_some_and(serde_json::Map::is_empty) {
        return Err(TicketError::BadPayload);
    }
    Ok(m.from)
}
