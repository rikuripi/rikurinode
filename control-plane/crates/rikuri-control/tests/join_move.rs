//! The transfer between the host and the new node over one connection
//! (household task 3, part 5c, spec §0c items 2 to 6): after the join's
//! session key, the new node's hello, the host's registry write, the
//! household, the new node's install and its `Installed`, the host's mark;
//! each failure ends both sides with words and leaves the registries and the
//! new node's folder as the spec says.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

mod common;

// The tests sit in a `#[cfg(test)]` module so that clippy.toml's
// `allow-unwrap-in-tests` covers their helpers too, with no `#[allow]`.
#[cfg(test)]
mod tests {
    use rikuri_control::hostname::NodeName;
    use rikuri_control::household::{self, NotAPeer, RegistryFile};
    use rikuri_control::join::{CodeGate, SessionKey};
    use rikuri_control::join_hello;
    use rikuri_control::join_household::{self, HostMoveError, JOINING, MoveError};
    use rikuri_control::join_link;
    use rikuri_control::join_transfer::{Channel, Role};
    use rikuri_control::owner;
    use rikuri_control::state::StateDir;
    use rikuri_control::{node_id, tls};
    use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

    use crate::common::{Scratch, boot_only};

    const MADE: u64 = 1_800_000_000;

    async fn keys() -> (SessionKey, SessionKey) {
        let gate = CodeGate::new(MADE).unwrap();
        let code = gate.code();
        let (mut a, mut b) = tokio::io::duplex(8192);
        let host = async move { join_link::host(&mut a, [9; 48], &code, |_| async { true }).await };
        let joiner =
            async move { join_link::joiner(&mut b, [9; 48], &gate, || MADE + 1, |_| {}).await };
        let (h, j) = tokio::join!(host, joiner);
        (h.unwrap(), j.unwrap())
    }

    /// A claimed host and an unclaimed new node, both booted as real nodes.
    struct Two {
        _host_scratch: Scratch,
        host: StateDir,
        host_uuid: String,
        host_key: Vec<u8>,
        new_scratch: Scratch,
        dir: StateDir,
        uuid: String,
        key: Vec<u8>,
    }

    fn two() -> Two {
        let (h, j) = (Scratch::new(), Scratch::new());
        let hb = boot_only(&h);
        let host = StateDir::open(&h.0).unwrap();
        owner::set_password(&host, "correct horse battery", MADE).unwrap();
        let host_uuid = node_id::ensure(&host, MADE).unwrap();
        let host_key = hb.node_key.public().to_vec();
        drop(hb);
        let jb = boot_only(&j);
        let dir = StateDir::open(&j.0).unwrap();
        let uuid = node_id::ensure(&dir, MADE).unwrap();
        let key = jb.node_key.public().to_vec();
        drop(jb);
        Two {
            _host_scratch: h,
            host,
            host_uuid,
            host_key,
            new_scratch: j,
            dir,
            uuid,
            key,
        }
    }

    /// The host's side over `a`, closing it when done (as a real connection
    /// closes when its task ends).
    async fn host_side(
        t: &Two,
        key: SessionKey,
        mut a: DuplexStream,
    ) -> Result<NodeName, MoveError> {
        let name = NodeName::parse("kitchen").unwrap();
        join_household::host_transfer(&mut a, &key, &t.host, &t.host_uuid, &t.host_key, &name).await
    }

    async fn joiner_side(
        t: &Two,
        key: SessionKey,
        mut b: DuplexStream,
    ) -> Result<NodeName, MoveError> {
        join_household::joiner_transfer(&mut b, &key, &t.dir, &t.uuid, &t.key).await
    }

