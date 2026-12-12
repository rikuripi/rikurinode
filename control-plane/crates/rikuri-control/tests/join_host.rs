//! The host's side of a node join (household plan P4, task 3 parts 4 and
//! 5c): from a signed-in node with an owner and a household CA to a new
//! node's real HTTPS listener (the test node, as main.rs serves it), one
//! attempt at a time, stopping at the check for the owner's answer, then
//! sending the household; every refusal in words, and a transfer whose end
//! this node cannot know said as such.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

mod common;

// The tests sit in a `#[cfg(test)]` module so that clippy.toml's
// `allow-unwrap-in-tests` covers their helpers too, with no `#[allow]`.
#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use rikuri_control::household::{self, RegistryFile};
    use rikuri_control::join::Code;
    use rikuri_control::join_desk::{Screen, Ticket};
    use rikuri_control::join_host::{HostError, HostJoins, HostState};
    use rikuri_control::state::StateDir;
    use rikuri_control::{owner, status, tls};
    use tokio::sync::watch;

    use super::common::{Node, Scratch, boot_only, hostname_file};

    const PASSWORD: &str = "correct horse battery";

    /// The adding node: booted once (its household CA and node key), with
    /// an owner and, unless `name` is `None`, a hostname file.
    struct Host {
        scratch: Scratch,
        dir: StateDir,
    }

    impl Host {
        fn new(name: Option<&str>, with_owner: bool) -> Host {
            let scratch = Scratch::new();
            drop(boot_only(&scratch));
            let dir = StateDir::open(&scratch.0).unwrap();
            if with_owner {
                owner::set_password(&dir, PASSWORD, 1_800_000_000).unwrap();
            }
            match name {
                Some(name) => std::fs::write(hostname_file(&scratch), name).unwrap(),
                None => {
                    let _ = std::fs::remove_file(hostname_file(&scratch));
                }
            }
            Host { scratch, dir }
        }

        fn named() -> Host {
            Host::new(Some("kitchen\n"), true)
        }

        fn joins(&self) -> Arc<HostJoins> {
            HostJoins::for_node(
                self.dir.clone(),
                hostname_file(&self.scratch),
                status::unix_now,
            )
        }

        fn registry(&self) -> Option<RegistryFile> {
            self.dir.read_json(household::FILE).unwrap()
        }
    }

    fn code_of(ticket: &mut Ticket) -> Code {
        match ticket.screen.try_recv().unwrap() {
            Screen::Code(text) => Code::parse(&text).unwrap(),
            other => panic!("expected the code, got {other:?}"),
        }
    }

    async fn next(ticket: &mut Ticket) -> Option<Screen> {
        tokio::time::timeout(Duration::from_secs(10), ticket.screen.recv())
            .await
            .expect("the screen showed nothing more")
    }

    /// Waits for the first state that is not `Connecting`; when
    /// `past_confirm`, for the attempt's end (after an answer, the check
    /// stays shown until the new node has replied, and a proven code is
    /// followed by the transfer).
    async fn settled(rx: &mut watch::Receiver<HostState>, past_confirm: bool) -> HostState {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let state = rx.borrow_and_update().clone();
                let waiting = matches!(state, HostState::Connecting)
                    || (past_confirm
                        && matches!(
                            state,
                            HostState::Confirmed | HostState::Check(_) | HostState::Proven
                        ));
                if !waiting {
                    return state;
                }
                rx.changed().await.unwrap();
            }
        })
        .await
        .unwrap()
    }

    fn target(node: &Node) -> String {
        format!("127.0.0.1:{}", node.https.port())
    }

    /// The whole join from the host's side: the new node installs the
    /// household and this node lists it as joined under the name it gave.
    #[tokio::test]
    async fn the_owner_confirms_the_same_check_and_the_node_is_added() {
        let host = Host::named();
        let node = Node::start().await;
        let mut ticket = node.desk.arm().unwrap();
        let code = code_of(&mut ticket);
        let joins = host.joins();
        let mut rx = joins.start(target(&node), code).unwrap();
        let HostState::Check(check) = settled(&mut rx, false).await else {
            panic!("no check")
        };
        assert_eq!(next(&mut ticket).await, Some(Screen::Check(check)));
        joins.confirm(true).unwrap();
        // The page shows the answer at once, never the check again.
        assert!(
            !matches!(*rx.borrow(), HostState::Check(_)),
            "{:?}",
            *rx.borrow()
        );
        let HostState::Added(name) = settled(&mut rx, true).await else {
            panic!("not added: {:?}", *rx.borrow())
        };
        assert_eq!(next(&mut ticket).await, Some(Screen::Proven));
        // No system bus here: the new node joined but keeps its name.
        match next(&mut ticket).await {
            Some(Screen::Joined(joined) | Screen::Unnamed(joined, _)) => assert_eq!(joined, name),
            other => panic!("expected the node joined, got {other:?}"),
        }
        // This node lists it as joined, under that name; the host is listed
        // under its own name.
        let registry = host.registry().unwrap();
        let listed: Vec<(&str, bool)> = registry
            .nodes
            .iter()
            .map(|m| (m.name.as_str(), m.pending))
            .collect();
        assert_eq!(listed, [("kitchen", false), (name.as_str(), false)]);
        // The new node holds this node's household CA and owner.
        let dir = StateDir::open(&node.scratch.0).unwrap();
        assert_eq!(
            dir.read(tls::CA_CERT).unwrap(),
            host.dir.read(tls::CA_CERT).unwrap()
        );
        assert!(owner::verify_password(&dir, PASSWORD).unwrap());
        node.stop().await;
    }

    #[tokio::test]
    async fn a_check_the_owner_does_not_confirm_proves_nothing() {
        let host = Host::named();
        let node = Node::start().await;
        let mut ticket = node.desk.arm().unwrap();
        let code = code_of(&mut ticket);
        let joins = host.joins();
        let mut rx = joins.start(target(&node), code.clone()).unwrap();
        assert!(matches!(settled(&mut rx, false).await, HostState::Check(_)));
        joins.confirm(false).unwrap();
        assert_eq!(
            settled(&mut rx, true).await,
            HostState::Refused("the check was not confirmed: the join was stopped".to_owned())
        );
        assert_eq!(host.registry(), None, "a registry was written");
        // The new node counted no try: the same code still joins.
        let mut rx = joins.start(target(&node), code).unwrap();
        assert!(matches!(settled(&mut rx, false).await, HostState::Check(_)));
        joins.confirm(true).unwrap();
        assert!(matches!(settled(&mut rx, true).await, HostState::Added(_)));
        node.stop().await;
    }

    #[tokio::test]
    async fn a_wrong_code_is_refused_by_the_new_node() {
        let host = Host::named();
        let node = Node::start().await;
        let mut ticket = node.desk.arm().unwrap();
        let right = code_of(&mut ticket);
        let wrong = if right == Code::parse("00000000").unwrap() {
            Code::parse("11111111").unwrap()
        } else {
            Code::parse("00000000").unwrap()
        };
        let joins = host.joins();
        let mut rx = joins.start(target(&node), wrong).unwrap();
        assert!(matches!(settled(&mut rx, false).await, HostState::Check(_)));
        joins.confirm(true).unwrap();
        let HostState::Refused(why) = settled(&mut rx, true).await else {
            panic!("not refused")
        };
        assert!(why.contains("refused the code"), "{why}");
        assert_eq!(host.registry(), None, "a registry was written");
        node.stop().await;
    }

    #[tokio::test]
    async fn one_attempt_at_a_time_and_no_answer_without_a_check() {
        let host = Host::named();
        let node = Node::start().await;
        let mut ticket = node.desk.arm().unwrap();
        let code = code_of(&mut ticket);
        let joins = host.joins();
        assert_eq!(joins.confirm(true).err(), Some(HostError::NoCheck));
        let mut rx = joins.start(target(&node), code.clone()).unwrap();
        assert!(matches!(settled(&mut rx, false).await, HostState::Check(_)));
        assert_eq!(
            joins.start(target(&node), code).err(),
            Some(HostError::Busy)
        );
        joins.confirm(true).unwrap();
        assert!(matches!(settled(&mut rx, true).await, HostState::Added(_)));
        assert_eq!(joins.confirm(true).err(), Some(HostError::NoCheck));
        node.stop().await;
    }

    #[tokio::test]
    async fn a_node_with_no_code_on_its_screen_ends_the_attempt_visibly() {
        let host = Host::named();
        let node = Node::start().await;
        let joins = host.joins();
        let mut rx = joins
            .start(target(&node), Code::parse("12345678").unwrap())
            .unwrap();
        let HostState::Refused(why) = settled(&mut rx, false).await else {
            panic!("not refused")
        };
        assert!(why.contains("other node"), "{why}");
        node.stop().await;
    }

    #[tokio::test]
    async fn an_address_where_nothing_listens_is_refused_in_words() {
        let host = Host::named();
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = closed.local_addr().unwrap().port();
        drop(closed);
        let joins = host.joins();
        let mut rx = joins
            .start(
                format!("127.0.0.1:{port}"),
                Code::parse("12345678").unwrap(),
            )
            .unwrap();
        let HostState::Refused(why) = settled(&mut rx, false).await else {
            panic!("not refused")
        };
        assert!(why.contains("could not reach"), "{why}");
        // A finished attempt frees the slot.
        assert!(
            joins
                .start(
                    format!("127.0.0.1:{port}"),
                    Code::parse("12345678").unwrap()
                )
                .is_ok()
        );
    }

    /// While connecting there is no check to answer.
    #[tokio::test]
    async fn no_answer_is_taken_while_connecting() {
        let host = Host::named();
        // Accepts the connection and never speaks TLS.
        let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = silent.local_addr().unwrap();
        let held = tokio::spawn(async move {
            let (_tcp, _) = silent.accept().await.unwrap();
            tokio::time::sleep(Duration::from_secs(30)).await;
        });
        let joins = host.joins();
        let rx = joins
            .start(addr.to_string(), Code::parse("12345678").unwrap())
            .unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(*rx.borrow(), HostState::Connecting);
        assert_eq!(joins.confirm(true).err(), Some(HostError::NoCheck));
        held.abort();
    }

    /// A TLS server that negotiates no join protocol (not a Rikuri node, or
    /// one too old to take joins) is refused before any step is sent.
    #[tokio::test]
    async fn a_server_that_does_not_take_joins_is_refused_in_words() {
        use rustls_pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
        let host = Host::named();
        let cert = rcgen::generate_simple_self_signed(vec!["old.local".to_owned()]).unwrap();
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der()));
        let chain = vec![CertificateDer::from(cert.cert.der().to_vec())];
        let config = std::sync::Arc::new(
            rustls::ServerConfig::builder()
                .with_no_client_auth()
                .with_single_cert(chain, key)
                .unwrap(),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut tls = tokio_rustls::TlsAcceptor::from(config)
                .accept(tcp)
                .await
                .unwrap();
            let mut byte = [0u8; 1];
            // Nothing may arrive: the host refuses before sending a step.
            let read = tokio::io::AsyncReadExt::read(&mut tls, &mut byte).await;
            matches!(read, Ok(0) | Err(_))
        });
        let joins = host.joins();
        let mut rx = joins
            .start(addr.to_string(), Code::parse("12345678").unwrap())
            .unwrap();
        let HostState::Refused(why) = settled(&mut rx, false).await else {
            panic!("not refused")
        };
        assert_eq!(why, format!("the node at {addr} does not take joins"));
        let sent_nothing = tokio::time::timeout(Duration::from_secs(10), server)
            .await
            .unwrap()
            .unwrap();
        assert!(sent_nothing, "the host sent a step");
    }

    /// A node that has no name of its own (no hostname file, or the setup
    /// name) cannot list itself in a household: refused before connecting,
    /// so the new node's screen still shows its code.
    #[tokio::test]
    async fn a_host_without_a_name_of_its_own_is_refused_before_connecting() {
        for name in [None, Some("rikurisetup\n"), Some("# only a comment\n")] {
            let host = Host::new(name, true);
            let node = Node::start().await;
            let mut ticket = node.desk.arm().unwrap();
            let code = code_of(&mut ticket);
            let joins = host.joins();
            let mut rx = joins.start(target(&node), code).unwrap();
            let HostState::Refused(why) = settled(&mut rx, false).await else {
                panic!("not refused for {name:?}")
            };
            assert!(why.contains("name of its own"), "{name:?}: {why}");
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert!(
                ticket.screen.try_recv().is_err(),
                "the new node was reached for {name:?}"
            );
            assert_eq!(host.registry(), None);
            node.stop().await;
        }
    }

    /// A host with no owner proves the code but sends nothing: refused in
    /// words, no registry written, and the new node installs nothing.
    #[tokio::test]
    async fn a_host_without_an_owner_is_refused_and_sends_nothing() {
        let host = Host::new(Some("kitchen\n"), false);
        let node = Node::start().await;
        let old_ca = node.booted.identity.ca_der.clone();
        let mut ticket = node.desk.arm().unwrap();
        let code = code_of(&mut ticket);
        let joins = host.joins();
        let mut rx = joins.start(target(&node), code).unwrap();
        assert!(matches!(settled(&mut rx, false).await, HostState::Check(_)));
        joins.confirm(true).unwrap();
        let HostState::Refused(why) = settled(&mut rx, true).await else {
            panic!("not refused: {:?}", *rx.borrow())
        };
        assert_eq!(why, "this node cannot add a node: it has no owner");
        assert_eq!(host.registry(), None, "a registry was written");
        let dir = StateDir::open(&node.scratch.0).unwrap();
        assert!(!owner::exists(&dir));
        assert_eq!(dir.read(tls::CA_CERT).unwrap(), Some(old_ca));
        node.stop().await;
    }

    /// The household was sent but the new node never said it installed it
    /// (here it refuses it: an owner claimed it at its own page meanwhile).
    /// This node cannot know whether the new node joined: it says so, and
    /// keeps it listed as still joining under the name it gave.
    #[tokio::test]
    async fn a_transfer_without_installed_is_unsure_and_stays_pending() {
        let host = Host::named();
        let node = Node::start().await;
        let mut ticket = node.desk.arm().unwrap();
        let code = code_of(&mut ticket);
        let joins = host.joins();
        let mut rx = joins.start(target(&node), code).unwrap();
        assert!(matches!(settled(&mut rx, false).await, HostState::Check(_)));
        let dir = StateDir::open(&node.scratch.0).unwrap();
        owner::set_password(&dir, "someone else's password", 1_800_000_000).unwrap();
        joins.confirm(true).unwrap();
        let HostState::Unsure { name, why } = settled(&mut rx, true).await else {
            panic!("not unsure: {:?}", *rx.borrow())
        };
        assert!(!why.is_empty());
        let registry = host.registry().unwrap();
        let listed: Vec<(&str, bool)> = registry
            .nodes
            .iter()
            .map(|m| (m.name.as_str(), m.pending))
            .collect();
        assert_eq!(listed, [("kitchen", false), (name.as_str(), true)]);
        // The new node kept its own owner and CA.
        assert!(owner::verify_password(&dir, "someone else's password").unwrap());
        node.stop().await;
    }

    /// A clock that cannot be read refuses before connecting: the node id
    /// made at the first join needs it (the clock is the composition
    /// root's, injected here).
    #[tokio::test]
    async fn a_host_whose_clock_cannot_be_read_is_refused_before_connecting() {
        let host = Host::named();
        let node = Node::start().await;
        let mut ticket = node.desk.arm().unwrap();
        let code = code_of(&mut ticket);
        let joins = HostJoins::for_node(host.dir.clone(), hostname_file(&host.scratch), || None);
        let mut rx = joins.start(target(&node), code).unwrap();
        assert_eq!(
            settled(&mut rx, false).await,
            HostState::Refused("this node's clock cannot be read: no node is added".to_owned())
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            ticket.screen.try_recv().is_err(),
            "the new node was reached"
        );
        assert_eq!(host.registry(), None);
        node.stop().await;
    }

    /// After a proven code the page says the household is being sent
    /// (`Proven`) until the transfer ends; a new node that then closes
    /// before its hello was written down nowhere: refused, nothing pending.
    #[tokio::test]
    async fn the_household_being_sent_is_shown_until_the_transfer_ends() {
        use rikuri_control::join::CodeGate;
        use rikuri_control::join_link;
        use rikuri_control::join_wire::{self, JOIN_ALPN};
        use rustls_pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
        let host = Host::named();
        let cert = rcgen::generate_simple_self_signed(vec!["new.local".to_owned()]).unwrap();
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der()));
        let chain = vec![CertificateDer::from(cert.cert.der().to_vec())];
        let mut config = rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(chain, key)
            .unwrap();
        config.alpn_protocols = vec![JOIN_ALPN.to_vec()];
        let config = std::sync::Arc::new(config);
        let made = status::unix_now().unwrap();
        let gate = CodeGate::new(made).unwrap();
        let code = gate.code();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (release, released) = tokio::sync::oneshot::channel::<()>();
        // A new node that proves the code, then holds the connection without
        // sending its hello until released.
        let new_node = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut tls = tokio_rustls::TlsAcceptor::from(config)
                .accept(tcp)
                .await
                .unwrap();
            let channel = join_wire::channel(tls.get_ref().1).unwrap();
            join_link::joiner(&mut tls, channel, &gate, move || made + 1, |_| {})
                .await
                .unwrap();
            let _ = released.await;
        });
        let joins = host.joins();
        let mut rx = joins.start(addr.to_string(), code).unwrap();
        assert!(matches!(settled(&mut rx, false).await, HostState::Check(_)));
        joins.confirm(true).unwrap();
        tokio::time::timeout(Duration::from_secs(10), async {
            while *rx.borrow_and_update() != HostState::Proven {
                rx.changed().await.unwrap();
            }
        })
        .await
        .expect("the page never said the household is being sent");
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(*rx.borrow(), HostState::Proven);
        release.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(10), new_node)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            settled(&mut rx, true).await,
            HostState::Refused("the other node closed the connection".to_owned())
        );
        assert_eq!(host.registry(), None, "a registry was written");
    }

    #[test]
    fn every_host_error_says_what_happened() {
        assert_eq!(
            HostError::Busy.to_string(),
            "another node is being added: wait until it ends"
        );
        assert_eq!(
            HostError::NoCheck.to_string(),
            "no check is waiting for an answer"
        );
    }
}
