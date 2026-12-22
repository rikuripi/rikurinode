//! What tasks 1 and 2 left, removed (household-https-plan.md §11 R9, rework
//! task W3; §11.11 question 17 (a), owner, 2026-12-18): the server
//! certificate no longer names `rikuri.local`, and the node makes, reads and
//! guards no node key, so a missing or damaged one changes nothing served.
//! Through the real boot, the real HTTPS and plain listeners and the real
//! claim screen loop.
//! Record: docs/build-records/2026-12-22-w3-node-key-out.md

mod common;

// The tests sit in a `#[cfg(test)]` module so that clippy.toml's
// `allow-unwrap-in-tests` covers their helpers too, with no `#[allow]`.
#[cfg(test)]
mod tests {
    use rikuri_control::console::{ClaimLoop, Fingerprint, render};
    use rikuri_control::state::StateDir;
    use rikuri_control::tls;

    use super::common::{Node, Req, Scratch, boot_only, handshake_as, ok, plain};

    /// The name tasks 1 and 4 put in every certificate and answered.
    const GONE: &str = "rikuri.local";
    /// The files an earlier build wrote for the node key and the household
    /// (`node_key.rs`, `household.rs`, `key_lost.rs`, gone with W3), by name.
    const NODE_KEY: &str = "node-key.der";
    const REGISTRY: &str = "household.json";
    const KEY_LOST_MARK: &str = "node-key-lost";
    const LEAVING: &str = "leaving-household";

    fn clock() -> Option<u64> {
        Some(1_800_000_000)
    }

    fn no_drill() -> Result<(), String> {
        Err("not in this test".to_owned())
    }

    fn contains(haystack: &[u8], needle: &[u8]) -> bool {
        haystack.windows(needle.len()).any(|w| w == needle)
    }

    /// The certificate the node serves, read from the DER of a real
    /// handshake: no `rikuri.local` anywhere in it, a handshake as
    /// `rikuri.local` fails, and the node's own name still verifies.
    #[tokio::test]
    async fn the_served_certificate_does_not_name_rikuri_local() {
        let node = Node::start().await;
        let der = handshake_as(&node, "rikuri01.local").await.unwrap();
        assert!(!der.is_empty());
        assert!(!contains(&der, GONE.as_bytes()), "the DER names {GONE}");
        let refused = handshake_as(&node, GONE).await;
        assert!(refused.is_err(), "a handshake as {GONE}: {refused:?}");
        assert!(
            !node
                .booted
                .identity
                .server_meta
                .names
                .contains(&GONE.to_owned()),
            "{:?}",
            node.booted.identity.server_meta
        );
        handshake_as(&node, "localhost").await.unwrap();
        node.stop().await;
    }

    /// A node made by an earlier build: its server certificate's record
    /// names `rikuri.local`. The next boot issues a new one without it,
    /// under the same CA, so no device installs anything again.
    #[tokio::test]
    async fn a_certificate_from_an_earlier_build_is_reissued_without_rikuri_local() {
        let scratch = Scratch::new();
        let first = boot_only(&scratch);
        let ca = first.identity.ca_der.clone();
        drop(first);
        let dir = StateDir::open(&scratch.0).unwrap();
        let mut meta: serde_json::Value = dir.read_json(tls::SERVER_META).unwrap().unwrap();
        let names = meta["names"].as_array_mut().unwrap();
        names.retain(|n| n != GONE);
        names.push(serde_json::Value::String(GONE.to_owned()));
        dir.write_json(tls::SERVER_META, &meta).unwrap();

        let node = Node::start_over(scratch).await;
        assert!(node.booted.identity.server_issued, "a new certificate");
        assert!(!node.booted.identity.ca_created);
        assert_eq!(node.ca_der(), ca, "the same CA");
        let der = handshake_as(&node, "rikuri01.local").await.unwrap();
        assert!(!contains(&der, GONE.as_bytes()), "the DER names {GONE}");
        let scratch = node.stop().await;
        let dir = StateDir::open(&scratch.0).unwrap();
        let meta: serde_json::Value = dir.read_json(tls::SERVER_META).unwrap().unwrap();
        assert!(
            !meta["names"]
                .as_array()
                .unwrap()
                .contains(&serde_json::Value::String(GONE.to_owned())),
            "{meta}"
        );
    }

