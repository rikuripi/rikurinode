//! The heartbeat between nodes on the wire (household plan P5, P8): a node
//! sends its sealed beat over node-to-node TLS to another node's HTTPS
//! listener, which records it for the election and answers one byte. Every
//! refusal is checked through the real listener over loopback TCP.
//! Record: docs/build-records/2026-12-13-household-t4b-election.md

mod common;

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::sync::Arc;

    use base64ct::{Base64, Encoding};
    use rikuri_control::election::Beat;
    use rikuri_control::household::{self, Member, RegistryFile};
    use rikuri_control::message;
    use rikuri_control::node_key::{self, NodeKey};
    use rikuri_control::peer_link::{self, ACCEPTED, MAX_FRAME, PeerDesk, PeerError, REFUSED};
    use rikuri_control::peer_tls::{self, PEER_ALPN};
    use rikuri_control::state::StateDir;
    use rikuri_control::{api_router, peer_beat, serve_tls, serve_tls_with_peers};
    use rustls_pki_types::ServerName;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio_rustls::TlsConnector;

    use super::common::{Scratch, boot_only};

    const UUIDS: [&str; 4] = [
        "11111111-1111-4111-8111-111111111111",
        "22222222-2222-4222-8222-222222222222",
        "33333333-3333-4333-8333-333333333333",
        "44444444-4444-4444-8444-444444444444",
    ];
    /// Every node's clock in these tests: the beats are dated by it.
    const T: u64 = 2_000_000_000;

    fn at_t() -> Option<u64> {
        Some(T)
    }

    fn no_clock() -> Option<u64> {
        None
    }

    struct Node {
        _scratch: Scratch,
        dir: StateDir,
        point: Vec<u8>,
        desk: Arc<PeerDesk>,
    }

    impl Node {
        /// Another handle on this node's key, for hand-made connections.
        fn key(&self) -> NodeKey {
            node_key::load(&self.dir).unwrap().unwrap()
        }
    }

    /// Four nodes, each with its own state folder holding the same
    /// registry: `flags[i]` is (removed, pending). `registered` says which
    /// folders get the registry at all; `clocks[i]` is each desk's clock.
    fn house_with(
        flags: [(bool, bool); 4],
        registered: [bool; 4],
        clocks: [fn() -> Option<u64>; 4],
    ) -> Vec<Node> {
        let made: Vec<(Scratch, StateDir, NodeKey)> = (0..4)
            .map(|_| {
                let scratch = Scratch::new();
                std::fs::create_dir_all(&scratch.0).unwrap();
                let dir = StateDir::open(&scratch.0).unwrap();
                let key = node_key::ensure(&dir).unwrap().0;
                (scratch, dir, key)
            })
            .collect();
        let nodes: Vec<Member> = made
            .iter()
            .enumerate()
            .map(|(i, (_, _, key))| Member {
                uuid: UUIDS[i].to_owned(),
                name: format!("node{}", i + 1),
                key: Base64::encode_string(key.public()),
                joined: (i + 1) as u32,
                removed: flags[i].0,
                pending: flags[i].1,
            })
            .collect();
        made.into_iter()
            .enumerate()
            .map(|(i, (scratch, dir, key))| {
                if registered[i] {
                    dir.write_json(
                        household::FILE,
                        &RegistryFile {
                            version: 2,
                            nodes: nodes.clone(),
                        },
                    )
                    .unwrap();
                }
                let point = key.public().to_vec();
                let desk = PeerDesk::new(dir.clone(), UUIDS[i], key, clocks[i]);
                Node {
                    _scratch: scratch,
                    dir,
                    point,
                    desk,
                }
            })
            .collect()
    }

    /// Nodes 0, 1 and 2 current, 3 pending.
    fn house() -> Vec<Node> {
        house_with(
            [
                (false, false),
                (false, false),
                (false, false),
                (false, true),
            ],
            [true; 4],
            [at_t; 4],
        )
    }

    /// `node`'s HTTPS listener as the daemon serves it: the pages, and the
    /// node-to-node protocol handed to its desk. The page side is a booted
    /// node's own TLS configuration and router.
    async fn listen(node: &Node) -> (SocketAddr, Scratch) {
        let scratch = Scratch::new();
        let booted = boot_only(&scratch);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(serve_tls_with_peers(
            listener,
            booted.identity.config.clone(),
            api_router(booted.app.clone()),
            node.desk.clone(),
            std::future::pending(),
        ));
        (addr, scratch)
    }

    fn frame(body: &[u8]) -> Vec<u8> {
        let mut out = (body.len() as u32).to_be_bytes().to_vec();
        out.extend_from_slice(body);
        out
    }

    /// A hand-made node-to-node connection as `key`, to a listener pinned
    /// as `point`: writes `bytes`, returns the answer byte (None: closed or
    /// refused before an answer).
    async fn raw(key: &NodeKey, point: &[u8], addr: SocketAddr, bytes: &[u8]) -> Option<u8> {
        let tcp = TcpStream::connect(addr).await.unwrap();
        let config = peer_tls::client_config(key, point).unwrap();
        let name = ServerName::IpAddress(addr.ip().into());
        let mut tls = TlsConnector::from(config).connect(name, tcp).await.ok()?;
        assert_eq!(tls.get_ref().1.alpn_protocol(), Some(PEER_ALPN));
        tls.write_all(bytes).await.ok()?;
        tls.flush().await.ok()?;
        let mut answer = [0u8; 1];
        tls.read_exact(&mut answer).await.ok()?;
        Some(answer[0])
    }

    #[test]
    fn the_constants() {
        assert_eq!(MAX_FRAME, message::MAX_BYTES);
        assert_ne!(ACCEPTED, REFUSED);
    }

    #[tokio::test]
    async fn a_current_nodes_beat_is_accepted_and_dated_by_the_listeners_clock() {
        let h = house();
        let (addr, _s) = listen(&h[0]).await;
        peer_link::send(&h[1].desk, addr, UUIDS[0], true)
            .await
            .unwrap();
        assert_eq!(
            h[0].desk.beats().get(UUIDS[1]),
            Some(&Beat {
                at: T,
                hosting: true
            })
        );
        peer_link::send(&h[2].desk, addr, UUIDS[0], false)
            .await
            .unwrap();
        let beats = h[0].desk.beats();
        assert_eq!(beats.len(), 2);
        assert_eq!(
            beats.get(UUIDS[2]),
            Some(&Beat {
                at: T,
                hosting: false
            })
        );
        // A later beat replaces the earlier one.
        peer_link::send(&h[1].desk, addr, UUIDS[0], false)
            .await
            .unwrap();
        assert!(!h[0].desk.beats().get(UUIDS[1]).unwrap().hosting);
        // The sender recorded nothing: it heard no beat.
        assert!(h[1].desk.beats().is_empty());
    }

    #[tokio::test]
    async fn the_pages_are_unchanged_for_every_other_client() {
        let h = house();
        let (addr, _s) = listen(&h[0]).await;
        let mut config = (*rikuri_control::join_wire::host_client_config()).clone();
        config.alpn_protocols = Vec::new();
        let tcp = TcpStream::connect(addr).await.unwrap();
        let name = ServerName::try_from("rikuri01.local").unwrap();
        let mut tls = TlsConnector::from(Arc::new(config))
            .connect(name, tcp)
            .await
            .unwrap();
        tls.write_all(
            b"GET /api/setup HTTP/1.1\r\nHost: rikuri01.local\r\nConnection: close\r\n\r\n",
        )
        .await
        .unwrap();
        let mut reply = Vec::new();
        tls.read_to_end(&mut reply).await.ok();
        let reply = String::from_utf8_lossy(&reply);
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
        assert!(h[0].desk.beats().is_empty());
    }

    #[tokio::test]
    async fn a_pending_node_or_one_pinned_as_someone_else_is_refused() {
        let h = house();
        let (addr, _s) = listen(&h[0]).await;
        // Node 3 is pending: no peer yet, on either side.
        assert!(
            peer_link::send(&h[3].desk, addr, UUIDS[0], true)
                .await
                .is_err()
        );
        assert!(
            raw(&h[3].key(), &h[0].point, addr, &frame(b"x"))
                .await
                .is_none()
        );
        // Node 1 calling "node 2" at node 0's address: node 0's key is not
        // the one pinned for node 2.
        assert!(matches!(
            peer_link::send(&h[1].desk, addr, UUIDS[2], true).await,
            Err(PeerError::Tls(_))
        ));
        assert!(h[0].desk.beats().is_empty());
    }

    #[tokio::test]
    async fn a_removed_node_is_refused() {
        let h = house_with(
            [
                (false, false),
                (true, false),
                (false, false),
                (false, false),
            ],
            [true; 4],
            [at_t; 4],
        );
        let (addr, _s) = listen(&h[0]).await;
        let beat = peer_beat::make(&h[1].key(), UUIDS[1], UUIDS[0], T, true).unwrap();
        assert!(
            raw(&h[1].key(), &h[0].point, addr, &frame(&beat))
                .await
                .is_none()
        );
        assert!(h[0].desk.beats().is_empty());
        // The control: node 2, current, is heard.
        peer_link::send(&h[2].desk, addr, UUIDS[0], true)
            .await
            .unwrap();
        assert_eq!(h[0].desk.beats().len(), 1);
    }

    #[tokio::test]
    async fn a_beat_passed_on_by_another_node_is_refused() {
        let h = house();
        let (addr, _s) = listen(&h[0]).await;
        // Node 1's genuine beat, carried over node 2's connection.
        let beat = peer_beat::make(&h[1].key(), UUIDS[1], UUIDS[0], T, true).unwrap();
        assert_eq!(
            raw(&h[2].key(), &h[0].point, addr, &frame(&beat)).await,
            Some(REFUSED)
        );
        assert!(h[0].desk.beats().is_empty());
        // Node 2's own beat over its own connection: accepted.
        let own = peer_beat::make(&h[2].key(), UUIDS[2], UUIDS[0], T, true).unwrap();
        assert_eq!(
            raw(&h[2].key(), &h[0].point, addr, &frame(&own)).await,
            Some(ACCEPTED)
        );
        assert_eq!(h[0].desk.beats().len(), 1);
        assert!(h[0].desk.beats().contains_key(UUIDS[2]));
    }

    #[tokio::test]
    async fn a_replayed_beat_is_refused() {
        let h = house();
        let (addr, _s) = listen(&h[0]).await;
        let beat = peer_beat::make(&h[1].key(), UUIDS[1], UUIDS[0], T, true).unwrap();
        let f = frame(&beat);
        assert_eq!(
            raw(&h[1].key(), &h[0].point, addr, &f).await,
            Some(ACCEPTED)
        );
        assert_eq!(raw(&h[1].key(), &h[0].point, addr, &f).await, Some(REFUSED));
    }

    #[tokio::test]
    async fn another_kind_another_recipient_or_garbage_is_refused() {
        let h = house();
        let (addr, _s) = listen(&h[0]).await;
        let key = h[1].key();
        let other = message::new(
            UUIDS[1],
            UUIDS[0],
            T,
            "other",
            serde_json::json!({"hosting": true}),
        )
        .unwrap();
        let other = message::seal(&key, &other).unwrap();
        let to_two = peer_beat::make(&key, UUIDS[1], UUIDS[2], T, true).unwrap();
        for body in [other, to_two, b"not a message".to_vec(), Vec::new()] {
            assert_eq!(
                raw(&key, &h[0].point, addr, &frame(&body)).await,
                Some(REFUSED)
            );
        }
        assert!(h[0].desk.beats().is_empty());
    }

    #[tokio::test]
    async fn an_oversized_frame_is_refused_unread() {
        let h = house();
        let (addr, _s) = listen(&h[0]).await;
        let key = h[1].key();
        // Only the length: the listener answers without waiting for a body.
        let len = ((MAX_FRAME + 1) as u32).to_be_bytes();
        let answer = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            raw(&key, &h[0].point, addr, &len),
        )
        .await
        .expect("the listener waited for the body");
        assert_eq!(answer, Some(REFUSED));
        assert!(h[0].desk.beats().is_empty());
        // A frame of exactly the cap is not refused unread: the listener
        // waits for its body.
        let len = (MAX_FRAME as u32).to_be_bytes();
        let waited = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            raw(&key, &h[0].point, addr, &len),
        )
        .await;
        assert!(waited.is_err(), "answered {waited:?} without the body");
    }

    #[tokio::test]
    async fn a_node_without_a_household_takes_and_sends_no_beat() {
        let h = house_with([(false, false); 4], [false, true, false, true], [at_t; 4]);
        let (addr, _s) = listen(&h[0]).await;
        assert!(
            peer_link::send(&h[1].desk, addr, UUIDS[0], true)
                .await
                .is_err()
        );
        assert!(h[0].desk.beats().is_empty());
        let (addr3, _s3) = listen(&h[3]).await;
        assert!(matches!(
            peer_link::send(&h[2].desk, addr3, UUIDS[3], true).await,
            Err(PeerError::NoHousehold)
        ));
        assert!(h[3].desk.beats().is_empty());
    }

    #[tokio::test]
    async fn an_unreadable_clock_takes_and_sends_no_beat() {
        let h = house_with(
            [(false, false); 4],
            [true; 4],
            [no_clock, at_t, no_clock, at_t],
        );
        let (addr, _s) = listen(&h[0]).await;
        let beat = peer_beat::make(&h[1].key(), UUIDS[1], UUIDS[0], T, true).unwrap();
        assert_eq!(
            raw(&h[1].key(), &h[0].point, addr, &frame(&beat)).await,
            Some(REFUSED)
        );
        assert!(h[0].desk.beats().is_empty());
        let (addr3, _s3) = listen(&h[3]).await;
        assert!(matches!(
            peer_link::send(&h[2].desk, addr3, UUIDS[3], true).await,
            Err(PeerError::Clock)
        ));
        assert!(h[3].desk.beats().is_empty());
    }

    #[tokio::test]
    async fn a_refusal_there_is_an_error_here() {
        // Node 0 cannot read its clock: the handshake succeeds, then it
        // answers that it refused the beat.
        let lone = house_with([(false, false); 4], [true; 4], [no_clock, at_t, at_t, at_t]);
        let (addr, _s) = listen(&lone[0]).await;
        assert!(matches!(
            peer_link::send(&lone[1].desk, addr, UUIDS[0], true).await,
            Err(PeerError::RefusedThere)
        ));
    }

    #[tokio::test]
    async fn a_listener_without_the_heartbeats_refuses_a_peer() {
        let h = house();
        let scratch = Scratch::new();
        let booted = boot_only(&scratch);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(serve_tls(
            listener,
            booted.identity.config.clone(),
            api_router(booted.app.clone()),
            std::future::pending(),
        ));
        assert!(
            peer_link::send(&h[1].desk, addr, UUIDS[0], true)
                .await
                .is_err()
        );
    }
}
