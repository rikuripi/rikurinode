//! The transfer's `Household` and `Installed` messages, and the new node's
//! checks before it writes anything (household task 3, part 5c, spec §0c
//! items 4, 5's checks and 6's message, the Build Record). The host sends
//! the household CA (certificate and key), `owner.json` (the password hash,
//! never the password), the registry as the new node receives it, and the
//! name it gave; the new node opens it, refuses a malformed one with words,
//! and takes it only if it has no owner, the CA is a household CA, the
//! registry passes `household::check` as this node, the name is the
//! registry's for it and the hash is argon2id. The new node's ordered
//! writes ([`install`]) and the drivers over the join connection
//! ([`host_move`], [`joiner_transfer`]) follow.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

use std::fmt;

use base64ct::{Base64, Encoding};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::timeout;
use tracing::warn;

use crate::claim;
use crate::hostname::NodeName;
use crate::household::{self, AddError, HouseholdError, Registry, RegistryFile};
use crate::join::SessionKey;
use crate::join_hello::{self, HelloError};
use crate::join_link::STEP_TIMEOUT;
use crate::join_transfer::{Channel, MAX_SEALED, Role, SealError};
use crate::key_lost;
use crate::owner::{self, OwnerFile};
use crate::state::{StateDir, StateError};
use crate::tls;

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

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OwnerWire {
    password_hash: String,
    set_unix: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HouseholdWire {
    ca_cert: String,
    ca_key: String,
    owner: OwnerWire,
    registry: RegistryFile,
    name: String,
}

/// `Installed` carries nothing: `{}`.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct InstalledWire {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransferError {
    Seal(SealError),
    /// It opened but is not the message this node accepts: why.
    Malformed(String),
    /// It is well formed, but this node does not take it: why.
    Refused(String),
    /// Writing the household failed part way: what failed. The mark stays,
    /// so the next start forgets the folder.
    Install(String),
}

impl fmt::Display for TransferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TransferError::Seal(e) => write!(f, "{e}"),
            TransferError::Malformed(why) => write!(f, "the household's message is refused: {why}"),
            TransferError::Refused(why) => write!(f, "this node does not join: {why}"),
            TransferError::Install(why) => {
                write!(f, "this node could not install the household: {why}")
            }
        }
    }
}

impl std::error::Error for TransferError {}

impl From<SealError> for TransferError {
    fn from(e: SealError) -> Self {
        TransferError::Seal(e)
    }
}

fn to_json<T: Serialize>(value: &T) -> Result<Vec<u8>, TransferError> {
    serde_json::to_vec(value).map_err(|e| TransferError::Malformed(e.to_string()))
}

/// The host's side: the household, sealed.
pub fn seal_household(
    channel: &mut Channel,
    household: &Household,
) -> Result<Vec<u8>, TransferError> {
    let wire = HouseholdWire {
        ca_cert: Base64::encode_string(&household.ca_cert),
        ca_key: Base64::encode_string(&household.ca_key),
        owner: OwnerWire {
            password_hash: household.owner.password_hash.clone(),
            set_unix: household.owner.set_unix,
        },
        registry: household.registry.clone(),
        name: household.name.as_str().to_owned(),
    };
    Ok(channel.seal(HOUSEHOLD, &to_json(&wire)?)?)
}

/// The new node's side: the household, if the message opens and is well
/// formed. Nothing in it is trusted yet: [`check_household`] follows.
pub fn open_household(channel: &mut Channel, sealed: &[u8]) -> Result<Household, TransferError> {
    let plain = channel.open(HOUSEHOLD, sealed)?;
    let malformed = TransferError::Malformed;
    let wire: HouseholdWire = serde_json::from_slice(&plain)
        .map_err(|e| malformed(format!("not the household's JSON: {e}")))?;
    let ca_cert = Base64::decode_vec(&wire.ca_cert)
        .map_err(|_| malformed("the CA certificate is not standard base64".to_owned()))?;
    let ca_key = Base64::decode_vec(&wire.ca_key)
        .map_err(|_| malformed("the CA key is not standard base64".to_owned()))?;
    let name = NodeName::parse(&wire.name)
        .map_err(|_| malformed(format!("{:?} is not a node name", wire.name)))?;
    Ok(Household {
        ca_cert,
        ca_key,
        owner: OwnerFile {
            password_hash: wire.owner.password_hash,
            set_unix: wire.owner.set_unix,
        },
        registry: wire.registry,
        name,
    })
}

