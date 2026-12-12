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

    /// A folder whose node has booted and whose node key is damaged.
    fn damaged_folder() -> (Scratch, StateDir, Vec<u8>) {
        let scratch = Scratch::new();
        drop(boot_only(&scratch));
        let dir = StateDir::open(&scratch.0).unwrap();
        let der = dir.read(node_key::FILE).unwrap().unwrap();
        dir.write(node_key::FILE, b"not a key").unwrap();
        (scratch, dir, der)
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

    /// The greenboot check tells a damaged key by the shape ring writes; pin
    /// that shape to a key this daemon really made.
    #[test]
    fn the_greenboot_checks_key_shape_is_the_shape_ring_writes() {
        const CHECK: &str = include_str!(
            "../../../../image/rootfs/usr/lib/greenboot/check/required.d/50-rikuri-control-plane"
        );
        let quoted = |name: &str| -> String {
            let line = CHECK
                .lines()
                .find(|l| l.starts_with(&format!("{name} = \"")))
                .unwrap();
            line.split('"').nth(1).unwrap().to_owned()
        };
        let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        for _ in 0..3 {
            let scratch = Scratch::new();
            drop(boot_only(&scratch));
            let der = StateDir::open(&scratch.0)
                .unwrap()
                .read(node_key::FILE)
                .unwrap()
                .unwrap();
            assert_eq!(der.len(), 185);
            assert_eq!(hex(&der[..35]), quoted("NODE_KEY_HEAD"));
            assert_eq!(hex(&der[83..89]), quoted("NODE_KEY_MIDDLE"));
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
                assert!(reply.body.contains("Ctrl+Alt+F2"), "{}", reply.body);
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