    /// A first start makes no node key.
    #[test]
    fn a_first_start_makes_no_node_key() {
        let scratch = Scratch::new();
        drop(boot_only(&scratch));
        let dir = StateDir::open(&scratch.0).unwrap();
        assert!(!dir.exists(NODE_KEY));
    }

    /// The case that stopped an earlier build's node: a household registry
    /// beside a node key that is missing, damaged, or marked lost. The node
    /// boots as usual, serves its pages on HTTPS and its redirect on the
    /// plain port (never the lost-key `503`), its screen shows the usual
    /// screen, and the earlier build's files are left as they were (for a
    /// rollback to that build).
    #[tokio::test]
    async fn a_missing_or_damaged_node_key_changes_nothing_served() {
        for (case, key) in [
            ("missing", None),
            ("damaged", Some(&b"not a key"[..])),
            ("empty", Some(&b""[..])),
        ] {
            let node = Node::start().await;
            let scratch = node.stop().await;
            let dir = StateDir::open(&scratch.0).unwrap();
            dir.write(REGISTRY, b"{}").unwrap();
            dir.remove(NODE_KEY).unwrap();
            if let Some(key) = key {
                dir.write(NODE_KEY, key).unwrap();
            }
            dir.write(KEY_LOST_MARK, b"node-key.der is missing\n")
                .unwrap();

            let node = Node::start_over(scratch).await;
            let setup = ok(&node, Req::get("/api/setup")).await;
            assert_eq!(setup.status, 200, "{case}: {}", setup.body);
            assert!(setup.json()["claimed"].is_boolean(), "{case}");
            let redirect = plain(&node, Req::get("/")).await;
            assert_ne!(redirect.status, 503, "{case}: {}", redirect.body);
            assert_eq!(redirect.header("x-rikuri-node-key"), None, "{case}");

            let dir = StateDir::open(&node.scratch.0).unwrap();
            let screen = ClaimLoop::new(dir.clone(), clock, no_drill);
            let text = render(None, &Fingerprint::NotYet, screen.shown());
            assert!(!text.contains("household key"), "{case}: {text}");
            assert!(!text.contains("LEAVE"), "{case}: {text}");
            assert!(text.contains("Press Enter"), "{case}: {text}");

            assert_eq!(
                dir.read(NODE_KEY).unwrap().as_deref(),
                key,
                "{case}: the key file was changed"
            );
            assert_eq!(dir.read(REGISTRY).unwrap().as_deref(), Some(&b"{}"[..]));
            node.stop().await;
        }
    }

    /// A `LEAVE` an earlier build began at the screen and a power cut ended
    /// (its mark still there): the next boot finishes it, and the node
    /// starts over as a new, unclaimed node with a new CA.
    #[test]
    fn a_leave_cut_short_by_an_earlier_build_is_finished_at_the_next_boot() {
        let scratch = Scratch::new();
        let old_ca = boot_only(&scratch).identity.ca_der.clone();
        let again = boot_only(&scratch);
        assert!(again.armed.is_none(), "a second start arms no code");
        drop(again);
        let dir = StateDir::open(&scratch.0).unwrap();
        dir.write(LEAVING, b"").unwrap();
        let fresh = boot_only(&scratch);
        assert!(fresh.armed.is_some(), "starts over as a new node");
        assert!(fresh.identity.ca_created, "a new CA");
        assert_ne!(fresh.identity.ca_der, old_ca);
        assert!(!dir.exists(LEAVING), "the mark is gone");
    }
}
