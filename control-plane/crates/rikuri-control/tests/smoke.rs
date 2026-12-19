//! The smoke run (B1) against a node served by the real routers on loopback:
//! it passes on a healthy node and fails, naming the check, on a CA that is
//! not the state folder's and on nothing listening.
//! Record: docs/build-records/2026-12-08-node-smoke.md

mod common;

use axum::extract::Request;
use common::{Node, Scratch};
use rikuri_control::smoke::{self, Report};

fn failed(report: &Report) -> Vec<&str> {
    report
        .checks
        .iter()
        .filter(|(_, p)| p.is_some())
        .map(|(n, _)| n.as_str())
        .collect()
}

#[tokio::test]
async fn a_healthy_node_passes_every_check() {
    let node = Node::start().await;
    let report = smoke::probe(
        node.https,
        node.plain,
        Some(&node.scratch.0),
        Some(std::process::id()),
    )
    .await;
    assert!(report.passed(), "{:#?}", report.lines());
    assert_eq!(report.exit_code(), 0);
    let names: Vec<&str> = report.checks.iter().map(|(n, _)| n.as_str()).collect();
    for want in [
        "the served CA is the state folder's",
        "HTTPS /api/status comes from the running process",
        "HTTPS a host that is not the node is refused (421)",
        "HTTPS a sign-in from another origin is refused (403)",
        "HTTPS /api/hub without a session is refused (401)",
        "plain / loads a built script",
        "HTTPS / loads a built script",
    ] {
        assert!(names.contains(&want), "{want} not run: {names:#?}");
    }
    for route in &smoke::definition().secure_routes {
        let want = format!("HTTPS {route} is the setup page");
        assert!(names.contains(&want.as_str()), "{want} not run");
    }
    assert!(
        report
            .lines()
            .iter()
            .any(|l| l.starts_with("config: CA fingerprint ")
                && l.ends_with(&node.booted.identity.ca_fingerprint))
    );
    node.stop().await;
}

#[tokio::test]
async fn a_claimed_node_passes_every_check() {
    // On the node the weekly run mostly meets a claimed node: nothing it
    // probes may need the owner's session.
    let node = Node::start().await;
    assert_eq!(common::claim(&node, common::PASSWORD).await.status, 201);
    let report = smoke::probe(node.https, node.plain, Some(&node.scratch.0), None).await;
    assert!(report.passed(), "{:#?}", report.lines());
    assert!(
        report.lines().iter().any(|l| l.contains("claimed true")),
        "{:#?}",
        report.lines()
    );
    node.stop().await;
}

#[tokio::test]
async fn another_nodes_state_folder_fails_the_ca_check() {
    let node = Node::start().await;
    let other = Node::start().await;
    let report = smoke::probe(node.https, node.plain, Some(&other.scratch.0), None).await;
    assert_eq!(failed(&report), ["the served CA is the state folder's"]);
    assert_eq!(report.exit_code(), 1);
    other.stop().await;
    node.stop().await;
}

#[tokio::test]
async fn another_process_fails_the_status_check() {
    let node = Node::start().await;
    let report = smoke::probe(node.https, node.plain, None, Some(std::process::id() + 1)).await;
    assert_eq!(
        failed(&report),
        ["HTTPS /api/status comes from the running process"]
    );
    node.stop().await;
}

#[tokio::test]
async fn another_nodes_https_fails_the_handshake() {
    let node = Node::start().await;
    let other = Node::start().await;
    // This node's CA and a redirect to the other node's port: only the
    // handshake differs from a healthy node.
    let plain_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let plain = plain_listener.local_addr().unwrap();
    plain_to(&node, plain_listener, other.https.port());
    let report = smoke::probe(other.https, plain, None, None).await;
    let failed = failed(&report);
    assert_eq!(failed.len(), 1, "{:#?}", report.lines());
    assert!(failed[0].ends_with("chains to the served CA"), "{failed:?}");
    assert!(
        report.lines().iter().any(|l| l.contains("TLS refused")),
        "{:#?}",
        report.lines()
    );
    other.stop().await;
    node.stop().await;
}

