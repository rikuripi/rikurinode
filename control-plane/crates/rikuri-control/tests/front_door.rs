//! The household's front door, `rikuri.local` (household plan P3, P8): a
//! node admits that name, on its HTTPS and plain ports, only while the
//! loop that hosts it says so; every other node refuses it as a host that
//! is not this node, and its origin is admitted on the same terms.
//! Record: docs/build-records/2026-12-13-household-t4b-election.md

mod common;

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rikuri_control::names::{is_front_door, origin_is_front_door};
    use rustls::{ClientConfig, RootCertStore};
    use rustls_pki_types::{CertificateDer, ServerName};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;
    use tokio::sync::watch;
    use tokio_rustls::TlsConnector;

    use super::common::Node;

    /// One request over TLS to the node, verified as `rikuri.local` under
    /// its CA, with `host` and the extra headers; the status and the body.
    async fn request(node: &Node, line: &str, host: &str, extra: &str) -> (u16, String) {
        request_with(node, line, host, extra, "").await
    }

    async fn request_with(
        node: &Node,
        line: &str,
        host: &str,
        extra: &str,
        body: &str,
    ) -> (u16, String) {
        let mut roots = RootCertStore::empty();
        roots.add(CertificateDer::from(node.ca_der())).unwrap();
        let config = ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let tcp = TcpStream::connect(node.https).await.unwrap();
        let name = ServerName::try_from("rikuri.local").unwrap();
        let mut tls = TlsConnector::from(Arc::new(config))
            .connect(name, tcp)
            .await
            .unwrap();
        let raw =
            format!("{line} HTTP/1.1\r\nHost: {host}\r\n{extra}Connection: close\r\n\r\n{body}");
        tls.write_all(raw.as_bytes()).await.unwrap();
        let mut reply = Vec::new();
        tls.read_to_end(&mut reply).await.ok();
        parse(&reply)
    }

    async fn plain(node: &Node, host: &str) -> u16 {
        let mut tcp = TcpStream::connect(node.plain).await.unwrap();
        let raw = format!("GET / HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
        tcp.write_all(raw.as_bytes()).await.unwrap();
        let mut reply = Vec::new();
        tcp.read_to_end(&mut reply).await.ok();
        parse(&reply).0
    }

    fn parse(reply: &[u8]) -> (u16, String) {
        let text = String::from_utf8_lossy(reply).into_owned();
        let status = text
            .split(' ')
            .nth(1)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        (status, text)
    }

    async fn setup(node: &Node, host: &str) -> u16 {
        request(node, "GET /api/setup", host, "").await.0
    }

    /// A mutation from `origin`: whether the origin check refused it.
    async fn origin_refused(node: &Node, host: &str, origin: &str) -> bool {
        let extra =
            format!("Origin: {origin}\r\nContent-Type: application/json\r\nContent-Length: 2\r\n");
        let (status, body) = request_with(node, "POST /api/claim", host, &extra, "{}").await;
        status == 403 && body.contains("origin is not this node")
    }

    #[test]
    fn the_front_door_is_rikuri_local_and_nothing_like_it() {
        for host in [
            "rikuri.local",
            "RIKURI.local",
            "rikuri.local:443",
            " rikuri.local ",
        ] {
            assert!(is_front_door(host), "{host:?}");
        }
        for host in [
            "rikuri.local.example.com",
            "xrikuri.local",
            "rikuri01.local",
            "rikuri",
            "rikuri.local:",
            "rikuri.local:99999x",
            "",
            "127.0.0.1",
        ] {
            assert!(!is_front_door(host), "{host:?}");
        }
        assert!(origin_is_front_door("https://rikuri.local"));
        assert!(origin_is_front_door("https://rikuri.local:8443"));
        for origin in [
            "http://rikuri.local",
            "https://rikuri.local/",
            "https://rikuri.local/x",
            "https://rikuri.local.evil",
            "null",
            "https://",
        ] {
            assert!(!origin_is_front_door(origin), "{origin:?}");
        }
    }

    #[tokio::test]
    async fn a_node_that_does_not_host_refuses_the_front_door() {
        let node = Node::start().await;
        let own = format!("localhost:{}", node.https.port());
        assert_eq!(setup(&node, &own).await, 200);
        assert_eq!(setup(&node, "rikuri.local").await, 421);
        assert_eq!(plain(&node, "rikuri.local").await, 421);
        // Given a loop that does not host (yet): still refused.
        let (hosting, rx) = watch::channel(false);
        assert!(node.booted.app.open_front_door(rx));
        assert_eq!(setup(&node, "rikuri.local").await, 421);
        assert!(origin_refused(&node, &own, "https://rikuri.local").await);
        drop(hosting);
    }

    #[tokio::test]
    async fn a_misdirected_request_closes_its_connection() {
        // A browser keeps its connection to the node it first reached; after
        // the name moves, the old host's 421 must end that connection, so
        // the page's next try resolves rikuri.local afresh (P3, P8).
        let node = Node::start().await;
        let mut roots = RootCertStore::empty();
        roots.add(CertificateDer::from(node.ca_der())).unwrap();
        let config = ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let tcp = TcpStream::connect(node.https).await.unwrap();
        let name = ServerName::try_from("rikuri.local").unwrap();
        let mut tls = TlsConnector::from(Arc::new(config))
            .connect(name, tcp)
            .await
            .unwrap();
        // Kept alive on our side: no Connection header.
        tls.write_all(b"GET /api/setup HTTP/1.1\r\nHost: rikuri.local\r\n\r\n")
            .await
            .unwrap();
        let mut reply = Vec::new();
        let read = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            tls.read_to_end(&mut reply),
        )
        .await;
        assert!(
            read.is_ok(),
            "the node kept the connection open after a 421"
        );
        let (status, text) = parse(&reply);
        assert_eq!(status, 421, "{text}");
        assert!(
            text.to_ascii_lowercase()
                .contains("\r\nconnection: close\r\n"),
            "{text}"
        );
    }

    #[tokio::test]
    async fn the_host_admits_it_while_it_hosts_and_only_then() {
        let node = Node::start().await;
        let (hosting, rx) = watch::channel(false);
        assert!(node.booted.app.open_front_door(rx));
        // Only once: a second loop cannot take over the flag.
        let (_other, other_rx) = watch::channel(true);
        assert!(!node.booted.app.open_front_door(other_rx));
        assert_eq!(setup(&node, "rikuri.local").await, 421);
        hosting.send_replace(true);
        assert_eq!(setup(&node, "rikuri.local").await, 200);
        assert_eq!(setup(&node, "RIKURI.LOCAL:443").await, 200);
        assert_ne!(plain(&node, "rikuri.local").await, 421);
        assert!(!origin_refused(&node, "rikuri.local", "https://rikuri.local").await);
        // Lookalikes stay refused.
        assert_eq!(setup(&node, "rikuri.local.example.com").await, 421);
        assert!(origin_refused(&node, "rikuri.local", "https://rikuri.local.evil").await);
        // The name moves away: refused again at once.
        hosting.send_replace(false);
        assert_eq!(setup(&node, "rikuri.local").await, 421);
        assert_eq!(plain(&node, "rikuri.local").await, 421);
        // Asked through the node's own name, so the host check passes and
        // the origin check decides.
        let own = format!("localhost:{}", node.https.port());
        assert!(origin_refused(&node, &own, "https://rikuri.local").await);
    }
}
