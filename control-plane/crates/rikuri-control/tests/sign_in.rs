//! The trust boundary through its real entry points: a TLS client against a
//! real loopback socket, from the first request on an unclaimed node to a
//! password change behind a step-up, and a restart in between.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{Node, PASSWORD, Req, claim, https, ok};
use serde_json::json;

#[tokio::test]
async fn setup_is_readable_by_a_client_that_trusts_the_ca_and_by_no_other() {
    let node = Node::start().await;
    let reply = ok(&node, Req::get("/api/setup")).await;
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(reply.header("cache-control"), Some("no-store"));
    let body = reply.json();
    assert_eq!(body["claimed"], false);
    assert_eq!(body["claim"], "armed");
    assert_eq!(
        body["ca_fingerprint_sha256"],
        node.booted.identity.ca_fingerprint
    );
    assert_eq!(body["names"], json!(["localhost", "rikuri01.local"]));

    let refused = https(&node, Req::get("/api/setup").distrust_ca()).await;
    let err = refused
        .err()
        .expect("a client without the CA cannot complete the handshake");
    assert!(err.to_lowercase().contains("certificate"), "{err}");
    node.stop().await;
}

#[tokio::test]
async fn the_claim_makes_the_first_person_with_the_code_the_owner() {
    let node = Node::start().await;
    let code = node.claim_code();
    assert_eq!(code.len(), 12, "{code}");

    let wrong = ok(
        &node,
        Req::post(
            "/api/claim",
            json!({ "code": "AAAA-AAAA-AA", "password": PASSWORD }),
        ),
    )
    .await;
    assert_eq!(wrong.status, 401, "{}", wrong.body);
    assert_eq!(wrong.json()["error"], "claim refused");
    assert!(
        !wrong.body.contains(&code),
        "the code never appears in a response"
    );

    let weak = ok(
        &node,
        Req::post("/api/claim", json!({ "code": code, "password": "short" })),
    )
    .await;
    assert_eq!(weak.status, 422, "{}", weak.body);
    assert!(
        weak.json()["error"]
            .as_str()
            .unwrap()
            .contains("12 characters")
    );
    assert_eq!(
        ok(&node, Req::get("/api/setup")).await.json()["claim"],
        "armed",
        "a weak password does not spend the claim"
    );

    let typed_lower = code.to_lowercase();
    let claimed = ok(
        &node,
        Req::post(
            "/api/claim",
            json!({ "code": typed_lower, "password": PASSWORD }),
        ),
    )
    .await;
    assert_eq!(claimed.status, 201, "{}", claimed.body);
    let cookie = claimed.header("set-cookie").unwrap().to_owned();
    for flag in [
        "Path=/",
        "Max-Age=2592000",
        "HttpOnly",
        "Secure",
        "SameSite=Strict",
    ] {
        assert!(cookie.contains(flag), "{cookie}");
    }
    let session = claimed.session_cookie();
    assert_eq!(session.len(), 64);
    assert!(
        !claimed.body.contains(&session),
        "the id lives in the cookie, not the body"
    );
    let body = claimed.json();
    assert_eq!(body["csrf_token"].as_str().unwrap().len(), 64);
    let issued = body["issued_unix"].as_u64().unwrap();
    let now = rikuri_control::status::unix_now().unwrap();
    assert!(
        now.abs_diff(issued) <= 60,
        "issued at the real clock: {issued} vs {now}"
    );
    assert_eq!(
        body["expires_unix"].as_u64().unwrap(),
        issued + 30 * 24 * 60 * 60
    );

    let setup = ok(&node, Req::get("/api/setup")).await.json();
    assert_eq!(setup["claimed"], true);
    assert_eq!(setup["claim"], "done");

    let again = ok(
        &node,
        Req::post("/api/claim", json!({ "code": code, "password": PASSWORD })),
    )
    .await;
    assert_eq!(again.status, 409, "{}", again.body);

    let me = ok(&node, Req::get("/api/session").cookie(&session)).await;
    assert_eq!(me.status, 200, "{}", me.body);
    assert_eq!(me.json()["csrf_token"], body["csrf_token"]);
    node.stop().await;
}

