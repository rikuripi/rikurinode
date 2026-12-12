//! The node with its node key lost or damaged (task 2's flagged concern 2,
//! closed before task 3 writes a household registry): the plain listener
//! says so and nothing else, the screen is told, the boot reports it as its
//! own case, and the daemon waits for a whole key, then boots.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

mod common;

// The tests sit in a `#[cfg(test)]` module so that clippy.toml's
// `allow-unwrap-in-tests` covers their helpers too, with no `#[allow]`.
#[cfg(test)]
mod tests {
    use std::time::Duration;

    use rikuri_control::boot;
    use rikuri_control::key_lost;
    use rikuri_control::node_key;
    use rikuri_control::state::StateDir;
    use rikuri_control::status::Started;
    use tokio::net::TcpListener;

    use super::common::{Req, Scratch, boot_only, config, plain_to};

    /// A folder whose node has booted, holds a household registry, and
    /// lost its node key; with the key's bytes, to put back.
    fn lost_folder() -> (Scratch, StateDir, Vec<u8>) {
        let scratch = Scratch::new();
        drop(boot_only(&scratch));
        let dir = StateDir::open(&scratch.0).unwrap();
        let der = dir.read(node_key::FILE).unwrap().unwrap();
        dir.write(rikuri_control::household::FILE, b"{}").unwrap();
        assert!(dir.remove(node_key::FILE).unwrap());
        (scratch, dir, der)
    }

    /// A folder whose node has booted, joined a household (a registry), and
    /// whose node key is damaged. The registry was added with the owner's
    /// answer 2a (2026-12-11, taken as recommended): with no registry, the
    /// boot now makes a new key for a damaged one.
    fn damaged_folder() -> (Scratch, StateDir, Vec<u8>) {
        let scratch = Scratch::new();
        drop(boot_only(&scratch));
        let dir = StateDir::open(&scratch.0).unwrap();
        let der = dir.read(node_key::FILE).unwrap().unwrap();
        dir.write(rikuri_control::household::FILE, b"{}").unwrap();
        dir.write(node_key::FILE, b"not a key").unwrap();
        (scratch, dir, der)
    }

