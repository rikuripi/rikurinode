//! A second node is not offered in Stage 1 (owner's scope direction,
//! 2026-12-17; household-https-plan.md §11 R9, rework tasks W1 and W2):
//! every entry point the join and the election had refuses and says so, and
//! nothing changes. Through the real HTTPS listener and the real claim
//! screen loop.
//! Record: docs/build-records/2026-12-18-w1w2-switch-off.md

mod common;

// The tests sit in a `#[cfg(test)]` module so that clippy.toml's
// `allow-unwrap-in-tests` covers their helpers too, with no `#[allow]`.
#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::mpsc;

    use rikuri_control::console::{ClaimLoop, Fingerprint, Input, Next, render};
    use rikuri_control::state::StateDir;
    use rustls::{ClientConfig, RootCertStore};
    use rustls_pki_types::{CertificateDer, ServerName};
    use serde_json::json;
    use tokio::net::TcpStream;
    use tokio_rustls::TlsConnector;

    use super::common::{Node, Req, Scratch, boot_only, ok};

    /// The words every refusal carries, as the owner's direction asks.
    const NOT_OFFERED: &str = "Adding a second node is not offered in this version of Rikuri.";

    fn clock() -> Option<u64> {
        Some(1_800_000_000)
    }

    fn no_drill() -> Result<(), String> {
        Err("not in this test".to_owned())
    }

    /// Every API route the join and the household page had (W1, W2), to
    /// anyone: a refusal naming it as not offered, never a sign-in prompt.
    #[tokio::test]
    async fn the_join_and_household_api_refuse_as_not_offered() {
        let node = Node::start().await;
        for req in [
            Req::post(
                "/api/household/join",
                json!({"address": "192.168.1.9", "code": "12345678"}),
            ),
            Req::get("/api/household/join"),
            Req::post("/api/household/join/answer", json!({"same": true})),
            Req::get("/api/household"),
        ] {
            let what = format!("{} {}", req.method, req.path);
            let reply = ok(&node, req).await;
            assert_eq!(reply.status, 404, "{what}: {}", reply.body);
            assert_eq!(reply.json()["error"], NOT_OFFERED, "{what}: {}", reply.body);
        }
        node.stop().await;
    }

    /// The "Add a node" and household pages (W1, W2): a refusal in words,
    /// not the setup app.
    #[tokio::test]
    async fn the_add_node_and_household_pages_refuse_as_not_offered() {
        let node = Node::start().await;
        for path in ["/add-node", "/household"] {
            let reply = ok(&node, Req::get(path)).await;
            assert_eq!(reply.status, 404, "{path}: {}", reply.body);
            assert!(reply.body.contains(NOT_OFFERED), "{path}: {}", reply.body);
            assert!(!reply.body.contains("<script"), "{path}: {}", reply.body);
        }
        node.stop().await;
    }

    /// A TLS handshake offering only `alpn`, trusting the node's CA.
    async fn handshake_offering(node: &Node, alpn: &[u8]) -> Result<Option<Vec<u8>>, String> {
        let mut roots = RootCertStore::empty();
        roots.add(CertificateDer::from(node.ca_der())).unwrap();
        let mut config = ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth();
        config.alpn_protocols = vec![alpn.to_vec()];
        let connector = TlsConnector::from(Arc::new(config));
        let tcp = TcpStream::connect(node.https).await.unwrap();
        let name = ServerName::try_from("localhost".to_owned()).unwrap();
        let tls = connector
            .connect(name, tcp)
            .await
            .map_err(|e| e.to_string())?;
        Ok(tls.get_ref().1.alpn_protocol().map(<[u8]>::to_vec))
    }

    /// The join's and the heartbeats' protocols on the HTTPS port (W1, W2):
    /// refused at the handshake, as any protocol the node does not speak;
    /// HTTP/1.1 still answers.
    #[tokio::test]
    async fn the_join_and_peer_protocols_are_refused_at_the_handshake() {
        let node = Node::start().await;
        for alpn in [&b"rikuri-join/1"[..], &b"rikuri-peer-v1"[..]] {
            let shown = String::from_utf8_lossy(alpn).into_owned();
            let refused = handshake_offering(&node, alpn).await;
            let Err(why) = refused else {
                panic!("{shown} was accepted: {refused:?}");
            };
            assert!(why.contains("NoApplicationProtocol"), "{shown}: {why}");
        }
        assert_eq!(
            handshake_offering(&node, b"http/1.1").await.unwrap(),
            Some(b"http/1.1".to_vec())
        );
        node.stop().await;
    }

    /// The screen (W1): no JOIN offer on a node waiting to be claimed, and
    /// typing JOIN says a second node is not offered and arms nothing.
    #[test]
    fn the_screen_offers_no_join_and_refuses_it_in_words() {
        let scratch = Scratch::new();
        let _booted = boot_only(&scratch);
        let dir = StateDir::open(&scratch.0).unwrap();
        let before: Vec<_> = std::fs::read_dir(&scratch.0)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        let (tx, _rx) = mpsc::channel();
        let mut screen = ClaimLoop::new(dir, tx, clock, no_drill);
        let first = render(None, &Fingerprint::NotYet, screen.shown());
        assert!(!first.contains("JOIN"), "{first}");
        assert!(!first.contains("household"), "{first}");
        for typed in ["JOIN\n", " join \n"] {
            assert_eq!(screen.step(Input::Line(typed.to_owned())), Next::Draw);
            let text = render(None, &Fingerprint::NotYet, screen.shown());
            assert!(text.contains(NOT_OFFERED), "{typed:?}: {text}");
        }
        let mut after: Vec<_> = std::fs::read_dir(&scratch.0)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        let mut before = before;
        before.sort();
        after.sort();
        assert_eq!(before, after, "typing JOIN changed the state folder");
        // Enter goes back to the screen it showed.
        screen.step(Input::Line("\n".to_owned()));
        let back = render(None, &Fingerprint::NotYet, screen.shown());
        assert!(!back.contains(NOT_OFFERED), "{back}");
    }
}