// Verifier I1 (PR #220, round 1): a claim that overlaps a household's
// install. The test holds owner::LOCK as the install does, and writes the
// household's owner under it while the claim (an accepted code) is under
// way: the claim must set no password and open no session.
#[tokio::test]
async fn a_claim_that_overlaps_a_join_opens_no_session_and_keeps_the_household_owner() {
    use rikuri_control::owner::{self, OwnerFile};
    use rikuri_control::state::StateDir;

    let node = Node::start().await;
    let code = node.claim_code();
    let dir = StateDir::open(&node.scratch.0).unwrap();
    let household_owner = OwnerFile {
        password_hash: rikuri_control::password::hash("the household's password").unwrap(),
        set_unix: 1_800_000_000,
    };
    let held = dir.lock(owner::LOCK).unwrap();
    let install = async {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        dir.write_json(owner::FILE, &household_owner).unwrap();
        drop(held);
    };
    let (claimed, ()) = tokio::join!(
        ok(
            &node,
            Req::post("/api/claim", json!({ "code": code, "password": PASSWORD })),
        ),
        install
    );
    assert_eq!(claimed.status, 409, "{}", claimed.body);
    assert_eq!(claimed.json()["error"], "already claimed");
    assert!(
        claimed.header("set-cookie").is_none(),
        "a session was opened"
    );
    assert!(owner::verify_password(&dir, "the household's password").unwrap());
    assert!(!owner::verify_password(&dir, PASSWORD).unwrap());
    node.stop().await;
}

#[tokio::test]
async fn wrong_codes_are_counted_on_disk_delayed_and_lifted_by_a_console_re_arm() {
    let node = Node::start().await;
    for n in 1..=5 {
        let r = ok(
            &node,
            Req::post(
                "/api/claim",
                json!({ "code": "AAAA-AAAA-AA", "password": PASSWORD }),
            ),
        )
        .await;
        assert_eq!(r.status, 401, "try {n}: {}", r.body);
    }
    let blocked = ok(
        &node,
        Req::post(
            "/api/claim",
            json!({ "code": node.claim_code(), "password": PASSWORD }),
        ),
    )
    .await;
    assert_eq!(blocked.status, 429, "{}", blocked.body);
    assert_eq!(blocked.header("retry-after"), Some("1"));
    assert_eq!(blocked.json()["retry_after_seconds"], 1);
    let dir = rikuri_control::state::StateDir::open(&node.scratch.0).unwrap();
    assert_eq!(
        rikuri_control::claim::load(&dir)
            .unwrap()
            .unwrap()
            .wrong_tries,
        5,
        "the count is on disk"
    );

    // The console arms a new code: the count resets, the block lifts, the new code claims.
    let fresh =
        rikuri_control::claim::arm(&dir, rikuri_control::status::unix_now().unwrap()).unwrap();
    let old = ok(
        &node,
        Req::post(
            "/api/claim",
            json!({ "code": node.claim_code(), "password": PASSWORD }),
        ),
    )
    .await;
    assert_eq!(old.status, 401, "the old code is dead: {}", old.body);
    let claimed = ok(
        &node,
        Req::post(
            "/api/claim",
            json!({ "code": fresh.formatted(), "password": PASSWORD }),
        ),
    )
    .await;
    assert_eq!(claimed.status, 201, "{}", claimed.body);
    node.stop().await;
}

