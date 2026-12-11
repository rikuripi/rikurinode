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
    use rikuri_control::join_desk::{JoinDesk, Screen};
    use rikuri_control::join_link::{self, LinkError};
    use rikuri_control::join_wire::{self, JOIN_ALPN};
    use rikuri_control::{api_router, join_allowed, serve_tls};
    use rustls_pki_types::ServerName;
    use tokio::net::{TcpListener, TcpStream};
    use tokio_rustls::TlsConnector;
    use tokio_rustls::client::TlsStream;

    use super::common::{Node, Req, https};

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
}