    #[tokio::test]
    async fn an_honest_transfer_adds_the_node_on_both_sides() {
        let t = two();
        let (hk, jk) = keys().await;
        let (a, b) = tokio::io::duplex(1 << 17);
        let (h, j) = tokio::join!(host_side(&t, hk, a), joiner_side(&t, jk, b));
        let added = h.unwrap();
        assert_eq!(added.as_str(), "rikuri01");
        assert_eq!(j.unwrap(), added);
        // Both registries are the same, the new node joined on both.
        let host_file: RegistryFile = t.host.read_json(household::FILE).unwrap().unwrap();
        let new_file: RegistryFile = t.dir.read_json(household::FILE).unwrap().unwrap();
        assert_eq!(host_file, new_file);
        let on_host = household::load(&t.host, &t.host_uuid, &t.host_key)
            .unwrap()
            .unwrap();
        assert_eq!(on_host.peer_key(&t.uuid).unwrap(), t.key.as_slice());
        let on_new = household::load(&t.dir, &t.uuid, &t.key).unwrap().unwrap();
        assert_eq!(
            on_new.peer_key(&t.host_uuid).unwrap(),
            t.host_key.as_slice()
        );
        // The new node holds the host's CA and owner; its next start serves
        // the household CA.
        assert!(owner::verify_password(&t.dir, "correct horse battery").unwrap());
        let booted = boot_only(&t.new_scratch);
        assert_eq!(
            Some(booted.identity.ca_der),
            t.host.read(tls::CA_CERT).unwrap()
        );
    }

    #[tokio::test]
    async fn a_host_without_an_owner_sends_nothing_and_writes_nothing() {
        let t = two();
        assert!(t.host.remove(owner::FILE).unwrap());
        let (hk, jk) = keys().await;
        let (a, b) = tokio::io::duplex(1 << 17);
        let (h, j) = tokio::join!(host_side(&t, hk, a), joiner_side(&t, jk, b));
        let err = h.unwrap_err();
        assert!(err.to_string().contains("owner"), "{err}");
        assert!(matches!(j, Err(MoveError::Closed)), "{j:?}");
        assert!(!t.host.exists(household::FILE), "a registry was written");
        assert!(!t.dir.exists(household::FILE));
        assert!(!t.dir.exists(JOINING));
    }