#[tokio::test]
async fn sign_in_opens_a_session_and_sign_out_revokes_it_server_side() {
    let node = Node::start().await;
    claim(&node, PASSWORD).await;

    let wrong = ok(
        &node,
        Req::post("/api/session", json!({ "password": "not the password" })),
    )
    .await;
    assert_eq!(wrong.status, 401, "{}", wrong.body);
    assert_eq!(wrong.json()["error"], "sign-in refused");

    let signed_in = ok(
        &node,
        Req::post("/api/session", json!({ "password": PASSWORD })),
    )
    .await;
    assert_eq!(signed_in.status, 201, "{}", signed_in.body);
    let session = signed_in.session_cookie();
    let csrf = signed_in.json()["csrf_token"].as_str().unwrap().to_owned();

    let anonymous = ok(&node, Req::get("/api/session")).await;
    assert_eq!(anonymous.status, 401);
    let forged = ok(&node, Req::get("/api/session").cookie(&"0".repeat(64))).await;
    assert_eq!(forged.status, 401);
    let me = ok(&node, Req::get("/api/session").cookie(&session)).await;
    assert_eq!(me.status, 200, "{}", me.body);

    let no_csrf = ok(&node, Req::delete("/api/session").cookie(&session)).await;
    assert_eq!(no_csrf.status, 403, "{}", no_csrf.body);
    let wrong_csrf = ok(
        &node,
        Req::delete("/api/session").cookie(&session).csrf("nope"),
    )
    .await;
    assert_eq!(wrong_csrf.status, 403);
    let out = ok(
        &node,
        Req::delete("/api/session").cookie(&session).csrf(&csrf),
    )
    .await;
    assert_eq!(out.status, 204, "{}", out.body);
    assert!(out.header("set-cookie").unwrap().contains("Max-Age=0"));
    let dead = ok(&node, Req::get("/api/session").cookie(&session)).await;
    assert_eq!(
        dead.status, 401,
        "the same cookie is refused after sign-out"
    );
    node.stop().await;
}

#[tokio::test]
async fn wrong_passwords_are_delayed_globally() {
    let node = Node::start().await;
    claim(&node, PASSWORD).await;
    for _ in 0..5 {
        let r = ok(
            &node,
            Req::post("/api/session", json!({ "password": "wrong wrong wrong" })),
        )
        .await;
        assert_eq!(r.status, 401);
    }
    let blocked = ok(
        &node,
        Req::post("/api/session", json!({ "password": PASSWORD })),
    )
    .await;
    assert_eq!(
        blocked.status, 429,
        "even the right password waits: {}",
        blocked.body
    );
    assert_eq!(blocked.header("retry-after"), Some("1"));
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let signed_in = ok(
        &node,
        Req::post("/api/session", json!({ "password": PASSWORD })),
    )
    .await;
    assert_eq!(signed_in.status, 201, "{}", signed_in.body);
    node.stop().await;
}

#[tokio::test]
async fn every_request_needs_the_nodes_host_and_every_mutation_its_origin() {
    let node = Node::start().await;
    let rebinding = ok(&node, Req::get("/api/setup").header("Host", "evil.example")).await;
    assert_eq!(rebinding.status, 421, "{}", rebinding.body);
    let by_address = ok(
        &node,
        Req::get("/api/setup").header("Host", &format!("127.0.0.1:{}", node.https.port())),
    )
    .await;
    assert_eq!(by_address.status, 200, "{}", by_address.body);
    let by_name = ok(
        &node,
        Req::get("/api/setup").header("Host", "rikuri01.local"),
    )
    .await;
    assert_eq!(by_name.status, 200);

    let code = node.claim_code();
    let no_origin = ok(
        &node,
        Req::post("/api/claim", json!({ "code": code, "password": PASSWORD })).no_origin(),
    )
    .await;
    assert_eq!(no_origin.status, 403, "{}", no_origin.body);
    let other_site = ok(
        &node,
        Req::post("/api/claim", json!({ "code": code, "password": PASSWORD }))
            .header("Origin", "https://evil.example"),
    )
    .await;
    assert_eq!(other_site.status, 403);
    let plain_scheme = ok(
        &node,
        Req::post("/api/claim", json!({ "code": code, "password": PASSWORD }))
            .header("Origin", "http://localhost"),
    )
    .await;
    assert_eq!(plain_scheme.status, 403);
    assert_eq!(
        ok(&node, Req::get("/api/setup")).await.json()["claim"],
        "armed",
        "refused mutations spend nothing"
    );
    let own_page = ok(
        &node,
        Req::post("/api/claim", json!({ "code": code, "password": PASSWORD })).header(
            "Origin",
            &format!("https://rikuri01.local:{}", node.https.port()),
        ),
    )
    .await;
    assert_eq!(own_page.status, 201, "{}", own_page.body);
    node.stop().await;
}