    /// The names left in the folder, `.lock` files aside.
    fn left_in(dir: &StateDir) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir.root())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| !n.ends_with(".lock"))
            .collect();
        names.sort();
        names
    }

    fn boot_here(scratch: &Scratch) -> Result<boot::Booted, boot::BootError> {
        boot::boot(
            &config(
                scratch,
                "127.0.0.1:0".parse().unwrap(),
                None,
                &["rikuri01.local"],
            ),
            Started::now(),
            None,
        )
    }

    // ---- the owner's answer 2a: a damaged key and no household -----------

    #[test]
    fn a_damaged_key_with_no_registry_is_no_problem_and_the_boot_makes_a_new_one() {
        let scratch = Scratch::new();
        let first = boot_only(&scratch);
        let dir = StateDir::open(&scratch.0).unwrap();
        dir.write(rikuri_control::owner::FILE, b"{}").unwrap();
        dir.write(node_key::FILE, b"not a key").unwrap();
        assert_eq!(key_lost::problem(&dir).unwrap(), None);
        let booted = boot_here(&scratch).expect("the boot makes a new key");
        assert!(booted.node_key_made);
        assert_ne!(booted.node_key.public(), first.node_key.public());
        assert!(!booted.identity.ca_created, "only the key is new");
        assert_eq!(booted.node.instance_id, first.node.instance_id);
        assert!(dir.exists(rikuri_control::owner::FILE), "the owner is kept");
        assert_eq!(
            node_key::load(&dir).unwrap().unwrap().public(),
            booted.node_key.public()
        );
    }

    // ---- the owner's answer 1a: LEAVE at the screen ----------------------

    #[test]
    fn leave_forgets_everything_and_the_next_boot_is_a_new_unclaimed_node() {
        for (scratch, dir, _) in [lost_folder(), damaged_folder()] {
            dir.write(rikuri_control::owner::FILE, b"{}").unwrap();
            dir.write(key_lost::MARK, b"was lost\n").unwrap();
            let old_ca = dir.read(rikuri_control::tls::CA_CERT).unwrap().unwrap();
            let old_node = dir.read("node.json").unwrap().unwrap();
            key_lost::leave(&dir).unwrap();
            assert_eq!(left_in(&dir), Vec::<String>::new());
            assert_eq!(key_lost::problem(&dir).unwrap(), None);
            let booted = boot_here(&scratch).expect("a new node boots");
            assert!(booted.identity.ca_created, "a new CA");
            assert_ne!(
                dir.read(rikuri_control::tls::CA_CERT).unwrap().unwrap(),
                old_ca
            );
            assert!(booted.node_key_made, "a new node key");
            assert!(booted.armed.is_some(), "unclaimed: a claim code is armed");
            assert!(!dir.exists(rikuri_control::owner::FILE));
            assert!(!dir.exists(rikuri_control::household::FILE));
            assert_ne!(dir.read("node.json").unwrap().unwrap(), old_node);
        }
    }

    #[test]
    fn leave_is_refused_while_the_node_key_is_whole() {
        let scratch = Scratch::new();
        drop(boot_only(&scratch));
        let dir = StateDir::open(&scratch.0).unwrap();
        dir.write(rikuri_control::household::FILE, b"{}").unwrap();
        let before = left_in(&dir);
        let err = key_lost::leave(&dir).unwrap_err();
        assert!(matches!(err, key_lost::LeaveError::KeyWhole), "{err}");
        assert!(err.to_string().contains("whole"), "{err}");
        assert_eq!(left_in(&dir), before, "nothing forgotten");
        assert!(boot_here(&scratch).is_ok());
    }

    #[test]
    fn a_leave_cut_short_is_seen_and_the_next_boot_finishes_it() {
        let (scratch, dir, _) = lost_folder();
        // As if the power went after the mark and two files.
        dir.write(key_lost::LEAVING, b"").unwrap();
        assert!(dir.remove(rikuri_control::tls::CA_KEY).unwrap());
        assert!(dir.remove(rikuri_control::household::FILE).unwrap());
        let said = key_lost::problem(&dir).unwrap().expect("not whole yet");
        assert!(said.contains("cut short"), "{said}");
        assert!(said.contains("LEAVE"), "{said}");
        let booted = boot_here(&scratch).expect("the boot finishes the leave");
        assert!(booted.identity.ca_created);
        assert!(booted.armed.is_some());
        assert!(!dir.exists(key_lost::LEAVING));
        // With no leave begun, finishing one forgets nothing.
        let before = left_in(&dir);
        assert!(!key_lost::finish_leave(&dir).unwrap());
        assert_eq!(left_in(&dir), before);
    }

    #[test]
    fn a_leave_that_fails_leaves_the_node_waiting() {
        // Strengthened after green: hand mutants 85b (the marker never
        // written) and 85d (the marker removed with the other files)
        // survived. A file named before the marker and one after it: the
        // marker must stay in both cases, so the next LEAVE or boot finishes.
        for in_the_way in ["a-in-the-way", "zz-in-the-way"] {
            let (scratch, dir, _) = lost_folder();
            std::fs::create_dir(scratch.0.join(in_the_way)).unwrap();
            let err = key_lost::leave(&dir).unwrap_err();
            assert!(err.to_string().contains(in_the_way), "{err}");
            assert!(
                dir.exists(key_lost::LEAVING),
                "{in_the_way}: the mark stays"
            );
            let said = key_lost::problem(&dir).unwrap().expect("not whole");
            assert!(said.contains("cut short"), "{said}");
            assert!(
                boot_here(&scratch).is_err(),
                "no boot over a half-left folder"
            );
        }
    }

    // Added after green, for the name order in `forget`: a failure stops at
    // the same file every time (the first in name order), whatever order
    // the folder lists them in.
    #[test]
    fn a_failed_leave_stops_at_the_first_file_in_name_order() {
        for _ in 0..5 {
            let (scratch, dir, _) = lost_folder();
            dir.write("a-before", b"").unwrap();
            for name in ["m-two", "b-one", "y-three"] {
                std::fs::create_dir(scratch.0.join(name)).unwrap();
            }
            let err = key_lost::leave(&dir).unwrap_err().to_string();
            assert!(err.contains("b-one"), "{err}");
            // A file named before it is gone; one named after it stays.
            assert!(!dir.exists("a-before"));
            assert!(dir.exists(rikuri_control::tls::CA_CERT));
        }
    }

    // Added after green: hand mutant 85c (the `.lock` files removed too)
    // survived. A lock file another process holds must stay: removing it lets
    // a second holder lock a new file of the same name.
    #[test]
    fn a_leave_keeps_the_lock_files() {
        let (_scratch, dir, _) = lost_folder();
        dir.write("other.lock", b"").unwrap();
        key_lost::leave(&dir).unwrap();
        assert_eq!(left_in(&dir), Vec::<String>::new());
        for lock in ["other.lock", "node-key.lock", "leave.lock"] {
            assert!(dir.root().join(lock).exists(), "{lock} kept");
        }
    }

    #[tokio::test]
    async fn the_waiting_daemon_starts_over_once_the_screen_has_left() {
        let (_scratch, dir, _) = lost_folder();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let waiting = tokio::spawn(key_lost::serve_until_whole(
            dir.clone(),
            Some(listener),
            Duration::from_millis(50),
            std::future::pending(),
        ));
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!waiting.is_finished());
        key_lost::leave(&dir).unwrap();
        let waited = tokio::time::timeout(Duration::from_secs(5), waiting)
            .await
            .expect("the wait ends")
            .unwrap()
            .unwrap();
        assert_eq!(
            waited,
            key_lost::Waited::Left,
            "told apart from a key put back"
        );
        assert!(TcpListener::bind(addr).await.is_ok());
    }

    // Added after hand mutant 85p survived: a registry taken away by hand
    // (the key still missing, the node record there) is not a leave.
    #[tokio::test]
    async fn a_registry_taken_away_is_not_taken_for_a_leave() {
        let (_scratch, dir, _) = lost_folder();
        let waiting = tokio::spawn(key_lost::serve_until_whole(
            dir.clone(),
            None,
            Duration::from_millis(50),
            std::future::pending(),
        ));
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(dir.remove(rikuri_control::household::FILE).unwrap());
        let waited = tokio::time::timeout(Duration::from_secs(5), waiting)
            .await
            .expect("the wait ends")
            .unwrap()
            .unwrap();
        assert_eq!(waited, key_lost::Waited::Whole);
    }

    #[test]
    fn the_problem_is_named_only_when_the_boot_cannot_use_or_make_a_key() {
        // A fresh folder: no key, no registry; the boot makes one.
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        assert_eq!(key_lost::problem(&dir).unwrap(), None);
        // A whole key, with or without a registry.
        drop(boot_only(&scratch));
        assert_eq!(key_lost::problem(&dir).unwrap(), None);
        dir.write(rikuri_control::household::FILE, b"{}").unwrap();
        assert_eq!(key_lost::problem(&dir).unwrap(), None);

        let (_s, lost, _) = lost_folder();
        let said = key_lost::problem(&lost).unwrap().expect("lost");
        assert!(said.contains(node_key::FILE), "{said}");
        assert!(said.contains("missing"), "{said}");

        let (_s, damaged, _) = damaged_folder();
        let said = key_lost::problem(&damaged).unwrap().expect("damaged");
        assert!(said.contains("does not hold a P-384 key"), "{said}");
    }

    #[test]
    fn the_boot_reports_a_lost_or_damaged_node_key_as_its_own_case() {
        for (scratch, dir, _) in [lost_folder(), damaged_folder()] {
            let err = boot::boot(
                &config(
                    &scratch,
                    "127.0.0.1:0".parse().unwrap(),
                    None,
                    &["rikuri01.local"],
                ),
                Started::now(),
                None,
            )
            .err()
            .expect("no boot without a whole node key");
            let said = err.node_key_lost().expect("its own case");
            assert_eq!(Some(said.to_owned()), key_lost::problem(&dir).unwrap());
            assert_eq!(err.identity_lost(), None);
        }
        // A lost identity is not a lost node key.
        let scratch = Scratch::new();
        drop(boot_only(&scratch));
        let dir = StateDir::open(&scratch.0).unwrap();
        assert!(dir.remove(rikuri_control::tls::CA_KEY).unwrap());
        let err = boot::boot(
            &config(
                &scratch,
                "127.0.0.1:0".parse().unwrap(),
                None,
                &["rikuri01.local"],
            ),
            Started::now(),
            None,
        )
        .err()
        .expect("no boot without a CA");
        assert!(err.identity_lost().is_some());
        assert_eq!(err.node_key_lost(), None);
    }

    /// The greenboot check tells a damaged key by the shape ring writes
    /// (`key_lost::KEY_HEAD` and `KEY_MIDDLE`, which the image's own test
    /// compares with the check's); pin that shape to keys this daemon made.
    #[test]
    fn the_greenboot_checks_key_shape_is_the_shape_ring_writes() {
        let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        for _ in 0..3 {
            let scratch = Scratch::new();
            drop(boot_only(&scratch));
            let der = StateDir::open(&scratch.0)
                .unwrap()
                .read(node_key::FILE)
                .unwrap()
                .unwrap();
            assert_eq!(der.len(), key_lost::KEY_LEN);
            assert_eq!(hex(&der[..35]), key_lost::KEY_HEAD);
            assert_eq!(hex(&der[83..89]), key_lost::KEY_MIDDLE);
        }
    }

    #[test]
    fn a_boot_with_a_whole_key_clears_the_screens_mark() {
        let (scratch, dir, der) = lost_folder();
        dir.write(key_lost::MARK, b"was lost\n").unwrap();
        dir.write(node_key::FILE, &der).unwrap();
        drop(boot_only(&scratch));
        assert!(!key_lost::is_marked(&dir));
    }

    #[tokio::test]
    async fn while_the_node_key_is_lost_every_answer_says_so_and_nothing_else() {
        for (_scratch, dir, _) in [lost_folder(), damaged_folder()] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
            let waiting = tokio::spawn(key_lost::serve_until_whole(
                dir.clone(),
                Some(listener),
                Duration::from_millis(50),
                async move {
                    let _ = stopped.await;
                },
            ));
            for req in [
                Req::get("/"),
                Req::get("/ca.crt"),
                Req::get("/api/setup"),
                Req::post(
                    "/api/claim",
                    serde_json::json!({ "code": "x", "password": "y" }),
                ),
            ] {
                let reply = plain_to(addr, req).await;
                assert_eq!(reply.status, 503, "{}", reply.body);
                assert_eq!(reply.header(key_lost::HEADER), Some("lost"));
                assert_eq!(reply.header("cache-control"), Some("no-store"));
                assert!(reply.body.contains("household key"), "{}", reply.body);
                // Owner directive 11 (2026-12-11): the screen is what the monitor shows.
                assert!(reply.body.contains("the node's screen"), "{}", reply.body);
                assert!(!reply.body.contains("Ctrl+Alt"), "{}", reply.body);
                assert!(!reply.body.contains("BEGIN CERTIFICATE"), "{}", reply.body);
            }
            let marked = String::from_utf8(dir.read(key_lost::MARK).unwrap().unwrap()).unwrap();
            assert_eq!(
                Some(marked.trim_end().to_owned()),
                key_lost::problem(&dir).unwrap(),
                "the screen is told what is wrong"
            );
            stop.send(()).unwrap();
            let waited = tokio::time::timeout(Duration::from_secs(5), waiting)
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            assert_eq!(
                waited,
                key_lost::Waited::Stopped,
                "a stop is not a recovery"
            );
        }
    }

    #[tokio::test]
    async fn the_wait_ends_once_the_key_is_whole_again() {
        for (_scratch, dir, der) in [lost_folder(), damaged_folder()] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let waiting = tokio::spawn(key_lost::serve_until_whole(
                dir.clone(),
                Some(listener),
                Duration::from_millis(50),
                std::future::pending(),
            ));
            tokio::time::sleep(Duration::from_millis(200)).await;
            assert!(!waiting.is_finished(), "a lost or damaged key is not whole");
            assert_eq!(plain_to(addr, Req::get("/")).await.status, 503);

            dir.write(node_key::FILE, &der).unwrap();
            let waited = tokio::time::timeout(Duration::from_secs(5), waiting)
                .await
                .expect("the wait ends")
                .unwrap()
                .unwrap();
            assert_eq!(waited, key_lost::Waited::Whole);
            assert!(
                TcpListener::bind(addr).await.is_ok(),
                "the plain port is free again for the boot"
            );
        }
    }
}
