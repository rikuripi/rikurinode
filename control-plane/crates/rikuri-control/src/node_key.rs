//! The node key (household plan P5): this node's own ECDSA P-384 key, made
//! once, kept as PKCS#8 DER in the state folder, and never replaced by
//! itself once a household registry exists. Other nodes of the household pin its public half in the household
//! registry (`household.rs`) and accept a node-to-node message only when this
//! key signed it (`message.rs`); the household CA cannot stand in for it,
//! since every node holds the CA's key (P1).
//!
//! The key is made where the folder holds none and no household registry
//! exists: until a registry exists, no other node can have pinned this key.
//! For the same reason a damaged key is replaced, with a warning, where no
//! registry exists (the owner's answer 2a, 2026-12-11; record
//! docs/build-records/2026-12-11-household-t3-join.md).
//! With a registry and no readable key, the node has lost the key its peers
//! know it by: an error the caller reports, never a new key made quietly
//! (AGENTS.md, "Nothing important fails silently").
//! Record: docs/build-records/2026-12-11-household-t2-node-key.md

use std::fmt;
use std::sync::Arc;

use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P384_SHA384_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use rustls::crypto::ring::sign::any_ecdsa_type;
use rustls::sign::SigningKey;
use rustls_pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use tracing::{info, warn};

use crate::household;
use crate::random;
use crate::state::{StateDir, StateError};

pub const FILE: &str = "node-key.der";
/// Held while the key is read or made.
const LOCK: &str = "node-key.lock";
/// An uncompressed P-384 point: `04`, then x and y of 48 bytes each.
pub const PUBLIC_LEN: usize = 97;

pub struct NodeKey {
    pair: EcdsaKeyPair,
    /// The same key for TLS 1.3's handshake signatures (ASN.1 ECDSA), for
    /// node-to-node TLS (`peer_tls.rs`).
    tls: Arc<dyn SigningKey>,
}

impl fmt::Debug for NodeKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NodeKey")
            .field("public_sha256", &fingerprint(self.public()))
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub enum NodeKeyError {
    State(StateError),
    /// The system's random source failed: no key, no signature.
    Random,
    /// The file is not a P-384 PKCS#8 key.
    Unreadable,
    /// A household registry exists but the key is gone.
    Lost,
}

impl fmt::Display for NodeKeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NodeKeyError::State(e) => write!(f, "{e}"),
            NodeKeyError::Random => f.write_str("the system's random source failed"),
            NodeKeyError::Unreadable => write!(f, "{FILE} does not hold a P-384 key"),
            NodeKeyError::Lost => write!(
                f,
                "{FILE} is missing but {} exists: the household knows this node by a key \
                 it no longer has, and a new one is never made by itself",
                household::FILE
            ),
        }
    }
}

impl std::error::Error for NodeKeyError {}

impl From<StateError> for NodeKeyError {
    fn from(e: StateError) -> Self {
        NodeKeyError::State(e)
    }
}

impl NodeKey {
    /// The public half, as an uncompressed point of [`PUBLIC_LEN`] bytes.
    pub fn public(&self) -> &[u8] {
        self.pair.public_key().as_ref()
    }

    /// The key as TLS signs with it (`peer_tls.rs`).
    pub(crate) fn tls_key(&self) -> Arc<dyn SigningKey> {
        self.tls.clone()
    }

    /// A fixed-length (r || s) ECDSA P-384 SHA-384 signature of `data`.
    pub fn sign(&self, data: &[u8]) -> Result<Vec<u8>, NodeKeyError> {
        self.pair
            .sign(&SystemRandom::new(), data)
            .map(|sig| sig.as_ref().to_vec())
            .map_err(|_| NodeKeyError::Random)
    }
}

/// SHA-256 of a public key, in hex: how the log names a node key.
pub fn fingerprint(public: &[u8]) -> String {
    random::sha256_hex(public)
}

/// The key in `der`, if it is a P-384 PKCS#8 key.
fn parse(der: &[u8]) -> Result<NodeKey, NodeKeyError> {
    let pair =
        EcdsaKeyPair::from_pkcs8(&ECDSA_P384_SHA384_FIXED_SIGNING, der, &SystemRandom::new())
            .map_err(|_| NodeKeyError::Unreadable)?;
    let pkcs8 = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(der));
    let tls = any_ecdsa_type(&pkcs8).map_err(|_| NodeKeyError::Unreadable)?;
    Ok(NodeKey { pair, tls })
}