#[tokio::test]
async fn a_step_up_is_bound_to_one_action_and_the_password_change_needs_it() {
    let node = Node::start().await;
    let a = claim(&node, PASSWORD).await;
    let (session_a, csrf_a) = (
        a.session_cookie(),
        a.json()["csrf_token"].as_str().unwrap().to_owned(),
    );
    let b = ok(
        &node,
        Req::post("/api/session", json!({ "password": PASSWORD })),
    )
    .await;
    let session_b = b.session_cookie();
    let new_password = "a brand new password";

    let bare = ok(
        &node,
        Req::put("/api/owner/password", json!({ "password": new_password }))
            .cookie(&session_a)
            .csrf(&csrf_a),
    )
    .await;
    assert_eq!(bare.status, 403, "{}", bare.body);
    assert_eq!(bare.json()["error"], "step-up required");

    let wrong = ok(
        &node,
        Req::post(
            "/api/step-up",
            json!({ "password": "wrong", "method": "PUT", "path": "/api/owner/password" }),
        )
        .cookie(&session_a)
        .csrf(&csrf_a),
    )
    .await;
    assert_eq!(wrong.status, 401, "{}", wrong.body);

    let elsewhere = ok(
        &node,
        Req::post(
            "/api/step-up",
            json!({ "password": PASSWORD, "method": "DELETE", "path": "/api/session" }),
        )
        .cookie(&session_a)
        .csrf(&csrf_a),
    )
    .await;
    assert_eq!(elsewhere.status, 201, "{}", elsewhere.body);
    let other_token = elsewhere.json()["token"].as_str().unwrap().to_owned();
    let shopped = ok(
        &node,
        Req::put("/api/owner/password", json!({ "password": new_password }))
            .cookie(&session_a)
            .csrf(&csrf_a)
            .step_up(&other_token),
    )
    .await;
    assert_eq!(
        shopped.status, 403,
        "a token for another action is refused: {}",
        shopped.body
    );

    let granted = ok(
        &node,
        Req::post(
            "/api/step-up",
            json!({ "password": PASSWORD, "method": "put", "path": "/API/owner/password/" }),
        )
        .cookie(&session_a)
        .csrf(&csrf_a),
    )
    .await;
    assert_eq!(granted.status, 201, "{}", granted.body);
    let body = granted.json();
    assert_eq!(
        body["bound_to"],
        json!({ "method": "PUT", "path": "/api/owner/password" })
    );
    assert_eq!(body["expires_in_seconds"], 300);
    let token = body["token"].as_str().unwrap().to_owned();

    let weak = ok(
        &node,
        Req::put("/api/owner/password", json!({ "password": "short" }))
            .cookie(&session_a)
            .csrf(&csrf_a)
            .step_up(&token),
    )
    .await;
    assert_eq!(weak.status, 422, "{}", weak.body);
    let changed = ok(
        &node,
        Req::put("/api/owner/password", json!({ "password": new_password }))
            .cookie(&session_a)
            .csrf(&csrf_a)
            .step_up(&token),
    )
    .await;
    assert_eq!(
        changed.status, 204,
        "a weak password does not spend the token: {}",
        changed.body
    );
    let reused = ok(
        &node,
        Req::put("/api/owner/password", json!({ "password": new_password }))
            .cookie(&session_a)
            .csrf(&csrf_a)
            .step_up(&token),
    )
    .await;
    assert_eq!(reused.status, 403, "single-use");

    assert_eq!(
        ok(&node, Req::get("/api/session").cookie(&session_a))
            .await
            .status,
        200,
        "the changing session stays"
    );
    assert_eq!(
        ok(&node, Req::get("/api/session").cookie(&session_b))
            .await
            .status,
        401,
        "every other session is revoked"
    );
    assert_eq!(
        ok(
            &node,
            Req::post("/api/session", json!({ "password": PASSWORD }))
        )
        .await
        .status,
        401
    );
    assert_eq!(
        ok(
            &node,
            Req::post("/api/session", json!({ "password": new_password }))
        )
        .await
        .status,
        201
    );
    node.stop().await;
}

