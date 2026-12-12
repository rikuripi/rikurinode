//! The new node's `Hello` and the host's admission (household task 3, part
//! 5c, spec §0c items 2 and 3, the Build Record): the first message of the
//! transfer, sealed under the join's session key, carries the new node's id
//! (`node-uuid.json`) and its node key's public point; the host admits it
//! only if neither is already in its registry, and gives it the lowest
//! `rikuriNN` name no member of the registry has. The host's write of its
//! registry is `household::add_pending`; nothing calls it from the join yet
//! (the `Household` and `Installed` messages come with the next piece).
//! Record: docs/build-records/2026-12-11-household-t3-join.md

use std::fmt;

use base64ct::{Base64, Encoding};
use serde::{Deserialize, Serialize};

use crate::hostname::{self, NodeName};
use crate::household::{self, Member};
use crate::join_transfer::{Channel, SealError};
use crate::node_id;

/// The kind `Hello` is sealed as.
pub const HELLO: &str = "hello";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HelloWire {
    uuid: String,
    key: String,
}

/// The new node, as its `Hello` names it: checked, never taken on trust.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Joiner {
    pub uuid: String,
    /// Its node key's uncompressed P-384 point.
    pub key: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HelloError {
    Seal(SealError),
    /// It opened but is not a `Hello` this node accepts: why.
    Malformed(String),
}

impl fmt::Display for HelloError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HelloError::Seal(e) => write!(f, "{e}"),
            HelloError::Malformed(why) => write!(f, "the new node's hello is refused: {why}"),
        }
    }
}

impl std::error::Error for HelloError {}

impl From<SealError> for HelloError {
    fn from(e: SealError) -> Self {
        HelloError::Seal(e)
    }
}

/// The new node's side: its id and key, sealed.
pub fn seal_hello(channel: &mut Channel, uuid: &str, key: &[u8]) -> Result<Vec<u8>, HelloError> {
    let wire = HelloWire {
        uuid: uuid.to_owned(),
        key: Base64::encode_string(key),
    };
    let plain = serde_json::to_vec(&wire).map_err(|e| HelloError::Malformed(e.to_string()))?;
    Ok(channel.seal(HELLO, &plain)?)
}

/// The host's side: the new node's id and key, if the message opens and
/// both are well formed.
pub fn open_hello(channel: &mut Channel, sealed: &[u8]) -> Result<Joiner, HelloError> {
    let plain = channel.open(HELLO, sealed)?;
    let malformed = HelloError::Malformed;
    let wire: HelloWire = serde_json::from_slice(&plain)
        .map_err(|e| malformed(format!("not the hello's JSON: {e}")))?;
    if !node_id::is_v4(&wire.uuid) {
        return Err(malformed(format!(
            "{:?} is not a version-4 UUID",
            wire.uuid
        )));
    }
    let key = Base64::decode_vec(&wire.key)
        .map_err(|_| malformed("the key is not standard base64".to_owned()))?;
    if !household::is_p384_point(&key) {
        return Err(malformed("the key is not a P-384 public key".to_owned()));
    }
    Ok(Joiner {
        uuid: wire.uuid,
        key,
    })
}

/// Why the host does not admit a new node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotAdmitted {
    /// Its id is already in the registry (removed or not: ids are never
    /// listed twice).
    AlreadyMember(String),
    /// Its node key is already another member's.
    KeyInUse(String),
    /// Every `rikuriNN` name is some member's.
    NoName,
}

impl fmt::Display for NotAdmitted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NotAdmitted::AlreadyMember(name) => {
                write!(f, "this node is already in your household, as {name}")
            }
            NotAdmitted::KeyInUse(name) => {
                write!(f, "this node's key is already {name}'s in your household")
            }
            NotAdmitted::NoName => {
                f.write_str("your household has no free name left (rikuri01 to rikuri99)")
            }
        }
    }
}

/// The name the host gives `joiner`, if it admits it: the lowest
/// `rikuriNN` no member of `members` has, removed members included (their
/// entries stay until task 6 removes them).
pub fn admit(members: &[Member], joiner: &Joiner) -> Result<NodeName, NotAdmitted> {
    // The registry's keys are standard base64, which has one spelling per
    // key (base64ct refuses any other), so the strings compare as the keys.
    let key = Base64::encode_string(&joiner.key);
    for member in members {
        if member.uuid == joiner.uuid {
            return Err(NotAdmitted::AlreadyMember(member.name.clone()));
        }
        if member.key == key {
            return Err(NotAdmitted::KeyInUse(member.name.clone()));
        }
    }
    hostname::candidates()
        .find(|name| {
            !members
                .iter()
                .any(|m| m.name.eq_ignore_ascii_case(name.as_str()))
        })
        .ok_or(NotAdmitted::NoName)
}
