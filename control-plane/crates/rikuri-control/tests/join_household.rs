//! The transfer's `Household` and `Installed` messages and the new node's
//! checks before it writes anything (household task 3, part 5c, spec §0c
//! items 4, 5's checks and 6's message): the household opens on the new
//! node as the host sent it, malformed messages are refused with words, and
//! the new node refuses a household it must not take, writing nothing.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

mod common;

// The tests sit in a `#[cfg(test)]` module so that clippy.toml's
// `allow-unwrap-in-tests` covers their helpers too, with no `#[allow]`.
#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use rikuri_control::hostname::NodeName;
    use rikuri_control::household::{self, RegistryFile};
    use rikuri_control::join::{CodeGate, SessionKey};
    use rikuri_control::join_hello::Joiner;
    use rikuri_control::join_household::{self, HOUSEHOLD, Household, INSTALLED, TransferError};
    use rikuri_control::join_link;
    use rikuri_control::join_transfer::{Channel, Role, SealError};
    use rikuri_control::names::Names;
    use rikuri_control::owner::{self, OwnerFile};
    use rikuri_control::state::StateDir;
    use rikuri_control::{node_id, node_key, password, tls};
    use time::OffsetDateTime;

    use crate::common::Scratch;

    const MADE: u64 = 1_800_000_000;

    async fn pair() -> (Channel, Channel) {
        let gate = CodeGate::new(MADE).unwrap();
        let code = gate.code();
        let (mut a, mut b) = tokio::io::duplex(8192);
        let host = async move { join_link::host(&mut a, [9; 48], &code, |_| async { true }).await };
        let joiner =
            async move { join_link::joiner(&mut b, [9; 48], &gate, || MADE + 1, |_| {}).await };
        let (h, j): (Result<SessionKey, _>, Result<SessionKey, _>) = tokio::join!(host, joiner);
        (
            Channel::new(&h.unwrap(), Role::Host).unwrap(),
            Channel::new(&j.unwrap(), Role::Joiner).unwrap(),
        )
    }

    /// A household CA made the way every node makes its own.
    fn household_ca() -> (Vec<u8>, Vec<u8>) {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let names = Names::new(["rikuri01.local"]).unwrap();
        tls::load_or_create(&dir, &names, None, OffsetDateTime::now_utc()).unwrap();
        (
            dir.read(tls::CA_KEY).unwrap().unwrap(),
            dir.read(tls::CA_CERT).unwrap().unwrap(),
        )
    }

    /// A CA without the household's name constraints, with a key of `alg`.
    fn plain_ca(alg: &'static rcgen::SignatureAlgorithm) -> (Vec<u8>, Vec<u8>) {
        let key = rcgen::KeyPair::generate_for(alg).unwrap();
        let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).unwrap();
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        let cert = params.self_signed(&key).unwrap();
        (key.serialize_der(), cert.der().to_vec())
    }

    /// Two nodes: the host, which added the new node to its registry, and
    /// the new node, with what the host would send it.
    struct Two {
        _scratch: Vec<Scratch>,
        host_uuid: String,
        host_key: Vec<u8>,
        dir: StateDir,
        uuid: String,
        key: Vec<u8>,
        household: Household,
    }

    fn two() -> Two {
        let (h, j) = (Scratch::new(), Scratch::new());
        let host = StateDir::open(&h.0).unwrap();
        let dir = StateDir::open(&j.0).unwrap();
        let host_uuid = node_id::ensure(&host, MADE).unwrap();
        let host_key = node_key::ensure(&host).unwrap().0.public().to_vec();
        let uuid = node_id::ensure(&dir, MADE).unwrap();
        let key = node_key::ensure(&dir).unwrap().0.public().to_vec();
        let joiner = Joiner {
            uuid: uuid.clone(),
            key: key.clone(),
        };
        let name = NodeName::parse("kitchen").unwrap();
        let admitted =
            household::add_pending(&host, &host_uuid, &host_key, &name, &joiner).unwrap();
        let (ca_key, ca_cert) = household_ca();
        let household = Household {
            ca_cert,
            ca_key,
            owner: OwnerFile {
                password_hash: password::hash("correct horse battery").unwrap(),
                set_unix: MADE,
            },
            registry: admitted.for_joiner,
            name: admitted.name,
        };
        Two {
            _scratch: vec![h, j],
            host_uuid,
            host_key,
            dir,
            uuid,
            key,
            household,
        }
    }

    fn files(dir: &StateDir) -> BTreeMap<String, Vec<u8>> {
        std::fs::read_dir(dir.root())
            .unwrap()
            .map(|e| {
                let e = e.unwrap();
                let name = e.file_name().into_string().unwrap();
                let bytes = std::fs::read(e.path()).unwrap_or_default();
                (name, bytes)
            })
            .collect()
    }

    fn refused(t: &Two, h: &Household, says: &str) {
        let before = files(&t.dir);
        match join_household::check_household(&t.dir, &t.uuid, &t.key, h) {
            Err(TransferError::Refused(why)) => assert!(why.contains(says), "{why} / {says}"),
            other => panic!("expected Refused({says}), got {other:?}"),
        }
        assert_eq!(files(&t.dir), before, "a refusal wrote something");
    }

    fn same(a: &Household, b: &Household) {
        assert_eq!(a.ca_cert, b.ca_cert);
        assert_eq!(a.ca_key, b.ca_key);
        assert_eq!(a.owner.password_hash, b.owner.password_hash);
        assert_eq!(a.owner.set_unix, b.owner.set_unix);
        assert_eq!(a.registry, b.registry);
        assert_eq!(a.name, b.name);
    }

    #[tokio::test]
    async fn the_household_opens_on_the_new_node_as_the_host_sent_it() {
        let t = two();
        let (mut host, mut joiner) = pair().await;
        let sealed = join_household::seal_household(&mut host, &t.household).unwrap();
        let got = join_household::open_household(&mut joiner, &sealed).unwrap();
        same(&got, &t.household);
        // Once only.
        assert_eq!(
            join_household::open_household(&mut joiner, &sealed).unwrap_err(),
            TransferError::Seal(SealError::Opened)
        );
        // Its Debug form withholds the CA key and the password hash.
        let shown = format!("{got:?}");
        assert!(!shown.contains(&t.household.owner.password_hash), "{shown}");
        assert!(shown.contains("withheld"), "{shown}");
    }

    #[tokio::test]
    async fn installed_opens_on_the_host_once_and_only_as_itself() {
        let (mut host, mut joiner) = pair().await;
        let sealed = join_household::seal_installed(&mut joiner).unwrap();
        join_household::open_installed(&mut host, &sealed).unwrap();
        assert_eq!(
            join_household::open_installed(&mut host, &sealed).unwrap_err(),
            TransferError::Seal(SealError::Opened)
        );
        // A message of another kind is not `Installed`.
        let (mut host, mut joiner) = pair().await;
        let other = joiner.seal(HOUSEHOLD, b"{}").unwrap();
        assert_eq!(
            join_household::open_installed(&mut host, &other).unwrap_err(),
            TransferError::Seal(SealError::Opened)
        );
        // `Installed` carries nothing: anything else is refused.
        let (mut host, mut joiner) = pair().await;
        let extra = joiner.seal(INSTALLED, br#"{"ok":true}"#).unwrap();
        assert!(matches!(
            join_household::open_installed(&mut host, &extra),
            Err(TransferError::Malformed(_))
        ));
    }

    #[tokio::test]
    async fn a_household_message_that_is_not_one_is_refused_with_words() {
        let t = two();
        let good = serde_json::json!({
            "ca_cert": "AAAA",
            "ca_key": "AAAA",
            "owner": {"password_hash": t.household.owner.password_hash, "set_unix": MADE},
            "registry": t.household.registry,
            "name": "rikuri01",
        });
        let mut cases: Vec<(serde_json::Value, &str)> = Vec::new();
        let mut v = good.clone();
        v["extra"] = serde_json::json!(1);
        cases.push((v, "not the household's JSON"));
        let mut v = good.clone();
        v["owner"]["extra"] = serde_json::json!(1);
        cases.push((v, "not the household's JSON"));
        let mut v = good.clone();
        v["ca_cert"] = serde_json::json!("%%%");
        cases.push((v, "certificate is not standard base64"));
        let mut v = good.clone();
        v["ca_key"] = serde_json::json!("%%%");
        cases.push((v, "key is not standard base64"));
        let mut v = good.clone();
        v["name"] = serde_json::json!("Not A Name");
        cases.push((v, "not a node name"));
        for (value, says) in cases {
            let (mut host, mut joiner) = pair().await;
            let sealed = host
                .seal(HOUSEHOLD, &serde_json::to_vec(&value).unwrap())
                .unwrap();
            match join_household::open_household(&mut joiner, &sealed) {
                Err(TransferError::Malformed(why)) => assert!(why.contains(says), "{why} / {says}"),
                other => panic!("expected Malformed({says}), got {other:?}"),
            }
        }
        // The good form itself opens (the checks come after).
        let (mut host, mut joiner) = pair().await;
        let sealed = host
            .seal(HOUSEHOLD, &serde_json::to_vec(&good).unwrap())
            .unwrap();
        assert!(join_household::open_household(&mut joiner, &sealed).is_ok());
    }

    #[test]
    fn the_new_node_takes_an_honest_household_and_writes_nothing_yet() {
        let t = two();
        let before = files(&t.dir);
        let registry =
            join_household::check_household(&t.dir, &t.uuid, &t.key, &t.household).unwrap();
        assert_eq!(registry.me(), t.uuid);
        assert_eq!(
            registry.peer_key(&t.host_uuid).unwrap(),
            t.host_key.as_slice()
        );
        assert_eq!(files(&t.dir), before);
    }

    #[test]
    fn a_node_that_now_has_an_owner_takes_no_household() {
        let t = two();
        owner::set_password(&t.dir, "another long password", MADE).unwrap();
        refused(&t, &t.household, "already has an owner");
    }

    #[test]
    fn a_ca_that_is_not_a_household_ca_is_refused() {
        let t = two();
        let mut h = t.household.clone();
        h.ca_key = household_ca().0;
        refused(&t, &h, "do not match");

        let mut h = t.household.clone();
        (h.ca_key, h.ca_cert) = plain_ca(&rcgen::PKCS_ECDSA_P256_SHA256);
        refused(&t, &h, "not a P-384 key");

        let mut h = t.household.clone();
        (h.ca_key, h.ca_cert) = plain_ca(&rcgen::PKCS_ECDSA_P384_SHA384);
        refused(&t, &h, "no name constraints");

        let mut h = t.household.clone();
        h.ca_key = b"not a key".to_vec();
        refused(&t, &h, "not a P-384 key");
    }

    #[test]
    fn a_registry_this_node_does_not_pass_is_refused() {
        let t = two();
        // Another node's view of the household: this node is not in it as
        // itself.
        let mut h = t.household.clone();
        let mut registry: RegistryFile = h.registry.clone();
        registry.nodes.retain(|m| m.uuid != t.uuid);
        h.registry = registry;
        refused(&t, &h, "does not list this node");

        // This node still pending, as the host's own copy lists it.
        let mut h = t.household.clone();
        for m in &mut h.registry.nodes {
            if m.uuid == t.uuid {
                m.pending = true;
            }
        }
        refused(&t, &h, "this node as pending");
    }

    #[test]
    fn a_name_that_is_not_the_registrys_is_refused() {
        let t = two();
        let mut h = t.household.clone();
        h.name = NodeName::parse("rikuri42").unwrap();
        refused(&t, &h, "not the name the registry gives this node");
    }

    #[test]
    fn a_password_hash_that_is_not_argon2id_is_refused() {
        let t = two();
        for hash in [
            "",
            "plain text",
            "$argon2i$v=19$m=65536,t=2,p=1$c2FsdHNhbHQ$aGFzaA",
        ] {
            let mut h = t.household.clone();
            h.owner.password_hash = hash.to_owned();
            refused(&t, &h, "not an argon2id password hash");
        }
    }
}
