//! The join through the node's own HTTPS port (household plan P4): a host's
//! join client, offering only the join's ALPN protocol, reaches the join desk
//! on the listener that serves the pages, from the LAN only; the pages are
//! unchanged for every other client.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

mod common;

// The tests sit in a `#[cfg(test)]` module so that clippy.toml's
// `allow-unwrap-in-tests` covers their helpers too, with no `#[allow]`.
#[cfg(test)]
mod tests {
    use std::net::IpAddr;
    use std::sync::Arc;

    use rikuri_control::join::Code;
    use rikuri_control::join_desk::{self, Ended, JoinDesk, Screen};
    use rikuri_control::join_link::{self, LinkError};
    use rikuri_control::join_wire::{self, JOIN_ALPN};
    use rikuri_control::{api_router, join_allowed, serve_tls};
    use rustls_pki_types::ServerName;
    use tokio::net::{TcpListener, TcpStream};
    use tokio_rustls::TlsConnector;
    use tokio_rustls::client::TlsStream;

    use super::common::bus::{Answer, Bus};
    use super::common::{Node, Req, bus_socket, hostname_file, https};

    async fn connect(addr: std::net::SocketAddr) -> Result<TlsStream<TcpStream>, String> {
        let tcp = TcpStream::connect(addr).await.map_err(|e| e.to_string())?;
        let name = ServerName::try_from("rikurisetup.local").unwrap();
        TlsConnector::from(join_wire::host_client_config())
            .connect(name, tcp)
            .await
            .map_err(|e| e.to_string())
    }

    async fn host_join(
        tls: &mut TlsStream<TcpStream>,
        code: &Code,
    ) -> Result<rikuri_control::join::SessionKey, LinkError> {
        let channel = join_wire::channel(tls.get_ref().1).unwrap();
        join_link::host(tls, channel, code, |_| async { true }).await
    }

