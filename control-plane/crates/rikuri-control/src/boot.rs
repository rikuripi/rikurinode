//! What the daemon does before it listens, in one place so the tests can do
//! the same through the real composition: open the state folder, read or make
//! the node's instance id (the sessions' issuer), load or make the TLS
//! identity, arm a claim code at the very first start, and build the
//! application state.

use std::fmt;
use std::net::IpAddr;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::address::Follower;
use crate::claim::{self, ClaimError, Code};
use crate::clock::Floor;
use crate::config::Config;
use crate::http::App;
use crate::identity;
use crate::names::LiveNames;
use crate::owner;
use crate::random::{self, RandomError};
use crate::session::Store;
use crate::state::{StateDir, StateError};
use crate::status::{self, Started};
use crate::tls::{self, Identity, TlsError};

pub const NODE_FILE: &str = "node.json";

/// The node instance: made once, kept for the node's life.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NodeFile {
    pub instance_id: String,
    pub created_unix: u64,
}

pub struct Booted {
    pub app: App,
    pub identity: Identity,
    /// The claim code, if this start armed one: the first start of an
    /// unclaimed node, and only then.
    pub armed: Option<Code>,
    pub node: NodeFile,
    /// The certificate's names and address, followed (5c.2, 5c.4b-1): the
    /// daemon's ticks and the rename route share it.
    pub follower: Arc<Follower>,
}

#[derive(Debug)]
pub enum BootError {
    State(StateError),
    Random(RandomError),
    Tls(TlsError),
    Claim(ClaimError),
}

impl fmt::Display for BootError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BootError::State(e) => write!(f, "{e}"),
            BootError::Random(e) => write!(f, "{e}"),
            BootError::Tls(e) => write!(f, "{e}"),
            BootError::Claim(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for BootError {}

/// Files a first boot may have written before a power cut cut it short: the
/// CA's and the server certificate's, which it writes first (#186 H8), and
/// the node key an earlier build wrote next ([`EARLIER_NODE_KEY`]).
const FIRST_FILES: [&str; 6] = [
    tls::CA_KEY,
    tls::CA_CERT,
    tls::SERVER_KEY,
    tls::SERVER_CERT,
    tls::SERVER_META,
    EARLIER_NODE_KEY,
];

/// The node key an earlier build made at its first start (household task 2,
/// removed with §11 R9's W3). This build neither makes, reads nor removes it:
/// an earlier image, if the node is rolled back to one, finds it as it left
/// it. Listed among [`FIRST_FILES`] so that such a build's first start, cut
/// short after the key, stays a first start here.
pub const EARLIER_NODE_KEY: &str = "node-key.der";

/// The mark an earlier build's join wrote first and removed last while it
/// installed a household (household task 3, gone since §11 R9's W1).
pub const JOINING: &str = "joining-household";
/// The mark an earlier build's `LEAVE` at the node's screen wrote first and
/// removed last (the owner's answer 1a, 2026-12-11; the screen that offered
/// it went with §11 R9's W3).
pub const LEAVING: &str = "leaving-household";
/// The lock that install held, and the start that finished one cut short.
const INSTALL_LOCK: &str = "install.lock";
/// The lock that leave held, and the start that finishes one cut short.
const LEAVE_LOCK: &str = "leave.lock";

/// Forgets a household install an earlier build began and did not finish
/// ([`JOINING`] still there): every file but the `.lock` files, the mark
/// last, so the node starts over as a new unclaimed node, and says so.
/// `true` when there was one.
pub fn finish_join(dir: &StateDir) -> Result<bool, StateError> {
    let _held = dir.lock(INSTALL_LOCK)?;
    if dir.read(JOINING)?.is_none() {
        return Ok(false);
    }
    forget(dir, JOINING)?;
    tracing::warn!(
        "joining a household was cut short: this node forgot what it had written and starts over as a new node"
    );
    Ok(true)
}

/// Finishes a `LEAVE` an earlier build began at the node's screen and did
/// not finish ([`LEAVING`] still there), as [`finish_join`] does: the owner
/// asked for it, so the next boot honours it. `true` when there was one.
pub fn finish_leave(dir: &StateDir) -> Result<bool, StateError> {
    let _held = dir.lock(LEAVE_LOCK)?;
    if dir.read(LEAVING)?.is_none() {
        return Ok(false);
    }
    forget(dir, LEAVING)?;
    tracing::warn!(
        "a leave of the household cut short was finished: this node starts over as a new node"
    );
    Ok(true)
}

/// Removes every file in the folder but the `.lock` files (another process
/// may hold one: removing it would let a second holder in), in name order,
/// `mark` last. Anything that cannot be removed (never a folder in a real
/// one) stops it with an error, and `mark` stays.
fn forget(dir: &StateDir, mark: &str) -> Result<(), StateError> {
    let io = |source| StateError::Io {
        path: dir.root().to_path_buf(),
        source,
    };
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir.root()).map_err(io)? {
        let name = entry.map_err(io)?.file_name();
        // A name that is not UTF-8 is never one the node writes; it is
        // refused by name, never skipped.
        let Some(name) = name.to_str() else {
            return Err(io(std::io::Error::other(format!(
                "{name:?} in the state folder is not a name the node writes"
            ))));
        };
        if name.ends_with(".lock") || name == mark {
            continue;
        }
        names.push(name.to_owned());
    }
    // In name order, so that a failure stops at the same file every time.
    names.sort();
    for name in names {
        dir.remove(&name)?;
    }
    dir.remove(mark).map(|_| ())
}