/// The new node's side: it installed the household.
pub fn seal_installed(channel: &mut Channel) -> Result<Vec<u8>, TransferError> {
    Ok(channel.seal(INSTALLED, &to_json(&InstalledWire {})?)?)
}

/// The host's side: the new node said it installed the household.
pub fn open_installed(channel: &mut Channel, sealed: &[u8]) -> Result<(), TransferError> {
    let plain = channel.open(INSTALLED, sealed)?;
    serde_json::from_slice::<InstalledWire>(&plain)
        .map(|_| ())
        .map_err(|e| TransferError::Malformed(format!("not the installed message's JSON: {e}")))
}

/// The new node's checks before it writes anything (spec §0c item 5):
/// `me` is its node id and `my_key` its node key's public point. Returns the
/// registry as this node will read it.
pub fn check_household(
    dir: &StateDir,
    me: &str,
    my_key: &[u8],
    household: &Household,
) -> Result<Registry, TransferError> {
    let refused = TransferError::Refused;
    // Part 5a's refusal, looked at again: an owner may have claimed this
    // node at its own page while the join ran.
    if owner::exists(dir) {
        return Err(refused(
            "it already has an owner: only a node nobody has claimed joins a household".to_owned(),
        ));
    }
    if let Some(why) = tls::household_ca_problem(&household.ca_key, &household.ca_cert) {
        return Err(refused(why));
    }
    let registry = household::check(household.registry.clone(), me, my_key)
        .map_err(|e| refused(e.to_string()))?;
    let listed = household
        .registry
        .nodes
        .iter()
        .find(|member| member.uuid == me)
        .map(|member| member.name.as_str());
    if listed != Some(household.name.as_str()) {
        return Err(refused(format!(
            "{} is not the name the registry gives this node",
            household.name
        )));
    }
    // The form only: the hash itself is checked at each sign-in.
    if !household.owner.password_hash.starts_with("$argon2id$") {
        return Err(refused(
            "the owner's password is not an argon2id password hash".to_owned(),
        ));
    }
    Ok(registry)
}

/// In the new node's state folder while it installs a household: written
/// first and removed last, so an install cut short is seen by the next
/// start, which forgets the folder ([`finish_join`]).
pub const JOINING: &str = "joining-household";
/// Held while the new node installs a household, and by the start that
/// finishes one cut short.
const INSTALL_LOCK: &str = "install.lock";

/// The new node installs `household` (spec §0c item 5's writes): first
/// [`check_household`] (a refusal writes nothing), then, under [`JOINING`],
/// the server certificate the old CA signed goes (it must never be served
/// under the new CA), the household CA's key and certificate replace the
/// node's own, `owner.json` is written, the claim goes, and the registry is
/// written last; then the mark goes. A failure part way is
/// [`TransferError::Install`] and leaves the mark: the node's next start
/// forgets the folder and starts over as a new node, holding no household
/// secret. The node's id and key stay: the registry pins them.
pub fn install(
    dir: &StateDir,
    me: &str,
    my_key: &[u8],
    household: &Household,
) -> Result<Registry, TransferError> {
    let failed = |e: StateError| TransferError::Install(e.to_string());
    let _held = dir.lock(INSTALL_LOCK).map_err(failed)?;
    // The claim's lock too, held to the end: a claim under way finishes its
    // owner first (and this install then refuses), or waits and then sees
    // the household's owner (verifier I1, PR #220).
    let _owner_held = dir.lock(owner::LOCK).map_err(failed)?;
    let registry = check_household(dir, me, my_key, household)?;
    dir.write(JOINING, b"").map_err(failed)?;
    for file in [tls::SERVER_META, tls::SERVER_CERT, tls::SERVER_KEY] {
        dir.remove(file).map_err(failed)?;
    }
    dir.write(tls::CA_KEY, &household.ca_key).map_err(failed)?;
    dir.write(tls::CA_CERT, &household.ca_cert)
        .map_err(failed)?;
    dir.write_json(owner::FILE, &household.owner)
        .map_err(failed)?;
    dir.remove(claim::FILE).map_err(failed)?;
    dir.write_json(household::FILE, &household.registry)
        .map_err(failed)?;
    dir.remove(JOINING).map_err(failed)?;
    Ok(registry)
}

