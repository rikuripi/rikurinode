//! The node with its identity lost (#186 H8): the plain listener says so and
//! nothing else, and the daemon waits for the owner's new CA, then boots.
//! Record: docs/build-records/2026-12-04-ca-never-silently.md

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use common::{Req, Scratch, plain_to};
use rikuri_control::identity;
use rikuri_control::state::StateDir;
use rikuri_control::tls;
use time::OffsetDateTime;
use tokio::net::TcpListener;

/// A state folder whose node has started before and lost its CA key.
fn lost_folder() -> (Scratch, StateDir) {
    let scratch = Scratch::new();
    let dir = StateDir::open(&scratch.0).unwrap();
    let names = rikuri_control::names::Names::new(["rikuri01.local"]).unwrap();
    tls::load_or_create(&dir, &names, None, OffsetDateTime::now_utc()).unwrap();
    assert!(dir.remove(tls::CA_KEY).unwrap());
    (scratch, dir)
}

#[tokio::test]
async fn while_the_identity_is_lost_every_answer_says_so_and_nothing_else() {
    let (_scratch, dir) = lost_folder();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let waiting = tokio::spawn(identity::serve_until_whole(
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
        assert_eq!(reply.header(identity::HEADER), Some("lost"));
        assert_eq!(reply.header("cache-control"), Some("no-store"));
        assert!(reply.body.contains("certificate"), "{}", reply.body);
        // Owner directive 11 (2026-12-11): the screen is what the monitor shows.
        assert!(reply.body.contains("the node's screen"), "{}", reply.body);
        assert!(!reply.body.contains("Ctrl+Alt"), "{}", reply.body);
        assert!(!reply.body.contains("BEGIN CERTIFICATE"), "{}", reply.body);
    }
    assert!(identity::is_marked(&dir), "the claim screen is told");

    stop.send(()).unwrap();
    let waited = tokio::time::timeout(Duration::from_secs(5), waiting)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(
        waited,
        identity::Waited::Stopped,
        "a stop is not a recovery"
    );
}

#[tokio::test]
async fn the_wait_ends_once_the_owner_has_made_a_new_ca() {
    let (_scratch, dir) = lost_folder();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let waiting = tokio::spawn(identity::serve_until_whole(
        dir.clone(),
        Some(listener),
        Duration::from_millis(50),
        std::future::pending(),
    ));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!waiting.is_finished(), "a half CA is not whole");
    assert_eq!(plain_to(addr, Req::get("/")).await.status, 503);

    tls::recreate_ca(&dir, OffsetDateTime::now_utc()).unwrap();
    let waited = tokio::time::timeout(Duration::from_secs(5), waiting)
        .await
        .expect("the wait ends")
        .unwrap()
        .unwrap();
    assert_eq!(waited, identity::Waited::Whole);
    assert!(
        TcpListener::bind(addr).await.is_ok(),
        "the plain port is free again for the boot"
    );
}