#[tokio::test]
async fn sessions_and_the_claim_survive_a_restart() {
    let node = Node::start().await;
    let claimed = claim(&node, PASSWORD).await;
    let session = claimed.session_cookie();
    let node = node.restart().await;
    assert!(node.booted.armed.is_none(), "a claimed node arms nothing");
    let setup = ok(&node, Req::get("/api/setup")).await.json();
    assert_eq!(setup["claimed"], true);
    let me = ok(&node, Req::get("/api/session").cookie(&session)).await;
    assert_eq!(me.status, 200, "{}", me.body);
    node.stop().await;
}

#[tokio::test]
async fn oversized_bodies_unknown_paths_and_wrong_methods_are_refused() {
    let node = Node::start().await;
    let big = ok(
        &node,
        Req::post(
            "/api/claim",
            json!({ "code": "x".repeat(17 * 1024), "password": PASSWORD }),
        ),
    )
    .await;
    assert_eq!(big.status, 413, "{}", big.body);
    let under = ok(
        &node,
        Req::post(
            "/api/claim",
            json!({ "code": "x".repeat(10 * 1024), "password": PASSWORD }),
        ),
    )
    .await;
    assert_eq!(
        under.status, 401,
        "a body under the limit is read and judged: {}",
        under.body
    );
    assert_eq!(ok(&node, Req::get("/api/nope")).await.status, 404);
    assert_eq!(
        ok(&node, Req::new("POST", "/api/setup").origin())
            .await
            .status,
        405
    );
    node.stop().await;
}

const DAY: u64 = 24 * 60 * 60;

fn ten_days_back() -> Option<u64> {
    rikuri_control::status::unix_now().map(|t| t - 10 * DAY)
}

/// Inside the 5-minute slack, and beyond 65 s, so a slack of 0 or of 65 s
/// fails the test that uses it.
fn four_minutes_back() -> Option<u64> {
    rikuri_control::status::unix_now().map(|t| t - 4 * 60)
}

fn unreadable() -> Option<u64> {
    None
}

/// Stops the node after a heartbeat's tick (which saves the clock floor), and
/// removes the heartbeat, as the boot service does at every boot.
async fn reboot(node: Node) -> common::Scratch {
    assert!(node.booted.app.clock_tick().is_some());
    let scratch = node.stop().await;
    let _ = std::fs::remove_file(scratch.0.join(rikuri_control::heartbeat::FILE));
    scratch
}

// #186 H6: a reboot with the clock moved back revokes every session: the old
// one stays refused even once the clock is right again, and the owner can
// sign in on the moved clock.
#[tokio::test]
async fn a_clock_moved_back_revokes_every_session_and_sign_in_still_works() {
    let node = Node::start().await;
    let session = claim(&node, PASSWORD).await.session_cookie();
    assert_eq!(
        ok(&node, Req::get("/api/session").cookie(&session))
            .await
            .status,
        200
    );
    let node = Node::start_over_with_clock(reboot(node).await, ten_days_back).await;

    let old = ok(&node, Req::get("/api/session").cookie(&session)).await;
    assert_eq!(old.status, 401, "the old session is refused: {}", old.body);

    // Before any sign-in, which prunes what it does not admit: the clock
    // right again, the old session stays refused, so it was revoked.
    let node = Node::start_over(node.stop().await).await;
    let old = ok(&node, Req::get("/api/session").cookie(&session)).await;
    assert_eq!(
        old.status, 401,
        "revoked, not only refused while the clock was back: {}",
        old.body
    );

    let node = Node::start_over_with_clock(node.stop().await, ten_days_back).await;
    let again = ok(
        &node,
        Req::post("/api/session", json!({ "password": PASSWORD })),
    )
    .await;
    assert_eq!(again.status, 201, "{}", again.body);
    let fresh = again.session_cookie();
    assert_eq!(
        ok(&node, Req::get("/api/session").cookie(&fresh))
            .await
            .status,
        200,
        "a session opened on the moved clock works"
    );
    node.stop().await;
}

