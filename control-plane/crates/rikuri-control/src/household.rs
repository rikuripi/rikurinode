//! The household registry (household plan P5): every node of the household
//! with its UUID, name, pinned node key, join number and whether it was
//! removed, kept in `household.json` and copied to every node. A node-to-node
//! message is accepted only from a node listed here, not removed and not
//! pending, under the key listed here (`message.rs`).
//!
//! Read only when whole and consistent: a file that does not parse, or lists
//! a node twice, a join number twice, a key that is not a P-384 point, or
//! does not list this node under its own key, is an error naming the file,
//! never an empty household. The daemon makes no registry by itself: the
//! first is written by a host when the owner adds a node (`add_pending`,
//! household task 3, spec §0c items 3 and 6 of its Build Record).
//! Record: docs/build-records/2026-12-11-household-t2-node-key.md,
//! docs/build-records/2026-12-11-household-t3-join.md

use std::fmt;

use base64ct::{Base64, Encoding};
use ring::rand::SystemRandom;
use serde::{Deserialize, Serialize};

use crate::hostname::NodeName;
use crate::node_id;
use crate::node_key;
use crate::state::{StateDir, StateError};

pub const FILE: &str = "household.json";
/// The registry's format: 2 added `pending`. Format 1 is refused, never
/// upgraded: no code ever wrote one (no registry existed before task 3).
pub const VERSION: u32 = 2;
/// More nodes than a household runs: a larger file is refused.
pub const MAX_NODES: usize = 64;

/// One node, as the file lists it. `key` is the node key's uncompressed
/// P-384 point in standard base64.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Member {
    pub uuid: String,
    pub name: String,
    pub key: String,
    pub joined: u32,
    pub removed: bool,
    /// Written down by the host when it admitted the node, not yet told
    /// that the node installed the household (spec §0c items 3 and 6): no
    /// peer until then.
    pub pending: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegistryFile {
    pub version: u32,
    pub nodes: Vec<Member>,
}

/// A registry read whole and checked, seen from this node.
#[derive(Clone, Debug)]
pub struct Registry {
    me: String,
    nodes: Vec<(Member, Vec<u8>)>,
}

#[derive(Debug)]
pub enum HouseholdError {
    State(StateError),
    /// The file parses but is not a consistent registry: what is wrong.
    Invalid(String),
}

impl fmt::Display for HouseholdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HouseholdError::State(e) => write!(f, "{e}"),
            HouseholdError::Invalid(why) => write!(f, "{FILE}: {why}"),
        }
    }
}

impl std::error::Error for HouseholdError {}

/// Why a sender is not a peer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotAPeer {
    Unknown,
    Removed,
    Pending,
    ThisNode,
}

impl Registry {
    pub fn me(&self) -> &str {
        &self.me
    }

    /// Every node as the registry lists it, this one included.
    pub fn members(&self) -> Vec<Member> {
        self.nodes
            .iter()
            .map(|(member, _)| member.clone())
            .collect()
    }

    /// The pinned key of `uuid`, if it is another node of the household and
    /// not removed.
    pub fn peer_key(&self, uuid: &str) -> Result<&[u8], NotAPeer> {
        if uuid == self.me {
            return Err(NotAPeer::ThisNode);
        }
        match self.nodes.iter().find(|(member, _)| member.uuid == uuid) {
            None => Err(NotAPeer::Unknown),
            Some((member, _)) if member.removed => Err(NotAPeer::Removed),
            Some((member, _)) if member.pending => Err(NotAPeer::Pending),
            Some((_, key)) => Ok(key),
        }
    }

    /// The UUID of the other, current node (not this one, not removed, not
    /// pending) whose pinned key is `key`.
    pub fn peer_with_key(&self, key: &[u8]) -> Option<&str> {
        self.nodes
            .iter()
            .find(|(member, pinned)| {
                pinned.as_slice() == key
                    && member.uuid != self.me
                    && !member.removed
                    && !member.pending
            })
            .map(|(member, _)| member.uuid.as_str())
    }
}

