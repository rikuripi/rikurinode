// The signed heartbeat between nodes (household plan P5, P8): made by one
// node, read by another, and every refusal: another kind, a payload that is
// not exactly {"hosting": <bool>}, and the message layer's own refusals
// passed through (a replay, a removed sender, another recipient).
// Record: docs/build-records/2026-12-13-household-t4b-election.md

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::time::Duration;

    use base64ct::{Base64, Encoding};
    use rikuri_control::election::Beat;
    use rikuri_control::household::{self, Member, Registry, RegistryFile};
    use rikuri_control::message;
    use rikuri_control::node_key::{self, NodeKey};
    use rikuri_control::peer_beat::{BeatError, EVERY, KIND, make, read};
    use rikuri_control::state::StateDir;
    use serde_json::json;

    const A: &str = "11111111-1111-4111-8111-111111111111";
    const B: &str = "22222222-2222-4222-8222-222222222222";
    const C: &str = "33333333-3333-4333-8333-333333333333";
    const NOW: u64 = 1_800_000_000;

    fn dir(name: &str) -> StateDir {
        let d: PathBuf = std::env::temp_dir().join(format!(
            "rikuri-peer-beat-{name}-{}-{}",
            std::process::id(),
            rikuri_control::random::hex(&rikuri_control::random::bytes::<8>().unwrap())
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        StateDir::open(&d).unwrap()
    }

    struct Two {
        a_dir: StateDir,
        a_key: NodeKey,
        b_key: NodeKey,
        c_key: NodeKey,
    }

    impl Two {
        fn new() -> Self {
            let a_dir = dir("a");
            let a_key = node_key::ensure(&a_dir).unwrap().0;
            let b_key = node_key::ensure(&dir("b")).unwrap().0;
            let c_key = node_key::ensure(&dir("c")).unwrap().0;
            Two {
                a_dir,
                a_key,
                b_key,
                c_key,
            }
        }

        /// A's registry; `b_removed` marks B removed.
        fn registry(&self, b_removed: bool) -> Registry {
            let m = |uuid: &str, n: u32, key: &NodeKey, removed: bool| Member {
                uuid: uuid.to_owned(),
                name: format!("node{n}"),
                key: Base64::encode_string(key.public()),
                joined: n,
                removed,
                pending: false,
            };
            let nodes = vec![
                m(A, 1, &self.a_key, false),
                m(B, 2, &self.b_key, b_removed),
                m(C, 3, &self.c_key, false),
            ];
            household::check(RegistryFile { version: 2, nodes }, A, self.a_key.public()).unwrap()
        }

        fn read(&self, envelope: &[u8], now: u64) -> Result<(String, Beat), BeatError> {
            read(&self.a_dir, &self.registry(false), envelope, now)
        }
    }

    #[test]
    fn a_heartbeat_names_its_sender_and_whether_it_hosts() {
        let t = Two::new();
        for hosting in [false, true] {
            let sealed = make(&t.b_key, B, A, NOW, hosting).unwrap();
            let (from, beat) = t.read(&sealed, NOW + 2).unwrap();
            assert_eq!(from, B);
            // Dated by the reader's clock, not the sender's.
            assert_eq!(
                beat,
                Beat {
                    at: NOW + 2,
                    hosting
                }
            );
        }
    }

    #[test]
    fn it_beats_every_30_seconds() {
        assert_eq!(EVERY, Duration::from_secs(30));
        assert_eq!(KIND, "heartbeat");
    }

    fn sealed_as(t: &Two, kind: &str, payload: serde_json::Value) -> Vec<u8> {
        let m = message::new(B, A, NOW, kind, payload).unwrap();
        message::seal(&t.b_key, &m).unwrap()
    }

    #[test]
    fn another_kind_is_refused() {
        let t = Two::new();
        let sealed = sealed_as(&t, "household", json!({"hosting": true}));
        assert!(matches!(t.read(&sealed, NOW), Err(BeatError::WrongKind)));
    }

    #[test]
    fn a_payload_that_is_not_exactly_hosting_is_refused() {
        let t = Two::new();
        for payload in [
            json!({}),
            json!({"hosting": "yes"}),
            json!({"hosting": 1}),
            json!({"hosting": true, "extra": 1}),
            json!([true]),
            json!(null),
        ] {
            let sealed = sealed_as(&t, KIND, payload.clone());
            assert!(
                matches!(t.read(&sealed, NOW), Err(BeatError::BadPayload)),
                "{payload}"
            );
        }
    }

    #[test]
    fn the_message_layers_refusals_pass_through() {
        let t = Two::new();
        let sealed = make(&t.b_key, B, A, NOW, true).unwrap();
        assert!(t.read(&sealed, NOW).is_ok());
        // The same heartbeat again: a replay.
        assert!(matches!(
            t.read(&sealed, NOW),
            Err(BeatError::Refused(message::Refused::Replayed))
        ));
        // From a removed node.
        let sealed = make(&t.b_key, B, A, NOW, true).unwrap();
        assert!(matches!(
            read(&t.a_dir, &t.registry(true), &sealed, NOW),
            Err(BeatError::Refused(message::Refused::RemovedSender))
        ));
        // Meant for another node.
        let sealed = make(&t.b_key, B, C, NOW, true).unwrap();
        assert!(matches!(
            t.read(&sealed, NOW),
            Err(BeatError::Refused(message::Refused::NotForThisNode))
        ));
        // Too old.
        let sealed = make(&t.b_key, B, A, NOW, true).unwrap();
        assert!(matches!(
            t.read(&sealed, NOW + 61),
            Err(BeatError::Refused(message::Refused::TooOld))
        ));
    }
}