// #186 H6: an armed claim code from before the clock moved back expires.
#[tokio::test]
async fn a_clock_moved_back_expires_the_armed_claim_code() {
    let node = Node::start().await;
    let code = node.claim_code();
    let node = Node::start_over_with_clock(reboot(node).await, ten_days_back).await;
    assert_eq!(
        ok(&node, Req::get("/api/setup")).await.json()["claim"],
        "expired"
    );

    let node = Node::start_over(node.stop().await).await;
    assert_eq!(
        ok(&node, Req::get("/api/setup")).await.json()["claim"],
        "expired",
        "still expired once the clock is right again"
    );
    let refused = ok(
        &node,
        Req::post("/api/claim", json!({ "code": code, "password": PASSWORD })),
    )
    .await;
    assert_eq!(refused.status, 401, "{}", refused.body);
    node.stop().await;
}

// A small step back, as chrony may make at boot, signs nobody out: on the
// moved clock, a session issued moments before still works, and after.
#[tokio::test]
async fn a_clock_a_few_minutes_back_keeps_the_session() {
    let node = Node::start().await;
    let session = claim(&node, PASSWORD).await.session_cookie();
    let node = Node::start_over_with_clock(reboot(node).await, four_minutes_back).await;
    assert_eq!(
        ok(&node, Req::get("/api/session").cookie(&session))
            .await
            .status,
        200,
        "on the clock 4 minutes back"
    );
    let node = Node::start_over(node.stop().await).await;
    assert_eq!(
        ok(&node, Req::get("/api/session").cookie(&session))
            .await
            .status,
        200,
        "and with the clock right again"
    );
    node.stop().await;
}

// #186 H6: an unreadable clock admits nothing time-based, and sign-in says
// the same to the right and the wrong password.
#[tokio::test]
async fn an_unreadable_clock_admits_nothing_and_says_nothing_about_the_password() {
    let node = Node::start().await;
    let session = claim(&node, PASSWORD).await.session_cookie();
    let node = Node::start_over_with_clock(node.stop().await, unreadable).await;

    let me = ok(&node, Req::get("/api/session").cookie(&session)).await;
    assert_eq!(me.status, 503, "{}", me.body);
    let right = ok(
        &node,
        Req::post("/api/session", json!({ "password": PASSWORD })),
    )
    .await;
    let wrong = ok(
        &node,
        Req::post("/api/session", json!({ "password": "not the password" })),
    )
    .await;
    assert_eq!(right.status, 503, "{}", right.body);
    assert_eq!((wrong.status, &wrong.body), (right.status, &right.body));
    assert!(right.header("set-cookie").is_none());

    let node = Node::start_over(node.stop().await).await;
    assert_eq!(
        ok(&node, Req::get("/api/session").cookie(&session))
            .await
            .status,
        200,
        "nothing is revoked for an unreadable clock alone"
    );
    node.stop().await;
}

/// Enter on the claim screen of a claimed node: the sign-in pass it shows.
fn pass_from_the_screen(node: &Node) -> String {
    let dir = rikuri_control::state::StateDir::open(&node.scratch.0).unwrap();
    let now = rikuri_control::status::unix_now().unwrap();
    match rikuri_control::console::press_enter(&dir, now) {
        rikuri_control::console::Shown::Pass(pass) => pass.formatted(),
        other => panic!("no sign-in pass shown: {other:?}"),
    }
}

/// A peer on the network sends wrong passwords until sign-in waits.
async fn peer_locks_sign_in(node: &Node) {
    for _ in 0..6 {
        ok(
            node,
            Req::post("/api/session", json!({ "password": "a peer's guess" })),
        )
        .await;
    }
    let owner = ok(
        node,
        Req::post("/api/session", json!({ "password": PASSWORD })),
    )
    .await;
    assert_eq!(owner.status, 429, "sign-in waits: {}", owner.body);
}