/// Finishes an install cut short ([`JOINING`] still there), as the next
/// start does before it reads anything: the folder is forgotten (every file
/// but the `.lock` files, the mark last), so the node starts over as a new
/// unclaimed node. `true` when one was.
pub fn finish_join(dir: &StateDir) -> Result<bool, StateError> {
    let _held = dir.lock(INSTALL_LOCK)?;
    if dir.read(JOINING)?.is_none() {
        return Ok(false);
    }
    key_lost::forget(dir, JOINING)?;
    warn!(
        "joining a household was cut short: this node forgot what it had written and starts over as a new node"
    );
    Ok(true)
}

/// Why the transfer over the join connection ended without the node added.
#[derive(Debug)]
pub enum MoveError {
    /// Reading or writing the connection failed.
    Io,
    /// The other side closed the connection.
    Closed,
    /// The other side sent nothing in time.
    Timeout,
    /// A message longer than [`MAX_SEALED`], refused unread.
    TooLarge,
    Hello(HelloError),
    Transfer(TransferError),
    /// The host could not write the new node down.
    Add(AddError),
    /// The host could not mark the new node joined.
    Mark(HouseholdError),
    /// This node cannot add a node: why (no owner, no household CA).
    CannotHost(String),
}

impl fmt::Display for MoveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MoveError::Io => f.write_str("the connection to the other node failed"),
            MoveError::Closed => f.write_str("the other node closed the connection"),
            MoveError::Timeout => f.write_str("the other node did not answer in time"),
            MoveError::TooLarge => {
                write!(
                    f,
                    "the other node sent a message longer than {MAX_SEALED} bytes"
                )
            }
            MoveError::Hello(e) => write!(f, "{e}"),
            MoveError::Transfer(e) => write!(f, "{e}"),
            MoveError::Add(e) => write!(f, "{e}"),
            MoveError::Mark(e) => write!(f, "this node could not mark the new node joined: {e}"),
            MoveError::CannotHost(why) => write!(f, "this node cannot add a node: {why}"),
        }
    }
}

impl std::error::Error for MoveError {}

fn io_error(e: &std::io::Error) -> MoveError {
    if e.kind() == std::io::ErrorKind::UnexpectedEof {
        MoveError::Closed
    } else {
        MoveError::Io
    }
}

fn sealed(e: SealError) -> MoveError {
    MoveError::Transfer(TransferError::Seal(e))
}

/// Sends one sealed message: its length (4 bytes, big-endian), then it.
async fn send_frame<S: AsyncWrite + Unpin>(stream: &mut S, body: &[u8]) -> Result<(), MoveError> {
    let len = u32::try_from(body.len()).map_err(|_| MoveError::TooLarge)?;
    stream
        .write_all(&len.to_be_bytes())
        .await
        .map_err(|e| io_error(&e))?;
    stream.write_all(body).await.map_err(|e| io_error(&e))?;
    stream.flush().await.map_err(|e| io_error(&e))
}

/// Reads one sealed message within [`STEP_TIMEOUT`]; a length over
/// [`MAX_SEALED`] is refused before anything more is read.
async fn read_frame<S: AsyncRead + Unpin>(stream: &mut S) -> Result<Vec<u8>, MoveError> {
    let read = async {
        let mut len = [0u8; 4];
        stream
            .read_exact(&mut len)
            .await
            .map_err(|e| io_error(&e))?;
        let len = usize::try_from(u32::from_be_bytes(len)).map_err(|_| MoveError::TooLarge)?;
        if len > MAX_SEALED {
            return Err(MoveError::TooLarge);
        }
        let mut body = vec![0u8; len];
        stream
            .read_exact(&mut body)
            .await
            .map_err(|e| io_error(&e))?;
        Ok(body)
    };
    timeout(STEP_TIMEOUT, read)
        .await
        .map_err(|_| MoveError::Timeout)?
}

/// The host's side of the transfer, after the code was proven (spec §0c
/// items 2, 3, 4 and 6): reads the new node's hello; refuses to go on
/// unless this node has an owner and a whole household CA (nothing is
/// written then); writes the new node into its registry as pending; sends
/// the household; and marks the new node joined once it says it installed
/// it. Without `Installed` the new node stays pending. Returns its name.
pub async fn host_transfer<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    key: &SessionKey,
    dir: &StateDir,
    me: &str,
    my_key: &[u8],
    my_name: &NodeName,
) -> Result<NodeName, MoveError> {
    host_move(stream, key, dir, me, my_key, my_name)
        .await
        .map_err(|e| e.error)
}