#[tokio::test]
async fn nothing_listening_fails_and_says_why() {
    let scratch = Scratch::new();
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = free.local_addr().unwrap();
    drop(free);
    let report = smoke::probe(addr, addr, Some(&scratch.0), None).await;
    assert!(!report.passed());
    assert_eq!(report.exit_code(), 1);
    assert_eq!(report.checks.len(), 1);
    assert!(
        report.checks[0]
            .1
            .as_deref()
            .is_some_and(|p| p.starts_with("connect ")),
        "{:?}",
        report.checks
    );
}

/// A change made to every request before the node's API sees it.
type Bend = fn(Request, u16) -> Request;

/// Serves the node's own API with its own certificate on `listener`, but with
/// `bend` applied to every request first: a daemon that lost one refusal.
fn bent(node: &Node, listener: tokio::net::TcpListener, port: u16, bend: Bend) {
    let router = axum::Router::new().fallback_service(tower::ServiceExt::map_request(
        rikuri_control::api_router(node.booted.app.clone()),
        move |req: Request| bend(req, port),
    ));
    tokio::spawn(rikuri_control::serve_tls(
        listener,
        node.booted.identity.config.clone(),
        router,
        node.booted.app.gate(),
        std::future::pending(),
    ));
}

/// Serves a plain listener for `node` on `listener` whose redirect names
/// `https_port`: what the node's own plain listener says when its HTTPS
/// listener is on that port.
fn plain_to(node: &Node, listener: tokio::net::TcpListener, https_port: u16) {
    tokio::spawn(rikuri_control::serve_plain(
        listener,
        rikuri_control::plain_router(node.booted.app.clone(), https_port),
        node.booted.app.gate(),
        std::future::pending(),
    ));
}

fn set_header(mut req: Request, name: &'static str, value: String) -> Request {
    if let Ok(value) = axum::http::HeaderValue::try_from(value) {
        req.headers_mut().insert(name, value);
    }
    req
}

#[tokio::test]
async fn each_refusal_the_daemon_drops_fails_its_own_check() {
    let node = Node::start().await;
    let cases: [(Bend, &str); 3] = [
        (
            |req, port| set_header(req, "host", format!("localhost:{port}")),
            "HTTPS a host that is not the node is refused (421)",
        ),
        (
            |req, port| {
                if req.headers().contains_key("origin") {
                    set_header(req, "origin", format!("https://localhost:{port}"))
                } else {
                    req
                }
            },
            "HTTPS a sign-in from another origin is refused (403)",
        ),
        (
            |mut req, _| {
                if req.uri().path() == "/api/hub" {
                    *req.uri_mut() = "/api/setup".parse().unwrap();
                }
                req
            },
            "HTTPS /api/hub without a session is refused (401)",
        ),
    ];
    for (bend, check) in cases {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let https = listener.local_addr().unwrap();
        bent(&node, listener, https.port(), bend);
        let plain_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let plain = plain_listener.local_addr().unwrap();
        plain_to(&node, plain_listener, https.port());
        let report = smoke::probe(https, plain, Some(&node.scratch.0), None).await;
        assert_eq!(failed(&report), [check], "{:#?}", report.lines());
    }
    node.stop().await;
}

#[tokio::test]
async fn a_redirect_to_another_port_fails_the_redirect_check() {
    // Verifier finding I1 (PR #208, extra pass 1): the plain listener's
    // redirect names the node's HTTPS port; probed at another port serving
    // the same API, the redirect no longer leads there and must fail.
    let node = Node::start().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let https = listener.local_addr().unwrap();
    bent(&node, listener, https.port(), |req, _| req);
    let report = smoke::probe(https, node.plain, Some(&node.scratch.0), None).await;
    assert_eq!(
        failed(&report),
        ["plain /api/status is not served in the clear (redirect to HTTPS)"],
        "{:#?}",
        report.lines()
    );
    node.stop().await;
}