// #186 H7: the owner gets past a peer's lockout with the password and a pass
// from the node's screen; the pass works once.
#[tokio::test]
async fn a_pass_from_the_screen_lets_the_owner_past_a_peers_lockout_once() {
    let node = Node::start().await;
    claim(&node, PASSWORD).await;
    peer_locks_sign_in(&node).await;
    let pass = pass_from_the_screen(&node);

    let signed_in = ok(
        &node,
        Req::post(
            "/api/session",
            json!({ "password": PASSWORD, "pass": pass }),
        ),
    )
    .await;
    assert_eq!(signed_in.status, 201, "{}", signed_in.body);
    let session = signed_in.session_cookie();
    assert_eq!(
        ok(&node, Req::get("/api/session").cookie(&session))
            .await
            .status,
        200
    );
    let plain = ok(
        &node,
        Req::post("/api/session", json!({ "password": PASSWORD })),
    )
    .await;
    assert_eq!(
        plain.status, 201,
        "the pass cleared the wait: {}",
        plain.body
    );

    peer_locks_sign_in(&node).await;
    let again = ok(
        &node,
        Req::post(
            "/api/session",
            json!({ "password": PASSWORD, "pass": pass }),
        ),
    )
    .await;
    assert_eq!(again.status, 401, "a pass works once: {}", again.body);
    node.stop().await;
}

// #186 H7: a wrong pass is refused like a wrong password, and neither feeds
// nor lifts the wait; the pass is not retired by it.
#[tokio::test]
async fn a_wrong_pass_is_refused_and_touches_neither_the_wait_nor_the_pass() {
    let node = Node::start().await;
    claim(&node, PASSWORD).await;
    let pass = pass_from_the_screen(&node);
    for _ in 0..10 {
        let wrong = ok(
            &node,
            Req::post(
                "/api/session",
                json!({ "password": PASSWORD, "pass": "AAAA-AAAA-AA" }),
            ),
        )
        .await;
        assert_eq!(wrong.status, 401, "{}", wrong.body);
        assert!(wrong.header("set-cookie").is_none());
    }
    let plain = ok(
        &node,
        Req::post("/api/session", json!({ "password": PASSWORD })),
    )
    .await;
    assert_eq!(
        plain.status, 201,
        "wrong passes fed no wait: {}",
        plain.body
    );

    peer_locks_sign_in(&node).await;
    ok(
        &node,
        Req::post(
            "/api/session",
            json!({ "password": PASSWORD, "pass": "AAAA-AAAA-AA" }),
        ),
    )
    .await;
    let still = ok(
        &node,
        Req::post("/api/session", json!({ "password": PASSWORD })),
    )
    .await;
    assert_eq!(
        still.status, 429,
        "a wrong pass lifts no wait: {}",
        still.body
    );
    let with_pass = ok(
        &node,
        Req::post(
            "/api/session",
            json!({ "password": PASSWORD, "pass": pass }),
        ),
    )
    .await;
    assert_eq!(
        with_pass.status, 201,
        "the pass still works: {}",
        with_pass.body
    );
    node.stop().await;
}

// #186 H7: the pass lifts the wait, not the password: five wrong passwords
// with it retire it.
#[tokio::test]
async fn a_pass_needs_the_password_and_five_wrong_ones_retire_it() {
    let node = Node::start().await;
    claim(&node, PASSWORD).await;
    peer_locks_sign_in(&node).await;
    let pass = pass_from_the_screen(&node);
    for n in 0..rikuri_control::pass::RETIRE_AT {
        let wrong = ok(
            &node,
            Req::post(
                "/api/session",
                json!({ "password": "not the password", "pass": pass }),
            ),
        )
        .await;
        assert_eq!(wrong.status, 401, "try {n}: {}", wrong.body);
    }
    let retired = ok(
        &node,
        Req::post(
            "/api/session",
            json!({ "password": PASSWORD, "pass": pass }),
        ),
    )
    .await;
    assert_eq!(retired.status, 401, "retired: {}", retired.body);
    let fresh = pass_from_the_screen(&node);
    let signed_in = ok(
        &node,
        Req::post(
            "/api/session",
            json!({ "password": PASSWORD, "pass": fresh }),
        ),
    )
    .await;
    assert_eq!(
        signed_in.status, 201,
        "a new pass works: {}",
        signed_in.body
    );
    node.stop().await;
}