    // Hand mutant 93d survived: a host whose CA is not a household CA (made
    // before 2026-12-11, without name constraints) adds no node and writes
    // nothing, rather than leaving the new node to refuse it.
    #[tokio::test]
    async fn a_host_without_a_household_ca_sends_nothing_and_writes_nothing() {
        let t = two();
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P384_SHA384).unwrap();
        let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).unwrap();
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        let cert = params.self_signed(&key).unwrap();
        t.host.write(tls::CA_KEY, &key.serialize_der()).unwrap();
        t.host.write(tls::CA_CERT, cert.der()).unwrap();
        let (hk, jk) = keys().await;
        let (a, b) = tokio::io::duplex(1 << 17);
        let (h, j) = tokio::join!(host_side(&t, hk, a), joiner_side(&t, jk, b));
        let err = h.unwrap_err();
        assert!(matches!(err, MoveError::CannotHost(_)), "{err:?}");
        assert!(err.to_string().contains("no name constraints"), "{err}");
        assert!(matches!(j, Err(MoveError::Closed)), "{j:?}");
        assert!(!t.host.exists(household::FILE), "a registry was written");
        assert!(!t.dir.exists(JOINING));
    }

    #[tokio::test]
    async fn a_new_node_that_never_says_installed_stays_pending_on_the_host() {
        let t = two();
        let (hk, jk) = keys().await;
        let (a, mut b) = tokio::io::duplex(1 << 17);
        let (uuid, key) = (t.uuid.clone(), t.key.clone());
        // A new node that sends its hello, reads the household, then closes.
        let joiner = async move {
            let mut ch = Channel::new(&jk, Role::Joiner).unwrap();
            let hello = join_hello::seal_hello(&mut ch, &uuid, &key).unwrap();
            b.write_all(&u32::try_from(hello.len()).unwrap().to_be_bytes())
                .await
                .unwrap();
            b.write_all(&hello).await.unwrap();
            let mut len = [0u8; 4];
            b.read_exact(&mut len).await.unwrap();
            let mut body = vec![0u8; u32::from_be_bytes(len) as usize];
            b.read_exact(&mut body).await.unwrap();
        };
        let (h, ()) = tokio::join!(host_side(&t, hk, a), joiner);
        let err = h.unwrap_err();
        assert!(matches!(err, MoveError::Closed), "{err:?}");
        let on_host = household::load(&t.host, &t.host_uuid, &t.host_key)
            .unwrap()
            .unwrap();
        assert_eq!(on_host.peer_key(&t.uuid), Err(NotAPeer::Pending));
    }

    #[tokio::test]
    async fn a_new_node_with_an_owner_refuses_and_the_host_keeps_it_pending() {
        let t = two();
        owner::set_password(&t.dir, "another long password", MADE).unwrap();
        let (hk, jk) = keys().await;
        let (a, b) = tokio::io::duplex(1 << 17);
        let (h, j) = tokio::join!(host_side(&t, hk, a), joiner_side(&t, jk, b));
        let err = j.unwrap_err();
        assert!(err.to_string().contains("already has an owner"), "{err}");
        assert!(matches!(h, Err(MoveError::Closed)), "{h:?}");
        assert!(!t.dir.exists(household::FILE));
        assert!(!t.dir.exists(JOINING));
        let on_host = household::load(&t.host, &t.host_uuid, &t.host_key)
            .unwrap()
            .unwrap();
        assert_eq!(on_host.peer_key(&t.uuid), Err(NotAPeer::Pending));
    }

    #[tokio::test]
    async fn a_frame_longer_than_the_cap_is_refused_unread() {
        let t = two();
        let (hk, _jk) = keys().await;
        let (a, mut b) = tokio::io::duplex(1 << 17);
        let joiner = async move {
            let too_long = u32::try_from(rikuri_control::join_transfer::MAX_SEALED + 1).unwrap();
            b.write_all(&too_long.to_be_bytes()).await.unwrap();
            b
        };
        let (h, _b) = tokio::join!(host_side(&t, hk, a), joiner);
        assert!(matches!(h, Err(MoveError::TooLarge)), "{h:?}");
        assert!(!t.host.exists(household::FILE));
    }

    // CI's mutant `len > MAX_SEALED` -> `>=` (on 9f070b3): a frame of
    // exactly the cap is read and judged by the channel, not refused by
    // its length. Junk of that length fails to open instead.
    #[tokio::test]
    async fn a_frame_of_exactly_the_cap_is_read_and_judged_not_refused_by_length() {
        let t = two();
        let (hk, _jk) = keys().await;
        let (a, mut b) = tokio::io::duplex(1 << 17);
        let joiner = async move {
            let max = rikuri_control::join_transfer::MAX_SEALED;
            b.write_all(&u32::try_from(max).unwrap().to_be_bytes())
                .await
                .unwrap();
            b.write_all(&vec![7u8; max]).await.unwrap();
            b
        };
        let (h, _b) = tokio::join!(host_side(&t, hk, a), joiner);
        assert!(h.is_err(), "junk was taken for a hello");
        assert!(!matches!(h, Err(MoveError::TooLarge)), "{h:?}");
        assert!(!matches!(h, Err(MoveError::Timeout)), "{h:?}");
        assert!(!t.host.exists(household::FILE));
    }

    // Part 5c (b): the host's page says `Unsure` exactly when the host had
    // written the new node down as pending before the transfer failed, and
    // `Refused` when it had not. `host_move` says which.

    async fn host_move_side(
        t: &Two,
        key: SessionKey,
        mut a: DuplexStream,
    ) -> Result<NodeName, HostMoveError> {
        let name = NodeName::parse("kitchen").unwrap();
        join_household::host_move(&mut a, &key, &t.host, &t.host_uuid, &t.host_key, &name).await
    }

    async fn send(b: &mut DuplexStream, body: &[u8]) {
        b.write_all(&u32::try_from(body.len()).unwrap().to_be_bytes())
            .await
            .unwrap();
        b.write_all(body).await.unwrap();
    }

    async fn receive(b: &mut DuplexStream) -> Vec<u8> {
        let mut len = [0u8; 4];
        b.read_exact(&mut len).await.unwrap();
        let mut body = vec![0u8; u32::from_be_bytes(len) as usize];
        b.read_exact(&mut body).await.unwrap();
        body
    }

    fn pending_on_host(t: &Two) -> Vec<(String, bool)> {
        let file: RegistryFile = t.host.read_json(household::FILE).unwrap().unwrap();
        file.nodes
            .iter()
            .map(|m| (m.name.as_str().to_owned(), m.pending))
            .collect()
    }

    #[tokio::test]
    async fn a_failure_before_the_registry_write_has_nothing_pending() {
        let t = two();
        assert!(t.host.remove(owner::FILE).unwrap());
        let (hk, jk) = keys().await;
        let (a, b) = tokio::io::duplex(1 << 17);
        let (h, _j) = tokio::join!(host_move_side(&t, hk, a), joiner_side(&t, jk, b));
        let err = h.unwrap_err();
        assert!(matches!(err.error, MoveError::CannotHost(_)), "{err:?}");
        assert_eq!(err.pending, None);
    }

    #[tokio::test]
    async fn a_household_that_cannot_be_sent_leaves_the_node_pending_and_says_so() {
        let t = two();
        let (hk, jk) = keys().await;
        // A buffer smaller than the household: the host's write waits for a
        // reader, and the new node closes after its hello without reading.
        let (a, mut b) = tokio::io::duplex(64);
        let (uuid, key) = (t.uuid.clone(), t.key.clone());
        let joiner = async move {
            let mut ch = Channel::new(&jk, Role::Joiner).unwrap();
            send(
                &mut b,
                &join_hello::seal_hello(&mut ch, &uuid, &key).unwrap(),
            )
            .await;
        };
        let (h, ()) = tokio::join!(host_move_side(&t, hk, a), joiner);
        let err = h.unwrap_err();
        assert!(
            matches!(err.error, MoveError::Io | MoveError::Closed),
            "{err:?}"
        );
        assert_eq!(err.pending.as_ref().map(NodeName::as_str), Some("rikuri01"));
        assert_eq!(
            pending_on_host(&t),
            [("kitchen".to_owned(), false), ("rikuri01".to_owned(), true)]
        );
    }

    #[tokio::test]
    async fn an_installed_that_does_not_open_leaves_the_node_pending_and_says_so() {
        let t = two();
        let (hk, jk) = keys().await;
        let (a, mut b) = tokio::io::duplex(1 << 17);
        let (uuid, key) = (t.uuid.clone(), t.key.clone());
        let joiner = async move {
            let mut ch = Channel::new(&jk, Role::Joiner).unwrap();
            send(
                &mut b,
                &join_hello::seal_hello(&mut ch, &uuid, &key).unwrap(),
            )
            .await;
            receive(&mut b).await;
            send(&mut b, &[7u8; 40]).await;
            b
        };
        let (h, _b) = tokio::join!(host_move_side(&t, hk, a), joiner);
        let err = h.unwrap_err();
        assert!(matches!(err.error, MoveError::Transfer(_)), "{err:?}");
        assert_eq!(err.pending.as_ref().map(NodeName::as_str), Some("rikuri01"));
        assert_eq!(
            pending_on_host(&t),
            [("kitchen".to_owned(), false), ("rikuri01".to_owned(), true)]
        );
    }

    #[tokio::test]
    async fn a_mark_that_fails_after_installed_says_the_node_is_pending() {
        let t = two();
        let (hk, jk) = keys().await;
        let (a, mut b) = tokio::io::duplex(1 << 17);
        let (uuid, key) = (t.uuid.clone(), t.key.clone());
        let host_dir = t.host.clone();
        let joiner = async move {
            let mut ch = Channel::new(&jk, Role::Joiner).unwrap();
            send(
                &mut b,
                &join_hello::seal_hello(&mut ch, &uuid, &key).unwrap(),
            )
            .await;
            let sealed = receive(&mut b).await;
            join_household::open_household(&mut ch, &sealed).unwrap();
            // The host's registry goes before its mark: the mark fails.
            assert!(host_dir.remove(household::FILE).unwrap());
            send(&mut b, &join_household::seal_installed(&mut ch).unwrap()).await;
            b
        };
        let (h, _b) = tokio::join!(host_move_side(&t, hk, a), joiner);
        let err = h.unwrap_err();
        assert!(matches!(err.error, MoveError::Mark(_)), "{err:?}");
        assert_eq!(err.pending.as_ref().map(NodeName::as_str), Some("rikuri01"));
    }
}
