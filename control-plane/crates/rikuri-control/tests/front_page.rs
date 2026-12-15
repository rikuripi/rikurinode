//! The household's front door page (household plan P3): what
//! `GET /api/household` says about each node, from the registry on disk and
//! the heartbeats this node heard, and every refusal, through the real
//! HTTPS entry point.
//! Record: docs/build-records/2026-12-13-household-t4b-election.md

mod common;

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use base64ct::{Base64, Encoding};
    use rikuri_control::election::Beat;
    use rikuri_control::front_page::{HouseholdNode, NodeState, report};
    use rikuri_control::household::{self, Member, RegistryFile};
    use rikuri_control::node_id;
    use rikuri_control::node_key;
    use rikuri_control::peer_link::PeerDesk;
    use rikuri_control::state::StateDir;
    use tokio::sync::watch;

    use super::common::{Node, PASSWORD, Req, Scratch, claim, ok};

    const ME: &str = "11111111-1111-4111-8111-111111111111";
    const B: &str = "22222222-2222-4222-8222-222222222222";
    const C: &str = "33333333-3333-4333-8333-333333333333";
    const D: &str = "44444444-4444-4444-8444-444444444444";
    const E: &str = "55555555-5555-4555-8555-555555555555";
    const NOW: u64 = 2_000_000_000;

    fn member(uuid: &str, name: &str, joined: u32, removed: bool, pending: bool) -> Member {
        Member {
            uuid: uuid.to_owned(),
            name: name.to_owned(),
            key: String::new(),
            joined,
            removed,
            pending,
        }
    }

    fn node(
        name: &str,
        joined: u32,
        state: NodeState,
        heard_ago: Option<u64>,
        hosting: bool,
    ) -> HouseholdNode {
        HouseholdNode {
            name: name.to_owned(),
            joined,
            state,
            heard_ago,
            hosting,
            page: format!("https://{name}.local/"),
        }
    }

    #[test]
    fn each_node_is_said_as_this_node_heard_it_in_join_order() {
        // Listed out of join order on purpose: the page lists by join number.
        let members = vec![
            member(C, "rikuri03", 3, false, false),
            member(ME, "rikuri01", 1, false, false),
            member(E, "rikuri05", 5, true, false),
            member(B, "rikuri02", 2, false, false),
            member(D, "rikuri04", 4, false, true),
            member(
                "66666666-6666-4666-8666-666666666666",
                "rikuri06",
                6,
                false,
                false,
            ),
        ];
        let mut beats = HashMap::new();
        // Heard 89 s ago, saying it hosts: running, hosting.
        beats.insert(
            B.to_owned(),
            Beat {
                at: NOW - 89,
                hosting: true,
            },
        );
        // Heard 90 s ago: silent, and what it said about hosting no longer
        // counts.
        beats.insert(
            C.to_owned(),
            Beat {
                at: NOW - 90,
                hosting: true,
            },
        );
        // A removed node's beat shows nothing.
        beats.insert(
            E.to_owned(),
            Beat {
                at: NOW,
                hosting: false,
            },
        );
        // A pending node's beat does not make it running.
        beats.insert(
            D.to_owned(),
            Beat {
                at: NOW - 1,
                hosting: true,
            },
        );
        let r = report(ME, Some(&members), &beats, false, NOW);
        assert!(r.household);
        assert!(!r.hosting);
        assert_eq!(
            r.nodes,
            vec![
                node("rikuri01", 1, NodeState::Here, None, false),
                node("rikuri02", 2, NodeState::Running, Some(89), true),
                node("rikuri03", 3, NodeState::Silent, Some(90), false),
                node("rikuri04", 4, NodeState::Pending, None, false),
                node("rikuri06", 6, NodeState::Unheard, None, false),
            ]
        );
        // This node's own flag, never a beat about itself.
        let mut about_me = beats.clone();
        about_me.insert(
            ME.to_owned(),
            Beat {
                at: NOW - 500,
                hosting: false,
            },
        );
        let r = report(ME, Some(&members), &about_me, true, NOW);
        assert!(r.hosting);
        assert_eq!(r.nodes[0], node("rikuri01", 1, NodeState::Here, None, true));
        // A beat dated ahead of this clock is running, heard 0 s ago.
        beats.insert(
            B.to_owned(),
            Beat {
                at: NOW + 30,
                hosting: false,
            },
        );
        let r = report(ME, Some(&members), &beats, false, NOW);
        assert_eq!(
            r.nodes[1],
            node("rikuri02", 2, NodeState::Running, Some(0), false)
        );
    }

    #[test]
    fn without_a_household_no_node_is_listed() {
        let r = report(ME, None, &HashMap::new(), true, NOW);
        assert!(!r.household);
        assert!(r.hosting);
        assert!(r.nodes.is_empty());
    }

    /// The claimed node's state folder, its UUID and its node key's public
    /// point, written into a registry of itself (joined 1) and `others`.
    fn household_on(node: &Node, others: &[Member]) -> (StateDir, String) {
        let dir = StateDir::open(&node.scratch.0).unwrap();
        let raw = std::fs::read(node.scratch.0.join(node_id::FILE)).unwrap();
        let file: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        let uuid = file["uuid"].as_str().unwrap().to_owned();
        let key = node_key::ensure(&dir).unwrap().0;
        let mut nodes = vec![Member {
            uuid: uuid.clone(),
            name: "rikuri01".to_owned(),
            key: Base64::encode_string(key.public()),
            joined: 1,
            removed: false,
            pending: false,
        }];
        nodes.extend_from_slice(others);
        dir.write_json(household::FILE, &RegistryFile { version: 2, nodes })
            .unwrap();
        (dir, uuid)
    }

    fn desk(dir: &StateDir, uuid: &str, clock: fn() -> Option<u64>) -> std::sync::Arc<PeerDesk> {
        let key = node_key::ensure(dir).unwrap().0;
        PeerDesk::new(dir.clone(), uuid, key, clock)
    }

    fn no_clock() -> Option<u64> {
        None
    }

    #[tokio::test]
    async fn the_page_is_for_the_owner_and_refused_until_the_household_is_served() {
        let node = Node::start().await;
        let before = ok(&node, Req::get("/api/household")).await;
        assert_eq!(before.status, 401, "{}", before.body);
        let session = claim(&node, PASSWORD).await.session_cookie();
        let anonymous = ok(&node, Req::get("/api/household")).await;
        assert_eq!(anonymous.status, 401, "{}", anonymous.body);
        // Signed in, but the daemon never handed the page its heartbeats.
        let unserved = ok(&node, Req::get("/api/household").cookie(&session)).await;
        assert_eq!(unserved.status, 503, "{}", unserved.body);
        assert_eq!(
            unserved.body,
            r#"{"error":"this node does not serve the household"}"#
        );
        node.stop().await;
    }

    #[tokio::test]
    async fn the_page_reads_the_registry_on_disk_and_this_nodes_flag() {
        let node = Node::start().await;
        let session = claim(&node, PASSWORD).await.session_cookie();
        let dir = StateDir::open(&node.scratch.0).unwrap();
        let raw = std::fs::read(node.scratch.0.join(node_id::FILE)).unwrap();
        let file: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        let uuid = file["uuid"].as_str().unwrap().to_owned();
        assert!(node.booted.app.serve_household(desk(
            &dir,
            &uuid,
            rikuri_control::status::unix_now
        )));
        // Only once: a second desk cannot replace it.
        assert!(!node.booted.app.serve_household(desk(&dir, &uuid, no_clock)));
        // No household yet: said so, nobody listed.
        let alone = ok(&node, Req::get("/api/household").cookie(&session)).await;
        assert_eq!(alone.status, 200, "{}", alone.body);
        assert_eq!(alone.header("cache-control"), Some("no-store"));
        assert_eq!(
            alone.json(),
            serde_json::json!({"household": false, "hosting": false, "nodes": []})
        );
        // A household of two, the other node never heard; this node hosts.
        let other = Scratch::new();
        std::fs::create_dir_all(&other.0).unwrap();
        let other_key = node_key::ensure(&StateDir::open(&other.0).unwrap())
            .unwrap()
            .0;
        let mut b = member(B, "rikuri02", 2, false, false);
        b.key = Base64::encode_string(other_key.public());
        household_on(&node, &[b]);
        let (hosting, rx) = watch::channel(true);
        assert!(node.booted.app.open_front_door(rx));
        let two = ok(&node, Req::get("/api/household").cookie(&session)).await;
        assert_eq!(two.status, 200, "{}", two.body);
        assert_eq!(
            two.json(),
            serde_json::json!({
                "household": true,
                "hosting": true,
                "nodes": [
                    {"name": "rikuri01", "joined": 1, "state": "here", "heard_ago": null,
                     "hosting": true, "page": "https://rikuri01.local/"},
                    {"name": "rikuri02", "joined": 2, "state": "unheard", "heard_ago": null,
                     "hosting": false, "page": "https://rikuri02.local/"},
                ]
            })
        );
        // The name moves away: the page says so at once.
        hosting.send_replace(false);
        let moved = ok(&node, Req::get("/api/household").cookie(&session)).await;
        assert_eq!(moved.json()["hosting"], false);
        assert_eq!(moved.json()["nodes"][0]["hosting"], false);
        // A damaged registry is refused, never read as a household of one.
        std::fs::write(node.scratch.0.join(household::FILE), b"{not json").unwrap();
        let damaged = ok(&node, Req::get("/api/household").cookie(&session)).await;
        assert_eq!(damaged.status, 500, "{}", damaged.body);
        node.stop().await;
    }

    #[tokio::test]
    async fn an_unreadable_clock_refuses_the_page() {
        let node = Node::start().await;
        let session = claim(&node, PASSWORD).await.session_cookie();
        let (dir, uuid) = household_on(&node, &[]);
        assert!(node.booted.app.serve_household(desk(&dir, &uuid, no_clock)));
        let refused = ok(&node, Req::get("/api/household").cookie(&session)).await;
        assert_eq!(refused.status, 503, "{}", refused.body);
        assert_eq!(
            refused.body,
            r#"{"error":"the node's clock cannot be read"}"#
        );
        node.stop().await;
    }
}