/// Whether `point` is a P-384 public key: an uncompressed point on the
/// curve. ring checks a peer's point fully only when it uses it, so this
/// agrees once with a throwaway ephemeral key, which validates the point
/// (97 bytes, the `04` form, on the curve, not the identity) and fails
/// otherwise; `a_key_in_another_form_is_refused` pins what ring refuses.
pub(crate) fn is_p384_point(point: &[u8]) -> bool {
    use ring::agreement::{ECDH_P384, EphemeralPrivateKey, UnparsedPublicKey, agree_ephemeral};
    let Ok(ours) = EphemeralPrivateKey::generate(&ECDH_P384, &SystemRandom::new()) else {
        return false;
    };
    agree_ephemeral(ours, &UnparsedPublicKey::new(&ECDH_P384, point), |_| ()).is_ok()
}

fn invalid(why: String) -> HouseholdError {
    HouseholdError::Invalid(why)
}

/// Checks `file` as this node's registry: `me` is this node's UUID and
/// `my_key` its node key's public half.
pub fn check(file: RegistryFile, me: &str, my_key: &[u8]) -> Result<Registry, HouseholdError> {
    if file.version != VERSION {
        return Err(invalid(format!(
            "version {} is not {VERSION}",
            file.version
        )));
    }
    if file.nodes.len() > MAX_NODES {
        return Err(invalid(format!("more than {MAX_NODES} nodes")));
    }
    let mut nodes: Vec<(Member, Vec<u8>)> = Vec::with_capacity(file.nodes.len());
    for member in file.nodes {
        if !node_id::is_v4(&member.uuid) {
            return Err(invalid(format!(
                "{:?} is not a version-4 UUID",
                member.uuid
            )));
        }
        if NodeName::parse(&member.name).is_err() {
            return Err(invalid(format!("{:?} is not a node name", member.name)));
        }
        if member.joined == 0 {
            return Err(invalid(format!("{}: join number 0", member.uuid)));
        }
        let key = Base64::decode_vec(&member.key)
            .ok()
            .filter(|key| is_p384_point(key))
            .ok_or_else(|| invalid(format!("{}: not a P-384 public key", member.uuid)))?;
        for (seen, seen_key) in &nodes {
            if seen.uuid == member.uuid {
                return Err(invalid(format!("{} listed twice", member.uuid)));
            }
            if seen.joined == member.joined {
                return Err(invalid(format!("join number {} twice", member.joined)));
            }
            if *seen_key == key {
                return Err(invalid(format!("{}: key listed twice", member.uuid)));
            }
        }
        nodes.push((member, key));
    }
    let Some((mine, key)) = nodes.iter().find(|(member, _)| member.uuid == me) else {
        return Err(invalid(format!("does not list this node ({me})")));
    };
    if key.as_slice() != my_key {
        return Err(invalid(format!(
            "lists this node under another key than {}",
            node_key::FILE
        )));
    }
    if mine.removed {
        return Err(invalid("lists this node as removed".to_owned()));
    }
    if mine.pending {
        return Err(invalid("lists this node as pending".to_owned()));
    }
    Ok(Registry {
        me: me.to_owned(),
        nodes,
    })
}

/// The registry, if this node has one.
pub fn load(dir: &StateDir, me: &str, my_key: &[u8]) -> Result<Option<Registry>, HouseholdError> {
    dir.read_json::<RegistryFile>(FILE)
        .map_err(HouseholdError::State)?
        .map(|file| check(file, me, my_key))
        .transpose()
}

#[cfg(test)]
pub(crate) mod testing {
    use base64ct::{Base64, Encoding};

    use super::*;

    pub const ME: &str = "11111111-1111-4111-8111-111111111111";
    pub const PEER: &str = "22222222-2222-4222-8222-222222222222";