// #186 H7: a pass lives 15 minutes.
#[tokio::test]
async fn an_expired_pass_is_refused() {
    let node = Node::start().await;
    claim(&node, PASSWORD).await;
    let dir = rikuri_control::state::StateDir::open(&node.scratch.0).unwrap();
    let now = rikuri_control::status::unix_now().unwrap();
    let pass = rikuri_control::pass::arm(&dir, now - rikuri_control::pass::LIFETIME_SECS)
        .unwrap()
        .formatted();
    let refused = ok(
        &node,
        Req::post(
            "/api/session",
            json!({ "password": PASSWORD, "pass": pass }),
        ),
    )
    .await;
    assert_eq!(refused.status, 401, "{}", refused.body);
    node.stop().await;
}

// #186 H7: a peer's wrong sign-ins never hold a signed-in owner's step-up,
// and step-up's own wrong tries still wait.
#[tokio::test]
async fn a_peers_lockout_never_holds_the_owners_step_up() {
    let node = Node::start().await;
    let owner = claim(&node, PASSWORD).await;
    let (session, csrf) = (
        owner.session_cookie(),
        owner.json()["csrf_token"].as_str().unwrap().to_owned(),
    );
    let step_up = |password: &'static str| {
        Req::post(
            "/api/step-up",
            json!({ "password": password, "method": "PUT", "path": "/api/owner/password" }),
        )
        .cookie(&session)
        .csrf(&csrf)
    };
    peer_locks_sign_in(&node).await;
    let granted = ok(&node, step_up(PASSWORD)).await;
    assert_eq!(granted.status, 201, "{}", granted.body);

    for _ in 0..5 {
        assert_eq!(ok(&node, step_up("wrong")).await.status, 401);
    }
    let held = ok(&node, step_up(PASSWORD)).await;
    assert_eq!(
        held.status, 429,
        "step-up's own guesses wait: {}",
        held.body
    );
    node.stop().await;
}

// #186 H7: of two sign-ins with one pass at once, only one opens a session.
#[tokio::test]
async fn one_pass_sent_twice_at_once_opens_one_session() {
    let node = Node::start().await;
    claim(&node, PASSWORD).await;
    let pass = pass_from_the_screen(&node);
    let with_pass = || {
        Req::post(
            "/api/session",
            json!({ "password": PASSWORD, "pass": pass }),
        )
    };
    let (a, b) = tokio::join!(ok(&node, with_pass()), ok(&node, with_pass()));
    let mut statuses = [a.status, b.status];
    statuses.sort_unstable();
    assert_eq!(statuses, [201, 401], "{} / {}", a.body, b.body);
    node.stop().await;
}

// Repair 1 (verifier I1): tries sent at once count like tries in a row. Five
// wrong passwords sent together with one pass end it while their passwords
// are still being checked: the right password sent just after them is
// refused, so a pass gives five guesses at most.
#[tokio::test]
async fn five_guesses_sent_at_once_end_the_pass_before_any_more() {
    let node = Node::start().await;
    claim(&node, PASSWORD).await;
    let pass = pass_from_the_screen(&node);
    let guess = || {
        ok(
            &node,
            Req::post(
                "/api/session",
                json!({ "password": "a guess at the password", "pass": pass }),
            ),
        )
    };
    let late_right = async {
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        ok(
            &node,
            Req::post(
                "/api/session",
                json!({ "password": PASSWORD, "pass": pass }),
            ),
        )
        .await
    };
    let (a, b, c, d, e, right) =
        tokio::join!(guess(), guess(), guess(), guess(), guess(), late_right);
    for r in [&a, &b, &c, &d, &e] {
        assert_eq!(r.status, 401, "{}", r.body);
    }
    assert_eq!(
        right.status, 401,
        "the pass gave a sixth guess: {}",
        right.body
    );
    let dir = rikuri_control::state::StateDir::open(&node.scratch.0).unwrap();
    assert_eq!(
        rikuri_control::pass::load(&dir)
            .unwrap()
            .unwrap()
            .wrong_passwords,
        rikuri_control::pass::RETIRE_AT
    );
    node.stop().await;
}
