//! #232 (red-team H4 on PR #226; owner, 2026-12-18): one device on the
//! network cannot use up the HTTPS listener. Both listeners share a cap on
//! open connections, in all and per peer address; a request body must arrive
//! within its deadline; and what was refused is on the owner's page. Through
//! the real TLS listener on loopback, with the node's own router and
//! certificate; peers are told apart by their loopback source address
//! (127.0.0.0/8 is all loopback on Linux).
//! Record: docs/build-records/2026-12-19-conn-cap.md

mod common;

// The tests sit in a `#[cfg(test)]` module so that clippy.toml's
// `allow-unwrap-in-tests` covers their helpers too, with no `#[allow]`.
#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use rikuri_control::{Gate, Limits, api_router, serve_tls};
    use rustls::{ClientConfig, RootCertStore};
    use rustls_pki_types::{CertificateDer, ServerName};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpSocket, TcpStream};
    use tokio_rustls::TlsConnector;

    use super::common::{self, Node, PASSWORD, Req, claim, ok};

    fn from(last: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(127, 0, 0, last))
    }

    /// The node's own API and certificate on a second listener whose gate
    /// has `limits`.
    async fn serve_with(node: &Node, limits: Limits) -> (SocketAddr, Arc<Gate>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let gate = Gate::new(limits);
        tokio::spawn(serve_tls(
            listener,
            node.booted.identity.config.clone(),
            api_router(node.booted.app.clone()),
            Arc::clone(&gate),
            std::future::pending(),
        ));
        (addr, gate)
    }

    /// A TCP connection to `addr` from the loopback address `source`.
    async fn connect_from(source: IpAddr, addr: SocketAddr) -> TcpStream {
        let socket = TcpSocket::new_v4().unwrap();
        socket.bind(SocketAddr::new(source, 0)).unwrap();
        socket.connect(addr).await.unwrap()
    }

    /// Whether the server closes `tcp` within `within`: a read that ends
    /// (EOF or a reset) rather than waits.
    async fn closed_within(tcp: &mut TcpStream, within: Duration) -> bool {
        let mut buf = [0u8; 64];
        matches!(
            tokio::time::timeout(within, tcp.read(&mut buf)).await,
            Ok(Ok(0) | Err(_))
        )
    }

    fn connector(node: &Node) -> TlsConnector {
        let mut roots = RootCertStore::empty();
        roots.add(CertificateDer::from(node.ca_der())).unwrap();
        let config = ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth();
        TlsConnector::from(Arc::new(config))
    }

    /// `GET /api/setup` over TLS from `source`: the status, or why none came.
    async fn setup_from(node: &Node, source: IpAddr, addr: SocketAddr) -> Result<u16, String> {
        let tcp = connect_from(source, addr).await;
        let name = ServerName::try_from("localhost".to_owned()).unwrap();
        let mut tls =
            tokio::time::timeout(Duration::from_secs(5), connector(node).connect(name, tcp))
                .await
                .map_err(|_| "handshake timed out".to_owned())?
                .map_err(|e| e.to_string())?;
        let req = format!(
            "GET /api/setup HTTP/1.1\r\nHost: localhost:{}\r\nConnection: close\r\n\r\n",
            addr.port()
        );
        tls.write_all(req.as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        let mut raw = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(5), tls.read_to_end(&mut raw)).await;
        Ok(common::parse(&raw).status)
    }

    #[tokio::test]
    async fn a_trickled_body_is_cut_off_at_its_deadline() {
        let node = Node::start().await;
        let limits = Limits {
            body: Duration::from_secs(1),
            ..Limits::NODE
        };
        let (addr, gate) = serve_with(&node, limits).await;
        let tcp = connect_from(from(1), addr).await;
        let name = ServerName::try_from("localhost".to_owned()).unwrap();
        let mut tls = connector(&node).connect(name, tcp).await.unwrap();
        // The red-team's request: whole headers, then one byte of 4000.
        let head = format!(
            "POST /api/session HTTP/1.1\r\nHost: localhost:{}\r\nOrigin: https://localhost\r\n\
             Content-Type: application/json\r\nContent-Length: 4000\r\n\r\n{{",
            addr.port()
        );
        tls.write_all(head.as_bytes()).await.unwrap();
        let started = Instant::now();
        let mut raw = Vec::new();
        let ended = tokio::time::timeout(Duration::from_secs(4), tls.read_to_end(&mut raw)).await;
        assert!(
            ended.is_ok(),
            "the connection was still open 4 s after its 1 s body deadline"
        );
        assert!(
            started.elapsed() >= Duration::from_millis(900),
            "cut off before the deadline: {:?}",
            started.elapsed()
        );
        // Its place is free again.
        let freed = async {
            while gate.open() != 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(2), freed)
            .await
            .expect("the connection's place was freed");
        node.stop().await;
    }

    #[tokio::test]
    async fn a_whole_body_within_the_deadline_is_served() {
        let node = Node::start().await;
        let (addr, _gate) = serve_with(&node, Limits::NODE).await;
        let tcp = connect_from(from(1), addr).await;
        let name = ServerName::try_from("localhost".to_owned()).unwrap();
        let mut tls = connector(&node).connect(name, tcp).await.unwrap();
        // A body sent in two parts, the second a moment later: no deadline
        // is near, so the claim route reads it and judges it (unclaimed
        // node, wrong code: 401, not a cut-off).
        let body = r#"{"code":"0000-0000","password":"correct horse battery staple"}"#;
        let (first, second) = body.split_at(10);
        let head = format!(
            "POST /api/claim HTTP/1.1\r\nHost: localhost:{}\r\nOrigin: https://localhost\r\n\
             Content-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{first}",
            addr.port(),
            body.len()
        );
        tls.write_all(head.as_bytes()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        tls.write_all(second.as_bytes()).await.unwrap();
        let mut raw = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(10), tls.read_to_end(&mut raw)).await;
        let reply = common::parse(&raw);
        assert_ne!(reply.status, 0, "no answer");
        assert_ne!(reply.status, 400, "{}", reply.body);
        assert_ne!(reply.status, 413, "{}", reply.body);
        node.stop().await;
    }

    #[tokio::test]
    async fn the_owner_still_answers_while_a_peer_holds_its_cap() {
        let node = Node::start().await;
        let limits = Limits {
            connections: 8,
            per_peer: 3,
            ..Limits::NODE
        };
        let (addr, gate) = serve_with(&node, limits).await;
        // A device holding silent connections, as the red-team's harness did.
        let mut held = Vec::new();
        for _ in 0..3 {
            held.push(connect_from(from(9), addr).await);
        }
        let waited = async {
            while gate.open() != 3 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(2), waited)
            .await
            .expect("the three were admitted");
        // Its next one is closed at once, not held for the handshake's 10 s.
        let mut over = connect_from(from(9), addr).await;
        assert!(
            closed_within(&mut over, Duration::from_secs(2)).await,
            "a connection over the peer's cap stayed open"
        );
        assert_eq!(gate.report().refused, 1);
        // The owner's own device is served meanwhile.
        assert_eq!(setup_from(&node, from(2), addr).await, Ok(200));
        // The held ones are still open: only the one over the cap was closed.
        assert_eq!(gate.open(), 3);
        drop(held);
        node.stop().await;
    }

    #[tokio::test]
    async fn the_total_cap_refuses_every_peer_until_a_place_is_free() {
        let node = Node::start().await;
        let limits = Limits {
            connections: 4,
            per_peer: 2,
            ..Limits::NODE
        };
        let (addr, gate) = serve_with(&node, limits).await;
        let mut held = Vec::new();
        for source in [9, 9, 8, 8] {
            held.push(connect_from(from(source), addr).await);
        }
        let waited = async {
            while gate.open() != 4 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(2), waited)
            .await
            .expect("the four were admitted");
        let mut over = connect_from(from(2), addr).await;
        assert!(
            closed_within(&mut over, Duration::from_secs(2)).await,
            "a connection over the total cap stayed open"
        );
        assert_eq!(gate.report().refused, 1);
        held.pop();
        let freed = async {
            while gate.open() != 3 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(12), freed)
            .await
            .expect("a closed connection frees its place");
        assert_eq!(setup_from(&node, from(2), addr).await, Ok(200));
        node.stop().await;
    }

    #[tokio::test]
    async fn the_owners_page_shows_what_was_refused() {
        let node = Node::start().await;
        let session = claim(&node, PASSWORD).await.session_cookie();
        let hub = ok(&node, Req::get("/api/hub").cookie(&session)).await;
        assert_eq!(hub.status, 200, "{}", hub.body);
        assert_eq!(
            hub.json()["listener"],
            serde_json::json!({"refused": 0, "last_refused_unix": null,
                "accept_failed": 0, "last_accept_failed_unix": null})
        );
        // The node's own listener and its own limits: one peer at 32.
        let mut held = Vec::new();
        for _ in 0..Limits::NODE.per_peer {
            held.push(connect_from(from(9), node.https).await);
        }
        let gate = node.booted.app.gate();
        let waited = async {
            while gate.open() < Limits::NODE.per_peer {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(5), waited)
            .await
            .expect("the peer's connections were admitted");
        let mut over = connect_from(from(9), node.https).await;
        assert!(closed_within(&mut over, Duration::from_secs(2)).await);
        let hub = ok(&node, Req::get("/api/hub").cookie(&session)).await;
        let listener = &hub.json()["listener"];
        assert_eq!(listener["refused"], 1, "{listener}");
        assert!(listener["last_refused_unix"].is_u64(), "{listener}");
        assert_eq!(listener["accept_failed"], 0, "{listener}");
        drop(held);
        node.stop().await;
    }
}