/// A first start: the state folder holds nothing but [`FIRST_FILES`] (and
/// their `.tmp` and `.lock` leftovers). Any other file, `node.json`,
/// `owner.json`, the heartbeat, a claim, says the node has started before and
/// may have served its CA (repair 1, verifier I2: `node.json` alone missing
/// is not a first start).
fn first_start(dir: &StateDir) -> Result<bool, StateError> {
    let entries = std::fs::read_dir(dir.root()).map_err(|source| StateError::Io {
        path: dir.root().to_path_buf(),
        source,
    })?;
    for entry in entries {
        let entry = entry.map_err(|source| StateError::Io {
            path: dir.root().to_path_buf(),
            source,
        })?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let leftover = name.ends_with(".tmp") || name.ends_with(".lock");
        if !leftover && !FIRST_FILES.contains(&name.as_ref()) {
            return Ok(false);
        }
    }
    Ok(true)
}

impl BootError {
    /// What is missing, if the node's identity is lost (#186 H8).
    pub fn identity_lost(&self) -> Option<&str> {
        match self {
            BootError::Tls(TlsError::IdentityLost(missing)) => Some(missing),
            _ => None,
        }
    }
}

impl From<StateError> for BootError {
    fn from(e: StateError) -> Self {
        BootError::State(e)
    }
}

impl From<RandomError> for BootError {
    fn from(e: RandomError) -> Self {
        BootError::Random(e)
    }
}

impl From<TlsError> for BootError {
    fn from(e: TlsError) -> Self {
        BootError::Tls(e)
    }
}

impl From<ClaimError> for BootError {
    fn from(e: ClaimError) -> Self {
        BootError::Claim(e)
    }
}

/// `lan` is the node's LAN address now, if it has one: the server
/// certificate names it.
pub fn boot(config: &Config, started: Started, lan: Option<IpAddr>) -> Result<Booted, BootError> {
    boot_with_clock(config, started, lan, status::unix_now)
}