    fn code_of(screen: &Screen) -> Code {
        match screen {
            Screen::Code(text) => Code::parse(text).unwrap(),
            other => panic!("expected the code, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_host_joins_through_the_nodes_https_port() {
        let node = Node::start().await;
        let mut ticket = node.desk.arm().unwrap();
        let code = code_of(&ticket.screen.recv().await.unwrap());
        let mut tls = connect(node.https).await.unwrap();
        assert_eq!(tls.get_ref().1.alpn_protocol(), Some(JOIN_ALPN));
        assert!(host_join(&mut tls, &code).await.is_ok());
        assert!(matches!(ticket.screen.recv().await, Some(Screen::Check(_))));
        assert_eq!(ticket.screen.recv().await, Some(Screen::Proven));
        node.stop().await;
    }

    #[tokio::test]
    async fn the_pages_are_unchanged_on_the_same_port() {
        let node = Node::start().await;
        let _ticket = node.desk.arm().unwrap();
        let reply = https(&node, Req::get("/api/setup")).await.unwrap();
        assert_eq!(reply.status, 200, "{}", reply.body);
        node.stop().await;
    }

    /// The node closed the join connection without answering a step: the
    /// host sees the end of the stream, or a reset when the node closed with
    /// the host's commitment unread. A page server reading the frame as a
    /// request would answer instead (a malformed step, not a closed one).
    fn assert_closed(error: Option<LinkError>) {
        assert!(
            matches!(error, Some(LinkError::Closed | LinkError::Io)),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn a_join_with_no_code_on_the_screen_is_closed() {
        let node = Node::start().await;
        let mut tls = connect(node.https).await.unwrap();
        let code = Code::parse("12345678").unwrap();
        assert_closed(host_join(&mut tls, &code).await.err());
        node.stop().await;
    }

    /// A listener served without a desk (`serve_tls`) closes a join
    /// connection rather than reading it as a page request.
    #[tokio::test]
    async fn a_listener_without_a_desk_closes_a_join() {
        let node = Node::start().await;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::spawn(serve_tls(
            listener,
            node.booted.identity.config.clone(),
            api_router(node.booted.app.clone()),
            async {
                let _ = stopped.await;
            },
        ));
        let desk = JoinDesk::new(rikuri_control::status::unix_now);
        let mut ticket = desk.arm().unwrap();
        let code = code_of(&ticket.screen.recv().await.unwrap());
        let mut tls = connect(addr).await.unwrap();
        assert_closed(host_join(&mut tls, &code).await.err());
        stop.send(()).unwrap();
        server.await.unwrap().unwrap();
        node.stop().await;
    }

    #[test]
    fn a_join_is_taken_from_the_lan_and_this_machine_only() {
        for (ip, allowed) in [
            ("127.0.0.1", true),
            ("::1", true),
            ("192.168.68.65", true),
            ("10.0.0.2", true),
            ("172.16.5.4", true),
            ("fd00::1", true),
            ("fe80::1", true),
            ("8.8.8.8", false),
            ("2001:4860:4860::8888", false),
            ("::ffff:8.8.8.8", false),
            ("::ffff:192.168.1.9", true),
            ("100.64.1.1", false),
        ] {
            let ip: IpAddr = ip.parse().unwrap();
            assert_eq!(join_allowed(ip), allowed, "{ip}");
        }
    }

    /// The node's HTTPS listener keeps choosing HTTP/1.1 for a browser, and
    /// for any client that offers it beside the join's protocol: only a
    /// client offering the join alone (the host's) reaches the desk.
    #[tokio::test]
    async fn a_browser_still_gets_http_1_1() {
        let node = Node::start().await;
        let mut roots = rustls::RootCertStore::empty();
        roots
            .add(rustls_pki_types::CertificateDer::from(node.ca_der()))
            .unwrap();
        let offers = [
            vec![b"h2".to_vec(), b"http/1.1".to_vec()],
            vec![JOIN_ALPN.to_vec(), b"http/1.1".to_vec()],
        ];
        for offer in offers {
            let mut config = rustls::ClientConfig::builder()
                .with_root_certificates(roots.clone())
                .with_no_client_auth();
            config.alpn_protocols = offer;
            let tcp = TcpStream::connect(node.https).await.unwrap();
            let tls = TlsConnector::from(Arc::new(config))
                .connect(ServerName::try_from("rikuri01.local").unwrap(), tcp)
                .await
                .unwrap();
            assert_eq!(tls.get_ref().1.alpn_protocol(), Some(&b"http/1.1"[..]));
        }
        node.stop().await;
    }

    /// Part 5c (a): after the host proved the code, the new node receives
    /// the household on the same connection, installs it and says so on its
    /// screen; the host marks it joined.
    #[tokio::test]
    async fn the_new_node_receives_the_household_on_the_join_connection() {
        use rikuri_control::hostname::NodeName;
        use rikuri_control::state::StateDir;
        use rikuri_control::{household, join_household, node_id, owner, tls};

        let host_scratch = super::common::Scratch::new();
        let hb = super::common::boot_only(&host_scratch);
        let host = StateDir::open(&host_scratch.0).unwrap();
        owner::set_password(&host, "correct horse battery", 1_800_000_000).unwrap();
        let host_uuid = node_id::ensure(&host, 1_800_000_000).unwrap();
        let host_key = hb.node_key.public().to_vec();
        drop(hb);

        let node = Node::start().await;
        let dir = StateDir::open(&node.scratch.0).unwrap();
        // systemd-hostnamed's stand-in: it writes the hostname file.
        let bus = Bus::start(
            bus_socket(&node.scratch),
            hostname_file(&node.scratch),
            Answer::Renamed,
        );
        let mut ticket = node.desk.arm().unwrap();
        let code = code_of(&ticket.screen.recv().await.unwrap());
        let mut tls_stream = connect(node.https).await.unwrap();
        let key = host_join(&mut tls_stream, &code).await.unwrap();
        let my_name = NodeName::parse("kitchen").unwrap();
        let added = join_household::host_transfer(
            &mut tls_stream,
            &key,
            &host,
            &host_uuid,
            &host_key,
            &my_name,
        )
        .await
        .unwrap();
        assert!(matches!(next(&mut ticket).await, Some(Screen::Check(_))));
        assert_eq!(next(&mut ticket).await, Some(Screen::Proven));
        assert_eq!(
            next(&mut ticket).await,
            Some(Screen::Joined(added.as_str().to_owned()))
        );
        // It took its household name as its hostname, once.
        assert_eq!(bus.seen().names, [added.as_str()]);
        assert_eq!(
            std::fs::read_to_string(hostname_file(&node.scratch)).unwrap(),
            format!("{}\n", added.as_str())
        );
        drop(bus);
        // Installed on the new node: the host's CA, owner and registry.
        assert_eq!(
            dir.read(tls::CA_CERT).unwrap(),
            host.read(tls::CA_CERT).unwrap()
        );
        assert!(owner::verify_password(&dir, "correct horse battery").unwrap());
        // The desk made the node's id when it sent its hello.
        let uuid = node_id::load(&dir).unwrap().unwrap();
        let on_host = household::load(&host, &host_uuid, &host_key)
            .unwrap()
            .unwrap();
        assert_eq!(
            on_host.peer_key(&uuid).unwrap(),
            node.booted.node_key.public()
        );
        // The desk says the node joined, for the daemon to start again
        // under the household's CA (part 5c (a)).
        let desk = node.desk.clone();
        let ended = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            join_desk::until_joined(desk, std::future::pending()),
        )
        .await
        .expect("the desk never said the node joined");
        assert_eq!(ended, Ended::Joined(added.clone()));
        // A stop wins when both are ready (twenty tries: an unbiased choice
        // would pick the join about half the time).
        for _ in 0..20 {
            let ended = join_desk::until_joined(node.desk.clone(), async {}).await;
            assert_eq!(ended, Ended::Stopped);
        }
        // Started again on the same folder, as the daemon does then: it
        // serves under the household's CA, with a certificate issued by it.
        let old_ca = node.booted.identity.ca_der.clone();
        let node = node.restart().await;
        assert_eq!(
            Some(node.booted.identity.ca_der.clone()),
            host.read(tls::CA_CERT).unwrap()
        );
        assert_ne!(node.booted.identity.ca_der, old_ca);
        assert!(node.booted.identity.server_issued, "no certificate issued");
        node.stop().await;
    }

    /// A node that cannot take its household name (here nothing answers on
    /// the system bus) still joined: the screen says it joined, under which
    /// name, and why it keeps its present one; the daemon starts again.
    #[tokio::test]
    async fn a_name_that_cannot_be_taken_is_shown_and_the_node_still_joined() {
        use rikuri_control::hostname::NodeName;
        use rikuri_control::state::StateDir;
        use rikuri_control::{join_household, node_id, owner};

        let host_scratch = super::common::Scratch::new();
        let hb = super::common::boot_only(&host_scratch);
        let host = StateDir::open(&host_scratch.0).unwrap();
        owner::set_password(&host, "correct horse battery", 1_800_000_000).unwrap();
        let host_uuid = node_id::ensure(&host, 1_800_000_000).unwrap();
        let host_key = hb.node_key.public().to_vec();
        drop(hb);

        let node = Node::start().await;
        let before = std::fs::read_to_string(hostname_file(&node.scratch)).ok();
        let mut ticket = node.desk.arm().unwrap();
        let code = code_of(&ticket.screen.recv().await.unwrap());
        let mut tls_stream = connect(node.https).await.unwrap();
        let key = host_join(&mut tls_stream, &code).await.unwrap();
        let added = join_household::host_transfer(
            &mut tls_stream,
            &key,
            &host,
            &host_uuid,
            &host_key,
            &NodeName::parse("kitchen").unwrap(),
        )
        .await
        .unwrap();
        assert!(matches!(next(&mut ticket).await, Some(Screen::Check(_))));
        assert_eq!(next(&mut ticket).await, Some(Screen::Proven));
        match next(&mut ticket).await {
            Some(Screen::Unnamed(name, why)) => {
                assert_eq!(name, added.as_str());
                assert!(!why.is_empty());
            }
            other => panic!("expected the name not taken, got {other:?}"),
        }
        assert_eq!(
            std::fs::read_to_string(hostname_file(&node.scratch)).ok(),
            before,
            "the hostname file changed"
        );
        let ended = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            join_desk::until_joined(node.desk.clone(), std::future::pending()),
        )
        .await
        .expect("the desk never said the node joined");
        assert_eq!(ended, Ended::Joined(added));
        node.stop().await;
    }

    /// While one host's transfer runs, a second host is refused as busy: the
    /// guard covers the transfer, not only the code's proof (part 5c (a)).
    #[tokio::test]
    async fn a_second_host_during_a_transfer_is_refused_as_busy() {
        use rikuri_control::hostname::NodeName;
        use rikuri_control::state::StateDir;
        use rikuri_control::{join_household, node_id, owner};

        let host_scratch = super::common::Scratch::new();
        let hb = super::common::boot_only(&host_scratch);
        let host = StateDir::open(&host_scratch.0).unwrap();
        owner::set_password(&host, "correct horse battery", 1_800_000_000).unwrap();
        let host_uuid = node_id::ensure(&host, 1_800_000_000).unwrap();
        let host_key = hb.node_key.public().to_vec();
        drop(hb);

        let node = Node::start().await;
        let mut ticket = node.desk.arm().unwrap();
        let code = code_of(&ticket.screen.recv().await.unwrap());
        let mut first = connect(node.https).await.unwrap();
        let key = host_join(&mut first, &code).await.unwrap();
        assert!(matches!(next(&mut ticket).await, Some(Screen::Check(_))));
        assert_eq!(next(&mut ticket).await, Some(Screen::Proven));
        // The new node now waits for the household on `first`.
        let mut second = connect(node.https).await.unwrap();
        assert!(host_join(&mut second, &code).await.is_err());
        match next(&mut ticket).await {
            Some(Screen::Refused(why)) => {
                assert!(why.contains("while a join was running"), "{why}")
            }
            other => panic!("expected the second host refused as busy, got {other:?}"),
        }
        // The first transfer still completes.
        let added = join_household::host_transfer(
            &mut first,
            &key,
            &host,
            &host_uuid,
            &host_key,
            &NodeName::parse("kitchen").unwrap(),
        )
        .await
        .unwrap();
        match next(&mut ticket).await {
            Some(Screen::Joined(name) | Screen::Unnamed(name, _)) => {
                assert_eq!(name, added.as_str());
            }
            other => panic!("expected the join's end, got {other:?}"),
        }
        node.stop().await;
    }

    /// A stop wins over a join, and nothing joined means the desk waits.
    #[tokio::test]
    async fn the_desk_says_joined_only_after_an_install_and_a_stop_wins() {
        let node = Node::start().await;
        let waited =
            tokio::time::timeout(std::time::Duration::from_millis(300), node.desk.joined()).await;
        assert!(waited.is_err(), "joined with nothing installed");
        let ended = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            join_desk::until_joined(node.desk.clone(), async {}),
        )
        .await
        .expect("a completed stop was not taken");
        assert_eq!(ended, Ended::Stopped);
        node.stop().await;
    }

    /// A new node whose install is refused tells its screen why, and the
    /// host's transfer fails: no `Joined` line ever appears.
    #[tokio::test]
    async fn a_refused_transfer_is_shown_on_the_screen() {
        use rikuri_control::hostname::NodeName;
        use rikuri_control::join_household;
        use rikuri_control::state::StateDir;

        // A host with no owner cannot send a household.
        let host_scratch = super::common::Scratch::new();
        let hb = super::common::boot_only(&host_scratch);
        let host = StateDir::open(&host_scratch.0).unwrap();
        let host_uuid = rikuri_control::node_id::ensure(&host, 1_800_000_000).unwrap();
        let host_key = hb.node_key.public().to_vec();
        drop(hb);

        let node = Node::start().await;
        let mut ticket = node.desk.arm().unwrap();
        let code = code_of(&ticket.screen.recv().await.unwrap());
        let mut tls_stream = connect(node.https).await.unwrap();
        let key = host_join(&mut tls_stream, &code).await.unwrap();
        let my_name = NodeName::parse("kitchen").unwrap();
        let host_result = join_household::host_transfer(
            &mut tls_stream,
            &key,
            &host,
            &host_uuid,
            &host_key,
            &my_name,
        )
        .await;
        assert!(host_result.is_err());
        drop(tls_stream);
        assert!(matches!(next(&mut ticket).await, Some(Screen::Check(_))));
        assert_eq!(next(&mut ticket).await, Some(Screen::Proven));
        match next(&mut ticket).await {
            Some(Screen::Refused(why)) => assert!(!why.is_empty()),
            other => panic!("expected a refusal on the screen, got {other:?}"),
        }
        assert!(!rikuri_control::owner::exists(
            &StateDir::open(&node.scratch.0).unwrap()
        ));
        // Nothing installed: the daemon is not told to start again.
        let waited =
            tokio::time::timeout(std::time::Duration::from_millis(300), node.desk.joined()).await;
        assert!(waited.is_err(), "joined after a refused transfer");
        node.stop().await;
    }

    /// The screen's next line, or `None` after 15 s: a line that never
    /// comes fails the test rather than hanging it.
    async fn next(ticket: &mut rikuri_control::join_desk::Ticket) -> Option<Screen> {
        tokio::time::timeout(std::time::Duration::from_secs(15), ticket.screen.recv())
            .await
            .ok()
            .flatten()
    }

    /// An install cut part way (here the registry, the last write, cannot be
    /// written) is forgotten at once: no mark, no owner, not the host's CA
    /// left behind, and the screen says why.
    #[tokio::test]
    async fn a_cut_install_is_forgotten_at_once_and_shown_on_the_screen() {
        use rikuri_control::hostname::NodeName;
        use rikuri_control::state::StateDir;
        use rikuri_control::{household, join_household, node_id, owner, tls};

        let host_scratch = super::common::Scratch::new();
        let hb = super::common::boot_only(&host_scratch);
        let host = StateDir::open(&host_scratch.0).unwrap();
        owner::set_password(&host, "correct horse battery", 1_800_000_000).unwrap();
        let host_uuid = node_id::ensure(&host, 1_800_000_000).unwrap();
        let host_key = hb.node_key.public().to_vec();
        drop(hb);

        let node = Node::start().await;
        let dir = StateDir::open(&node.scratch.0).unwrap();
        // The registry's temporary file points into a folder that does not
        // exist: its write fails after the CA and the owner were written.
        std::os::unix::fs::symlink(
            node.scratch.0.join("no-such-folder").join("x"),
            dir.path(&format!("{}.tmp", household::FILE)),
        )
        .unwrap();
        let mut ticket = node.desk.arm().unwrap();
        let code = code_of(&ticket.screen.recv().await.unwrap());
        let mut tls_stream = connect(node.https).await.unwrap();
        let key = host_join(&mut tls_stream, &code).await.unwrap();
        let my_name = NodeName::parse("kitchen").unwrap();
        let host_result = join_household::host_transfer(
            &mut tls_stream,
            &key,
            &host,
            &host_uuid,
            &host_key,
            &my_name,
        )
        .await;
        assert!(host_result.is_err());
        drop(tls_stream);
        assert!(matches!(next(&mut ticket).await, Some(Screen::Check(_))));
        assert_eq!(next(&mut ticket).await, Some(Screen::Proven));
        match next(&mut ticket).await {
            Some(Screen::Refused(why)) => assert!(!why.is_empty()),
            other => panic!("expected a refusal on the screen, got {other:?}"),
        }
        assert!(!dir.exists(join_household::JOINING));
        assert!(!owner::exists(&dir));
        assert_ne!(
            dir.read(tls::CA_CERT).unwrap(),
            host.read(tls::CA_CERT).unwrap()
        );
        node.stop().await;
    }
}
