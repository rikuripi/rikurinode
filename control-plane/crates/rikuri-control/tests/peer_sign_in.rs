//! No node opens an owner session on another node on a peer's word (owner,
//! 2026-12-15, after verifier I1 at ecb6d5f): each node asks for the
//! owner's password itself. A current node of the household, with its own
//! key, claiming to host `rikuri.local` and joined first, sends a
//! ticket-shaped sealed message to another node's real HTTPS entry point
//! on every sign-in path: none of them opens a session.
//! Record: docs/build-records/2026-12-13-household-t4b-election.md

mod common;

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use base64ct::{Base64, Base64UrlUnpadded, Encoding};
    use rikuri_control::household::{self, Member, RegistryFile};
    use rikuri_control::message;
    use rikuri_control::node_id;
    use rikuri_control::node_key::{self, NodeKey};
    use rikuri_control::peer_link::{self, PeerDesk};
    use rikuri_control::state::StateDir;
    use rikuri_control::status::unix_now;
    use rikuri_control::{api_router, serve_tls_with_peers};
    use tokio::net::TcpListener;

    use super::common::{Node, PASSWORD, Req, claim, ok};

    struct Claimed {
        node: Node,
        dir: StateDir,
        uuid: String,
        key: NodeKey,
    }

    async fn claimed(node: Node) -> Claimed {
        let reply = claim(&node, PASSWORD).await;
        assert_eq!(reply.status, 201, "{}", reply.body);
        let dir = StateDir::open(&node.scratch.0).unwrap();
        let raw = std::fs::read(node.scratch.0.join(node_id::FILE)).unwrap();
        let file: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        let uuid = file["uuid"].as_str().unwrap().to_owned();
        let key = node_key::ensure(&dir).unwrap().0;
        Claimed {
            node,
            dir,
            uuid,
            key,
        }
    }

    fn member(c: &Claimed, name: &str, joined: u32) -> Member {
        Member {
            uuid: c.uuid.clone(),
            name: name.to_owned(),
            key: Base64::encode_string(c.key.public()),
            joined,
            removed: false,
            pending: false,
        }
    }

    #[tokio::test]
    async fn a_peer_signed_ticket_opens_no_session_on_any_sign_in_path() {
        // c joined first and claims to host; b is the node it targets.
        let c = claimed(Node::start().await).await;
        let b = claimed(Node::start().await).await;
        let nodes = vec![member(&c, "rikuri01", 1), member(&b, "rikuri02", 2)];
        for n in [&b, &c] {
            n.dir
                .write_json(
                    household::FILE,
                    &RegistryFile {
                        version: 2,
                        nodes: nodes.clone(),
                    },
                )
                .unwrap();
        }
        let b_key = node_key::ensure(&b.dir).unwrap().0;
        let b_desk = PeerDesk::new(b.dir.clone(), &b.uuid, b_key, unix_now);
        assert!(b.node.booted.app.serve_household(Arc::clone(&b_desk)));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at_b = listener.local_addr().unwrap();
        tokio::spawn(serve_tls_with_peers(
            listener,
            b.node.booted.identity.config.clone(),
            api_router(b.node.booted.app.clone()),
            Arc::clone(&b_desk),
            std::future::pending(),
        ));
        // b accepts c's signed heartbeat saying it hosts `rikuri.local`.
        let c_key = node_key::ensure(&c.dir).unwrap().0;
        let c_desk = PeerDesk::new(c.dir.clone(), &c.uuid, c_key, unix_now);
        peer_link::send(&c_desk, at_b, &b.uuid, true).await.unwrap();
        assert!(b_desk.beats().get(&c.uuid).is_some_and(|beat| beat.hosting));
        // A sealed message of the removed ticket kind, signed with c's key,
        // naming b, fresh: the strongest word a peer can give.
        let now = unix_now().unwrap();
        let m = message::new(
            &c.uuid,
            &b.uuid,
            now,
            "sign-in-ticket",
            serde_json::json!({}),
        )
        .unwrap();
        let ticket = Base64UrlUnpadded::encode_string(&message::seal(&c.key, &m).unwrap());
        let body = serde_json::json!({ "ticket": ticket });
        // The ticket exchange route does not exist: the router has no such
        // path, so it answers a bare 404 before any check runs.
        let exchange = ok(&b.node, Req::post("/api/session/ticket", body.clone())).await;
        assert_eq!(exchange.status, 404, "{}", exchange.body);
        assert!(exchange.body.is_empty(), "{}", exchange.body);
        assert!(exchange.header("set-cookie").is_none());
        // Nor does any other sign-in path take it.
        for path in ["/api/session", "/api/household/ticket", "/api/household"] {
            let reply = ok(&b.node, Req::post(path, body.clone())).await;
            assert!(
                reply.status >= 400,
                "{path}: {} {}",
                reply.status,
                reply.body
            );
            assert!(reply.header("set-cookie").is_none(), "{path}");
        }
        b.node.stop().await;
        c.node.stop().await;
    }

    /// No page lands a ticket: `/ticket` is no page of the node.
    #[tokio::test]
    async fn there_is_no_ticket_page() {
        let node = Node::start().await;
        let page = ok(&node, Req::get("/ticket")).await;
        assert_eq!(page.status, 404, "{}", page.body);
        node.stop().await;
    }
}