/// The node key, if the folder holds one.
pub fn load(dir: &StateDir) -> Result<Option<NodeKey>, NodeKeyError> {
    dir.read(FILE)?.map(|der| parse(&der)).transpose()
}

/// The node key, made now if the folder holds none (or a damaged one, the
/// owner's answer 2a, 2026-12-11) and no household registry exists; `true`
/// when it was made.
pub fn ensure(dir: &StateDir) -> Result<(NodeKey, bool), NodeKeyError> {
    let _held = dir.lock(LOCK)?;
    let damaged = match load(dir) {
        Ok(Some(key)) => return Ok((key, false)),
        Ok(None) => false,
        Err(NodeKeyError::Unreadable) => true,
        Err(e) => return Err(e),
    };
    // Read, not `exists`: a registry that cannot be read is an error, never
    // taken for an absent one.
    if dir.read(household::FILE)?.is_some() {
        return Err(if damaged {
            NodeKeyError::Unreadable
        } else {
            NodeKeyError::Lost
        });
    }
    let der = EcdsaKeyPair::generate_pkcs8(&ECDSA_P384_SHA384_FIXED_SIGNING, &SystemRandom::new())
        .map_err(|_| NodeKeyError::Random)?;
    dir.write(FILE, der.as_ref())?;
    // Read back what was written: the key in use is the one on disk.
    let key = load(dir)?.ok_or(NodeKeyError::Unreadable)?;
    if damaged {
        // The owner's answer 2a (2026-12-11, taken as recommended): no
        // household knows this node by its key, so a damaged one is
        // replaced, and said so.
        warn!(
            node_key_sha256 = %fingerprint(key.public()),
            "{FILE} was damaged and no household knows this node by its key: a new node key was made"
        );
    } else {
        info!(
            node_key_sha256 = %fingerprint(key.public()),
            "the node key was made"
        );
    }
    Ok((key, true))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use ring::signature::{
        ECDSA_P256_SHA256_FIXED_SIGNING, ECDSA_P384_SHA384_FIXED, UnparsedPublicKey,
    };

    use super::*;
    use crate::state::testing::Scratch;

    fn folder() -> (Scratch, StateDir) {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        (scratch, dir)
    }

    #[test]
    fn it_is_made_once_as_a_private_p384_pkcs8_file_and_kept() {
        let (_s, dir) = folder();
        assert!(load(&dir).unwrap().is_none());
        let (key, made) = ensure(&dir).unwrap();
        assert!(made);
        assert_eq!(key.public().len(), PUBLIC_LEN);
        assert_eq!(key.public()[0], 0x04, "uncompressed point");
        let mode = fs::metadata(dir.path(FILE)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let der = dir.read(FILE).unwrap().unwrap();
        EcdsaKeyPair::from_pkcs8(&ECDSA_P384_SHA384_FIXED_SIGNING, &der, &SystemRandom::new())
            .expect("the file is a P-384 PKCS#8 key");
        let (again, made_again) = ensure(&dir).unwrap();
        assert!(!made_again);
        assert_eq!(again.public(), key.public());
        assert_eq!(load(&dir).unwrap().unwrap().public(), key.public());
        assert_eq!(dir.read(FILE).unwrap().unwrap(), der, "never rewritten");
        let (_o, other) = folder();
        assert_ne!(
            ensure(&other).unwrap().0.public(),
            key.public(),
            "each node its own"
        );
    }

    #[test]
    fn a_signature_verifies_under_the_public_key_only_for_its_data() {
        let (_s, dir) = folder();
        let (key, _) = ensure(&dir).unwrap();
        let sig = key.sign(b"hello").unwrap();
        assert_eq!(sig.len(), 96, "fixed r || s");
        let public = UnparsedPublicKey::new(&ECDSA_P384_SHA384_FIXED, key.public());
        public.verify(b"hello", &sig).unwrap();
        assert!(public.verify(b"hellO", &sig).is_err());
        assert_ne!(
            key.sign(b"hello").unwrap(),
            sig,
            "ECDSA signs with a fresh nonce"
        );
    }

    #[test]
    fn a_key_left_without_a_registry_is_kept() {
        let (_s, dir) = folder();
        let (key, _) = ensure(&dir).unwrap();
        let (kept, made) = ensure(&dir).unwrap();
        assert!(!made);
        assert_eq!(kept.public(), key.public());
    }

    #[test]
    fn with_a_registry_a_missing_key_is_lost_and_none_is_made() {
        let (_s, dir) = folder();
        dir.write(household::FILE, b"{}").unwrap();
        let err = ensure(&dir).unwrap_err();
        assert!(matches!(err, NodeKeyError::Lost), "{err}");
        assert!(!dir.exists(FILE), "no key was made");
        assert!(err.to_string().contains(FILE), "{err}");
        assert!(err.to_string().contains(household::FILE), "{err}");
    }

    #[test]
    fn a_registry_that_cannot_be_read_is_an_error_not_an_absent_one() {
        let (_s, dir) = folder();
        fs::create_dir(dir.path(household::FILE)).unwrap();
        let err = ensure(&dir).unwrap_err();
        assert!(matches!(err, NodeKeyError::State(_)), "{err}");
        assert!(!dir.exists(FILE));
    }

    // With the owner's answer 2a (2026-12-11, taken as recommended) a damaged
    // key is replaced where no registry exists; this test now covers the
    // registry case only. It was `..._refused_and_never_replaced`, for both.
    #[test]
    fn with_a_registry_a_damaged_or_other_curve_key_is_refused_and_never_replaced() {
        let p256 =
            EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())
                .unwrap();
        for written in [b"".as_slice(), b"not a key", p256.as_ref()] {
            let (_s, dir) = folder();
            dir.write(FILE, written).unwrap();
            dir.write(household::FILE, b"{}").unwrap();
            assert!(matches!(load(&dir), Err(NodeKeyError::Unreadable)));
            let err = ensure(&dir).unwrap_err();
            assert!(matches!(err, NodeKeyError::Unreadable), "{err}");
            assert_eq!(dir.read(FILE).unwrap().unwrap(), written, "left as it was");
        }
    }

    #[test]
    fn with_no_registry_a_damaged_key_is_replaced_and_the_log_says_so() {
        let p256 =
            EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())
                .unwrap();
        for written in [b"".as_slice(), b"not a key", p256.as_ref()] {
            let (_s, dir) = folder();
            dir.write(FILE, written).unwrap();
            let mut made = None;
            let log = crate::names::tests::logged(|| made = Some(ensure(&dir)));
            let (key, made) = made.unwrap().expect("a new key");
            assert!(made);
            assert_eq!(load(&dir).unwrap().unwrap().public(), key.public());
            assert_ne!(dir.read(FILE).unwrap().unwrap(), written);
            let line = log
                .lines()
                .find(|l| l.contains("damaged"))
                .unwrap_or_else(|| panic!("no line about the damaged key: {log}"));
            assert!(line.trim_start().starts_with("WARN"), "{log}");
            assert!(line.contains(&fingerprint(key.public())), "{log}");
            assert!(line.contains("no household"), "{log}");
        }
    }

    // CI's mutants replaced `fingerprint` with "" and "xyzzy" and survived
    // (verifier round 1, I2): the log names a node key by it, so a constant
    // would make a replaced key look unchanged. Literals: SHA-256 vectors.
    #[test]
    fn the_fingerprint_is_the_sha256_of_the_public_key() {
        assert_eq!(
            fingerprint(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            fingerprint(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let (_a, one) = folder();
        let (_b, two) = folder();
        let (one, two) = (ensure(&one).unwrap().0, ensure(&two).unwrap().0);
        assert_ne!(fingerprint(one.public()), fingerprint(two.public()));
        assert_eq!(fingerprint(one.public()), random::sha256_hex(one.public()));
    }

    // Survived CI's mutation run as an empty formatter (verifier nit): the
    // debug form names the key by its fingerprint and shows nothing else.
    #[test]
    fn the_debug_form_shows_only_the_fingerprint() {
        let (_s, dir) = folder();
        let (key, _) = ensure(&dir).unwrap();
        assert_eq!(
            format!("{key:?}"),
            format!(
                "NodeKey {{ public_sha256: {:?}, .. }}",
                fingerprint(key.public())
            )
        );
    }

    #[test]
    fn each_error_says_what_went_wrong() {
        assert_eq!(
            NodeKeyError::Unreadable.to_string(),
            "node-key.der does not hold a P-384 key"
        );
        assert_eq!(
            NodeKeyError::Random.to_string(),
            "the system's random source failed"
        );
    }
}
