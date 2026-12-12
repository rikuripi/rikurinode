//! The transfer's `Household` and `Installed` messages, and the new node's
//! checks before it writes anything (household task 3, part 5c, spec §0c
//! items 4, 5's checks and 6's message, the Build Record).
//! Record: docs/build-records/2026-12-11-household-t3-join.md

use std::fmt;

use crate::hostname::NodeName;
use crate::household::{Registry, RegistryFile};
use crate::join_transfer::{Channel, SealError};
use crate::owner::OwnerFile;
use crate::state::StateDir;

/// The kinds the two messages are sealed as.
pub const HOUSEHOLD: &str = "household";
pub const INSTALLED: &str = "installed";

/// What the host sends the new node.
#[derive(Clone)]
pub struct Household {
    /// The household CA's certificate, DER.
    pub ca_cert: Vec<u8>,
    /// The household CA's key, PKCS#8 DER.
    pub ca_key: Vec<u8>,
    /// The owner's `owner.json`: the password hash, never the password.
    pub owner: OwnerFile,
    /// The registry as the new node receives it (it listed as joined).
    pub registry: RegistryFile,
    /// The name the host gave it.
    pub name: NodeName,
}

/// Never prints the CA key or the password hash.
impl fmt::Debug for Household {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Household")
            .field("ca_cert", &format_args!("{} bytes", self.ca_cert.len()))
            .field("ca_key", &format_args!("(withheld)"))
            .field("owner", &format_args!("(withheld)"))
            .field("registry", &self.registry)
            .field("name", &self.name)
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransferError {
    Seal(SealError),
    /// It opened but is not the message this node accepts: why.
    Malformed(String),
    /// It is well formed, but this node does not take it: why.
    Refused(String),
}

impl fmt::Display for TransferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TransferError::Seal(e) => write!(f, "{e}"),
            TransferError::Malformed(why) => write!(f, "the household's message is refused: {why}"),
            TransferError::Refused(why) => write!(f, "this node does not join: {why}"),
        }
    }
}

impl std::error::Error for TransferError {}

impl From<SealError> for TransferError {
    fn from(e: SealError) -> Self {
        TransferError::Seal(e)
    }
}

fn unbuilt() -> TransferError {
    TransferError::Refused("not built yet".to_owned())
}

/// The host's side: the household, sealed.
pub fn seal_household(
    _channel: &mut Channel,
    _household: &Household,
) -> Result<Vec<u8>, TransferError> {
    Err(unbuilt())
}

/// The new node's side: the household, if the message opens and is well
/// formed. Nothing in it is trusted yet: [`check_household`] follows.
pub fn open_household(_channel: &mut Channel, _sealed: &[u8]) -> Result<Household, TransferError> {
    Err(unbuilt())
}

/// The new node's side: it installed the household.
pub fn seal_installed(_channel: &mut Channel) -> Result<Vec<u8>, TransferError> {
    Err(unbuilt())
}

/// The host's side: the new node said it installed the household.
pub fn open_installed(_channel: &mut Channel, _sealed: &[u8]) -> Result<(), TransferError> {
    Err(unbuilt())
}

/// The new node's checks before it writes anything (spec §0c item 5).
pub fn check_household(
    _dir: &StateDir,
    _me: &str,
    _my_key: &[u8],
    _household: &Household,
) -> Result<Registry, TransferError> {
    Err(unbuilt())
}