/// A host transfer that failed, and whether this node had written the new
/// node down as pending by then.
#[derive(Debug)]
pub struct HostMoveError {
    pub error: MoveError,
    /// The name the new node is listed under as still joining, once this
    /// node wrote it down; from then on the household may have reached the
    /// new node, and this node cannot know whether it installed it.
    pub pending: Option<NodeName>,
}

/// [`host_transfer`], saying how far it got when it failed.
pub async fn host_move<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    key: &SessionKey,
    dir: &StateDir,
    me: &str,
    my_key: &[u8],
    my_name: &NodeName,
) -> Result<NodeName, HostMoveError> {
    let before = |error| HostMoveError {
        error,
        pending: None,
    };
    let mut channel = Channel::new(key, Role::Host).map_err(|e| before(sealed(e)))?;
    let (joiner, household) = host_admit(stream, &mut channel, dir, me, my_key, my_name)
        .await
        .map_err(before)?;
    let name = household.name.clone();
    let after = |error| HostMoveError {
        error,
        pending: Some(name.clone()),
    };
    let message =
        seal_household(&mut channel, &household).map_err(|e| after(MoveError::Transfer(e)))?;
    send_frame(stream, &message).await.map_err(after)?;
    let reply = read_frame(stream).await.map_err(after)?;
    open_installed(&mut channel, &reply).map_err(|e| after(MoveError::Transfer(e)))?;
    household::mark_joined(dir, me, my_key, &joiner.uuid).map_err(|e| after(MoveError::Mark(e)))?;
    Ok(household.name)
}

/// The host's steps before anything can reach the new node: its hello
/// read, this node's owner and CA checked, the new node written down as
/// pending (the last step: on its success the new node is listed).
async fn host_admit<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    channel: &mut Channel,
    dir: &StateDir,
    me: &str,
    my_key: &[u8],
    my_name: &NodeName,
) -> Result<(join_hello::Joiner, Household), MoveError> {
    let joiner =
        join_hello::open_hello(channel, &read_frame(stream).await?).map_err(MoveError::Hello)?;
    let cannot = MoveError::CannotHost;
    let owner = owner::load(dir)
        .map_err(|e| cannot(e.to_string()))?
        .ok_or_else(|| cannot("it has no owner".to_owned()))?;
    let read = |file: &str| {
        dir.read(file)
            .map_err(|e| cannot(e.to_string()))?
            .ok_or_else(|| cannot(format!("{file} is missing from its state folder")))
    };
    let (ca_key, ca_cert) = (read(tls::CA_KEY)?, read(tls::CA_CERT)?);
    if let Some(why) = tls::household_ca_problem(&ca_key, &ca_cert) {
        return Err(cannot(why));
    }
    let admitted =
        household::add_pending(dir, me, my_key, my_name, &joiner).map_err(MoveError::Add)?;
    let household = Household {
        ca_cert,
        ca_key,
        owner,
        registry: admitted.for_joiner,
        name: admitted.name,
    };
    Ok((joiner, household))
}

/// The new node's side of the transfer, after it accepted the host's proof
/// (spec §0c items 2, 4 and 5): sends its hello, reads the household,
/// installs it ([`install`]: checked first, then written under the mark)
/// and says `Installed`. Returns the name it was given.
pub async fn joiner_transfer<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    key: &SessionKey,
    dir: &StateDir,
    me: &str,
    my_key: &[u8],
) -> Result<NodeName, MoveError> {
    let mut channel = Channel::new(key, Role::Joiner).map_err(sealed)?;
    let hello = join_hello::seal_hello(&mut channel, me, my_key).map_err(MoveError::Hello)?;
    send_frame(stream, &hello).await?;
    let household =
        open_household(&mut channel, &read_frame(stream).await?).map_err(MoveError::Transfer)?;
    install(dir, me, my_key, &household).map_err(MoveError::Transfer)?;
    let installed = seal_installed(&mut channel).map_err(MoveError::Transfer)?;
    send_frame(stream, &installed).await?;
    Ok(household.name)
}