    pub fn member(uuid: &str, name: &str, key: &[u8], joined: u32) -> Member {
        Member {
            uuid: uuid.to_owned(),
            name: name.to_owned(),
            key: Base64::encode_string(key),
            joined,
            removed: false,
            pending: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use base64ct::{Base64, Encoding};

    use super::testing::*;
    use super::*;
    use crate::node_key;
    use crate::state::testing::Scratch;

    struct Two {
        _scratch: Vec<Scratch>,
        me: node_key::NodeKey,
        peer: node_key::NodeKey,
    }

    fn two() -> Two {
        let (a, b) = (Scratch::new(), Scratch::new());
        let me = node_key::ensure(&StateDir::open(&a.0).unwrap()).unwrap().0;
        let peer = node_key::ensure(&StateDir::open(&b.0).unwrap()).unwrap().0;
        Two {
            _scratch: vec![a, b],
            me,
            peer,
        }
    }

    fn file(t: &Two) -> RegistryFile {
        RegistryFile {
            version: VERSION,
            nodes: vec![
                member(ME, "rikuri01", t.me.public(), 1),
                member(PEER, "rikuri02", t.peer.public(), 2),
            ],
        }
    }

    fn invalid(t: &Two, f: RegistryFile, says: &str) {
        match check(f, ME, t.me.public()) {
            Err(HouseholdError::Invalid(why)) => assert!(why.contains(says), "{why} / {says}"),
            other => panic!("expected Invalid({says}), got {other:?}"),
        }
    }

    #[test]
    fn a_consistent_registry_gives_each_peer_its_pinned_key() {
        let t = two();
        let registry = check(file(&t), ME, t.me.public()).unwrap();
        assert_eq!(registry.me(), ME);
        assert_eq!(registry.peer_key(PEER).unwrap(), t.peer.public());
        assert_eq!(registry.peer_key(ME), Err(NotAPeer::ThisNode));
        assert_eq!(
            registry.peer_key("33333333-3333-4333-8333-333333333333"),
            Err(NotAPeer::Unknown)
        );
    }

    #[test]
    fn a_removed_node_is_no_peer() {
        let t = two();
        let mut f = file(&t);
        f.nodes[1].removed = true;
        let registry = check(f, ME, t.me.public()).unwrap();
        assert_eq!(registry.peer_key(PEER), Err(NotAPeer::Removed));
    }

    #[test]
    fn a_pending_node_is_no_peer() {
        let t = two();
        let mut f = file(&t);
        f.nodes[1].pending = true;
        let registry = check(f, ME, t.me.public()).unwrap();
        assert_eq!(registry.peer_key(PEER), Err(NotAPeer::Pending));
    }

    #[test]
    fn a_household_of_one_is_consistent() {
        let t = two();
        let mut f = file(&t);
        f.nodes.truncate(1);
        let registry = check(f, ME, t.me.public()).unwrap();
        assert_eq!(registry.peer_key(PEER), Err(NotAPeer::Unknown));
    }

    // Hand mutant H9 (a `04` prefix check beside ring's) survived: ring's
    // own check already refuses every other form. This pins that, so the
    // check stays with ring alone.
    #[test]
    fn a_key_in_another_form_is_refused() {
        let t = two();
        let good = t.peer.public().to_vec();
        assert!(is_p384_point(&good));
        let mut forms: Vec<Vec<u8>> = [0x00, 0x02, 0x03, 0x05, 0x06, 0x07]
            .into_iter()
            .map(|prefix| {
                let mut point = good.clone();
                point[0] = prefix;
                point
            })
            .collect();
        // The same point compressed, a form ring does not take.
        forms.push([&[0x02 + (good[96] & 1)][..], &good[1..49]].concat());
        forms.push(good[..96].to_vec());
        forms.push([good.as_slice(), &[0]].concat());
        forms.push(Vec::new());
        forms.push([&[0x04u8][..], &[0u8; 96]].concat()); // all zero: off the curve
        for form in forms {
            assert!(!is_p384_point(&form), "{form:02x?}");
        }
    }

    #[test]
    fn each_inconsistency_is_refused_and_named() {
        let t = two();
        let mut f = file(&t);
        f.version = 3;
        invalid(&t, f, "version 3");

        // Format 1 had no `pending`; no code ever wrote it (no registry
        // existed before task 3's join), so it is refused, never upgraded.
        let mut f = file(&t);
        f.version = 1;
        invalid(&t, f, "version 1 is not 2");

        let mut f = file(&t);
        f.nodes[0].pending = true;
        invalid(&t, f, "this node as pending");

        let mut f = file(&t);
        f.nodes[1].uuid = ME.to_owned();
        invalid(&t, f, "listed twice");

        let mut f = file(&t);
        f.nodes[1].joined = 1;
        invalid(&t, f, "join number 1 twice");

        let mut f = file(&t);
        f.nodes[1].joined = 0;
        invalid(&t, f, "join number 0");

        let mut f = file(&t);
        f.nodes[1].uuid = "not-a-uuid".to_owned();
        invalid(&t, f, "not a version-4 UUID");

        let mut f = file(&t);
        f.nodes[1].name = "Not A Name".to_owned();
        invalid(&t, f, "not a node name");

        let mut f = file(&t);
        f.nodes[1].key = "%%%".to_owned();
        invalid(&t, f, "not a P-384 public key");

        let mut f = file(&t);
        f.nodes[1].key = Base64::encode_string(&[4u8; 96]);
        invalid(&t, f, "not a P-384 public key");

        let mut f = file(&t);
        let mut point = t.peer.public().to_vec();
        point[96] ^= 1; // off the curve
        f.nodes[1].key = Base64::encode_string(&point);
        invalid(&t, f, "not a P-384 public key");

        let mut f = file(&t);
        f.nodes[1].key = f.nodes[0].key.clone();
        invalid(&t, f, "key listed twice");

        let mut f = file(&t);
        f.nodes.remove(0);
        invalid(&t, f, "does not list this node");

        let mut f = file(&t);
        f.nodes[0].key = Base64::encode_string(t.peer.public());
        f.nodes[1].key = Base64::encode_string(t.me.public());
        invalid(&t, f, "lists this node under another key");

        let mut f = file(&t);
        f.nodes[0].removed = true;
        invalid(&t, f, "this node as removed");

        let mut f = file(&t);
        let last = f.nodes[1].clone();
        for n in 3..=(MAX_NODES as u32 + 1) {
            let mut extra = last.clone();
            extra.uuid = format!("{n:08x}-2222-4222-8222-222222222222");
            extra.joined = n;
            f.nodes.push(extra);
        }
        invalid(&t, f, "more than 64 nodes");
    }

    // CI's `>` → `>=` mutant survived (verifier nit): a household of exactly
    // 64 nodes, each with its own key and join number, is consistent.
    #[test]
    fn a_household_of_exactly_64_nodes_is_consistent() {
        use ring::rand::SystemRandom;
        use ring::signature::{ECDSA_P384_SHA384_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
        let t = two();
        let mut f = file(&t);
        let rng = SystemRandom::new();
        for n in 3..=64u32 {
            let pkcs8 =
                EcdsaKeyPair::generate_pkcs8(&ECDSA_P384_SHA384_FIXED_SIGNING, &rng).unwrap();
            let pair =
                EcdsaKeyPair::from_pkcs8(&ECDSA_P384_SHA384_FIXED_SIGNING, pkcs8.as_ref(), &rng)
                    .unwrap();
            let uuid = format!("{n:08x}-2222-4222-8222-222222222222");
            f.nodes
                .push(member(&uuid, "rikuri02", pair.public_key().as_ref(), n));
        }
        assert_eq!(f.nodes.len(), 64);
        let registry = check(f, ME, t.me.public()).unwrap();
        assert!(
            registry
                .peer_key("00000040-2222-4222-8222-222222222222")
                .is_ok()
        );
    }

    #[test]
    fn load_reads_the_file_and_a_broken_one_is_an_error_never_an_empty_household() {
        let t = two();
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        assert!(load(&dir, ME, t.me.public()).unwrap().is_none());
        dir.write_json(FILE, &file(&t)).unwrap();
        let registry = load(&dir, ME, t.me.public()).unwrap().unwrap();
        assert_eq!(registry.peer_key(PEER).unwrap(), t.peer.public());
        for broken in [
            &b"{not json"[..],
            b"",
            br#"{"version":2,"nodes":[],"extra":1}"#,
            // A member without `pending` (format 1's form) does not parse.
            br#"{"version":2,"nodes":[{"uuid":"x","name":"y","key":"z","joined":1,"removed":false}]}"#,
        ] {
            dir.write(FILE, broken).unwrap();
            let err = load(&dir, ME, t.me.public()).unwrap_err();
            assert!(matches!(err, HouseholdError::State(_)), "{err}");
            assert!(err.to_string().contains(FILE), "{err}");
        }
        dir.write(FILE, br#"{"version":2,"nodes":[]}"#).unwrap();
        let err = load(&dir, ME, t.me.public()).unwrap_err();
        assert!(err.to_string().contains(FILE), "{err}");
        assert!(err.to_string().contains("does not list this node"), "{err}");
    }
}