/// [`boot`] with the clock the node reads (#186 H6): the system's in
/// production, a test's to move it back or make it unreadable.
pub fn boot_with_clock(
    config: &Config,
    started: Started,
    lan: Option<IpAddr>,
    read_clock: fn() -> Option<u64>,
) -> Result<Booted, BootError> {
    let dir = StateDir::open(&config.state_dir)?;
    // The owner's answer 1a (2026-12-11): a leave of the household an
    // earlier build began at the screen and a power cut ended is finished
    // before anything is read.
    finish_leave(&dir)?;
    // An install of a household that an earlier build began and a power cut
    // ended (household task 3; the join is gone since §11 R9's W1) is
    // forgotten the same way, so the node starts over as new.
    finish_join(&dir)?;
    let now = read_clock().unwrap_or(0);
    let names = Arc::new(LiveNames::load(
        config.names.clone(),
        config.hostname_file.clone(),
    ));
    // #186 H8: only at a first start is a CA made. The identity comes before
    // anything else is first written, so a power cut in between leaves a
    // first start, not a lost identity.
    let existing = dir.read_json::<NodeFile>(NODE_FILE)?;
    let identity = if first_start(&dir)? {
        tls::load_or_create(&dir, &names.get(), lan, OffsetDateTime::now_utc())?
    } else {
        tls::load(&dir, &names.get(), lan, OffsetDateTime::now_utc())?
    };
    identity::clear_mark(&dir)?;
    let node = match existing {
        Some(node) => node,
        None => {
            let node = NodeFile {
                instance_id: random::token()?,
                created_unix: now,
            };
            dir.write_json(NODE_FILE, &node)?;
            node
        }
    };
    let follower = Arc::new(Follower::new(
        dir.clone(),
        names,
        identity.current.clone(),
        lan,
    ));
    let armed = if !owner::exists(&dir) && !dir.exists(claim::FILE) {
        Some(claim::arm(&dir, now)?)
    } else {
        None
    };
    let claim_wrong_tries = claim::load(&dir)?.map_or(0, |file| file.wrong_tries);
    let sessions = Store::new(dir.clone(), node.instance_id.clone());
    // The latest time the last run saw (#186 H6): the first time-based check
    // compares the clock with it.
    let clock = Floor::load(&dir);
    let app = App::new(
        started,
        dir,
        follower.clone(),
        sessions,
        identity.ca_pem.clone(),
        identity.ca_fingerprint.clone(),
        claim_wrong_tries,
        config.hostname_file.clone(),
        config.bus_socket.clone(),
        config.restart_file.clone(),
        clock,
        read_clock,
    );
    Ok(Booted {
        app,
        identity,
        armed,
        node,
        follower,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::names::Names;
    use crate::state::testing::Scratch;

    fn config(scratch: &Scratch) -> Config {
        Config {
            https: "127.0.0.1:8443".parse().unwrap(),
            http: None,
            names: Names::new(["rikuri01.local"]).unwrap(),
            state_dir: scratch.0.clone(),
            hostname_file: scratch.0.join("hostname-for-the-test"),
            bus_socket: scratch.0.join("bus-for-the-test"),
            restart_file: scratch.0.join("restart-for-the-test"),
        }
    }

    #[test]
    fn the_first_start_makes_the_instance_the_identity_and_arms_a_claim() {
        let scratch = Scratch::new();
        let booted = boot(&config(&scratch), Started::now(), None).unwrap();
        assert_eq!(booted.node.instance_id.len(), 64);
        assert!(booted.identity.ca_created);
        assert!(
            booted.armed.is_some(),
            "an unclaimed node arms a code at its first start"
        );
        assert_eq!(booted.app.0.sessions.issuer(), booted.node.instance_id);
    }

    #[test]
    fn a_later_start_keeps_the_instance_and_arms_nothing() {
        let scratch = Scratch::new();
        let first = boot(&config(&scratch), Started::now(), None).unwrap();
        let second = boot(&config(&scratch), Started::now(), None).unwrap();
        assert_eq!(first.node.instance_id, second.node.instance_id);
        assert!(!second.identity.ca_created);
        assert!(
            second.armed.is_none(),
            "a retired or expired claim is re-armed only from the console"
        );
    }

    #[test]
    fn a_claimed_node_arms_nothing_even_without_a_claim_file() {
        let scratch = Scratch::new();
        boot(&config(&scratch), Started::now(), None).unwrap();
        let dir = StateDir::open(&scratch.0).unwrap();
        claim::finish(&dir).unwrap();
        owner::set_password(&dir, "a password of twelve", 1).unwrap();
        let booted = boot(&config(&scratch), Started::now(), None).unwrap();
        assert!(booted.armed.is_none());
    }

    fn lost(result: Result<Booted, BootError>) -> String {
        match result {
            Err(BootError::Tls(TlsError::IdentityLost(missing))) => missing,
            Err(e) => panic!("another error: {e}"),
            Ok(_) => panic!("booted"),
        }
    }

    // #186 H8: a node that has started before never makes a new CA by
    // itself; the files that remain are left as they were.
    #[test]
    fn a_restart_with_half_or_none_of_the_ca_is_refused_and_touches_nothing() {
        for gone in [
            &[tls::CA_KEY][..],
            &[tls::CA_CERT],
            &[tls::CA_KEY, tls::CA_CERT],
        ] {
            let scratch = Scratch::new();
            boot(&config(&scratch), Started::now(), None).unwrap();
            let dir = StateDir::open(&scratch.0).unwrap();
            for file in gone {
                assert!(dir.remove(file).unwrap());
            }
            let files = [
                tls::CA_KEY,
                tls::CA_CERT,
                tls::SERVER_KEY,
                tls::SERVER_CERT,
                NODE_FILE,
            ];
            let before: Vec<_> = files.iter().map(|f| dir.read(f).unwrap()).collect();
            let missing = lost(boot(&config(&scratch), Started::now(), None));
            assert!(missing.contains(gone[0]), "{gone:?}: {missing}");
            let after: Vec<_> = files.iter().map(|f| dir.read(f).unwrap()).collect();
            assert_eq!(before, after, "{gone:?}");
        }
    }

    // A power cut in a first boot, after its first CA file and before
    // anything else: the folder holds only that, and the next start is still
    // a first start. (Repair 1: the folder is emptied of everything the first
    // boot wrote later, which is what such a cut leaves; removing node.json
    // alone is now a lost identity, below.)
    #[test]
    fn a_first_start_cut_short_after_its_first_ca_file_starts_again_whole() {
        let scratch = Scratch::new();
        let first = boot(&config(&scratch), Started::now(), None).unwrap();
        let entries: Vec<_> = std::fs::read_dir(&scratch.0)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        for path in entries {
            if path.file_name().unwrap() != tls::CA_KEY {
                std::fs::remove_file(path).unwrap();
            }
        }
        let again = boot(&config(&scratch), Started::now(), None).unwrap();
        assert!(again.identity.ca_created);
        assert_ne!(again.identity.ca_der, first.identity.ca_der);
    }

    // Repair 2 (verifier R2-1): a first boot cut short mid-write leaves .tmp
    // and .lock files beside its TLS files; that is still a first start.
    #[test]
    fn leftovers_of_a_first_boot_cut_mid_write_keep_it_a_first_start() {
        for leftover in [
            &["ca.crt.der.tmp"][..],
            &["claim.lock"],
            &["server.json.tmp", "x.lock"],
        ] {
            let scratch = Scratch::new();
            let dir = StateDir::open(&scratch.0).unwrap();
            let names = Names::new(["rikuri01.local"]).unwrap();
            tls::load_or_create(&dir, &names, None, OffsetDateTime::now_utc()).unwrap();
            assert!(dir.remove(tls::CA_CERT).unwrap());
            for name in leftover {
                std::fs::write(scratch.0.join(name), b"").unwrap();
            }
            let booted = boot(&config(&scratch), Started::now(), None).unwrap();
            assert!(booted.identity.ca_created, "{leftover:?}");
        }
    }

    // Repair 1 (verifier I2): node.json missing is not a first start while
    // anything else the node wrote remains.
    #[test]
    fn node_json_lost_with_half_the_ca_is_still_a_lost_identity() {
        for kept in [
            claim::FILE,
            owner::FILE,
            crate::heartbeat::FILE,
            crate::clock::FILE,
        ] {
            let scratch = Scratch::new();
            boot(&config(&scratch), Started::now(), None).unwrap();
            let dir = StateDir::open(&scratch.0).unwrap();
            dir.write(kept, b"1800000000\n").unwrap();
            let entries: Vec<_> = std::fs::read_dir(&scratch.0)
                .unwrap()
                .map(|e| e.unwrap().path())
                .collect();
            for path in entries {
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                if name != kept && name != tls::CA_CERT {
                    std::fs::remove_file(path).unwrap();
                }
            }
            let missing = lost(boot(&config(&scratch), Started::now(), None));
            assert!(missing.contains(tls::CA_KEY), "{kept}: {missing}");
            assert!(!dir.exists(tls::CA_KEY), "{kept}: a CA key was made");
        }
    }

    #[test]
    fn identity_lost_names_what_is_missing_and_nothing_else_is_lost() {
        let lost_one = BootError::Tls(TlsError::IdentityLost("missing: ca.key.der".to_owned()));
        assert_eq!(lost_one.identity_lost(), Some("missing: ca.key.der"));
        for other in [
            BootError::Tls(TlsError::CaWhole),
            BootError::Tls(TlsError::CaChanged),
            BootError::State(StateError::Io {
                path: "x".into(),
                source: std::io::Error::other("disk"),
            }),
        ] {
            assert_eq!(other.identity_lost(), None, "{other}");
        }
    }

    // A boot that fails returns its error to the daemon, which reports it
    // (rule (c): no failure is silent): each variant says its cause.
    #[test]
    fn a_boot_error_says_its_cause() {
        let cases = [
            (
                BootError::State(StateError::Io {
                    path: "x".into(),
                    source: std::io::Error::other("disk"),
                }),
                "disk",
            ),
            (
                BootError::Random(RandomError),
                "the system's random source failed",
            ),
            (
                BootError::Tls(TlsError::CaChanged),
                "TLS identity: the CA in the state folder is missing or is not the one being served",
            ),
            (
                BootError::Claim(ClaimError::Random(RandomError)),
                "claim code: the system's random source failed",
            ),
        ];
        for (error, cause) in cases {
            let shown = error.to_string();
            assert!(shown.contains(cause), "{error:?} shows {shown:?}");
        }
    }

    // #186 H8: after the owner's new CA, the node boots under it, and the
    // mark the claim screen reads is gone.
    #[test]
    fn after_the_owners_new_ca_the_node_boots_and_the_mark_goes() {
        let scratch = Scratch::new();
        let first = boot(&config(&scratch), Started::now(), None).unwrap();
        let dir = StateDir::open(&scratch.0).unwrap();
        assert!(dir.remove(tls::CA_KEY).unwrap());
        lost(boot(&config(&scratch), Started::now(), None));
        crate::identity::mark_lost(&dir, "the CA key").unwrap();
        let fingerprint = tls::recreate_ca(&dir, OffsetDateTime::now_utc()).unwrap();
        let again = boot(&config(&scratch), Started::now(), None).unwrap();
        assert_eq!(again.identity.ca_fingerprint, fingerprint);
        assert_ne!(again.identity.ca_der, first.identity.ca_der);
        assert!(
            !again.identity.ca_created,
            "the owner made it, not the boot"
        );
        assert_eq!(again.node.instance_id, first.node.instance_id);
        assert!(!dir.exists(crate::identity::MARK));
    }

    // Household task 2's node key tests went with the key (W3, §11 R9): a
    // boot no longer makes, keeps or refuses on one (tests/no_node_key.rs).
    // This one stays, rewritten for the earlier build's file: a first boot
    // of that build cut short after its node key, before node.json, is
    // still a first start here, and the key file is left as it was.
    #[test]
    fn a_first_start_of_an_earlier_build_cut_short_after_its_node_key_is_still_a_first_start() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let names = Names::new(["rikuri01.local"]).unwrap();
        tls::load_or_create(&dir, &names, None, OffsetDateTime::now_utc()).unwrap();
        dir.write(EARLIER_NODE_KEY, b"an earlier build's key")
            .unwrap();
        assert!(dir.remove(tls::CA_CERT).unwrap());
        let booted = boot(&config(&scratch), Started::now(), None).unwrap();
        assert!(
            booted.identity.ca_created,
            "a first start makes the CA whole"
        );
        assert!(booted.armed.is_some());
        assert_eq!(
            dir.read(EARLIER_NODE_KEY).unwrap().as_deref(),
            Some(&b"an earlier build's key"[..])
        );
    }
}
