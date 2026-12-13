//! B0.4: every API route declares who may call it, and one check enforces
//! the table before any handler runs (register EXEC-02, EXEC-05).
//!
//! Two halves. Through `guarded`, the API's own checks around handlers that
//! check nothing themselves: a route that is not declared, a method that is
//! not, and each level of access, with the handler's run observed. Through
//! the real server, the pinned route surface, and a sweep of every declared
//! route in several spellings, each answered as declared or not at all.
//! Record: docs/build-records/2026-12-10-b0-4-route-policy.md

mod common;

// The tests sit in a `#[cfg(test)]` module so that clippy.toml's
// `allow-unwrap-in-tests` covers their helpers too, with no `#[allow]` (the
// debt ratchet counts those).
#[cfg(test)]
mod route_policy {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::common::{Node, PASSWORD, Req, Scratch, boot_only, claim, ok};
    use axum::Router;
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use axum::routing::{get, post, put};
    use http_body_util::BodyExt;
    use rikuri_control::access::{Access, ROUTES};
    use rikuri_control::{App, Peer, api_router, guarded, owner};
    use secrecy::ExposeSecret;
    use serde_json::json;
    use tower::ServiceExt;

    const LAN_PEER: &str = "192.168.1.20:50000";
    const LOOPBACK_PEER: &str = "127.0.0.1:50000";

    /// A handler that checks nothing and counts its runs.
    fn counting(
        runs: &Arc<AtomicUsize>,
    ) -> impl Fn() -> std::future::Ready<&'static str> + Clone + use<> {
        let runs = runs.clone();
        move || {
            runs.fetch_add(1, Ordering::SeqCst);
            std::future::ready("ran")
        }
    }

    struct Call<'a> {
        method: &'a str,
        path: &'a str,
        peer: &'a str,
        cookie: Option<&'a str>,
        csrf: Option<&'a str>,
        step_up: Option<&'a str>,
        body: Option<serde_json::Value>,
    }

    impl<'a> Call<'a> {
        fn new(method: &'a str, path: &'a str) -> Self {
            Call {
                method,
                path,
                peer: LAN_PEER,
                cookie: None,
                csrf: None,
                step_up: None,
                body: None,
            }
        }
    }

    async fn send(router: Router, call: Call<'_>) -> (StatusCode, String) {
        let mut request = Request::builder()
            .method(call.method)
            .uri(call.path)
            .header(header::HOST, "localhost")
            .header(header::ORIGIN, "https://localhost");
        if let Some(cookie) = call.cookie {
            request = request.header(header::COOKIE, format!("rikuri_session={cookie}"));
        }
        if let Some(csrf) = call.csrf {
            request = request.header("x-csrf-token", csrf);
        }
        if let Some(token) = call.step_up {
            request = request.header("x-step-up", token);
        }
        let body = match call.body {
            Some(json) => {
                request = request.header(header::CONTENT_TYPE, "application/json");
                Body::from(json.to_string())
            }
            None => Body::empty(),
        };
        let mut request = request.body(body).unwrap();
        request
            .extensions_mut()
            .insert(Peer(call.peer.parse().unwrap()));
        let response = router.oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8_lossy(&bytes).into_owned())
    }

    /// A session opened straight in the store: (cookie, CSRF token).
    fn session(app: &App) -> (String, String) {
        let now = rikuri_control::status::unix_now().unwrap();
        let (id, record) = app.0.sessions.create(now).unwrap();
        (id.expose_secret().to_owned(), record.csrf)
    }

    #[tokio::test]
    async fn a_route_the_table_does_not_declare_is_refused_and_never_runs() {
        let scratch = Scratch::new();
        let booted = boot_only(&scratch);
        let (cookie, csrf) = session(&booted.app);
        let runs = Arc::new(AtomicUsize::new(0));
        let router = || {
            guarded(
                Router::new()
                    .route("/api/extra", get(counting(&runs)).post(counting(&runs)))
                    .route("/api/Hub", get(counting(&runs))),
                booted.app.clone(),
            )
        };
        for (method, path) in [
            ("GET", "/api/extra"),
            ("POST", "/api/extra"),
            ("GET", "/api/Hub"),
        ] {
            for signed_in in [false, true] {
                let mut call = Call::new(method, path);
                call.peer = LOOPBACK_PEER;
                if signed_in {
                    call.cookie = Some(&cookie);
                    call.csrf = Some(&csrf);
                }
                let (status, body) = send(router(), call).await;
                assert_eq!(
                    status,
                    StatusCode::NOT_FOUND,
                    "{method} {path} signed in {signed_in}: {body}"
                );
            }
        }
        assert_eq!(runs.load(Ordering::SeqCst), 0, "no undeclared handler ran");
    }

    #[tokio::test]
    async fn a_method_a_declared_path_does_not_declare_is_refused_and_never_runs() {
        let scratch = Scratch::new();
        let booted = boot_only(&scratch);
        let (cookie, csrf) = session(&booted.app);
        let declared = Arc::new(AtomicUsize::new(0));
        let extra = Arc::new(AtomicUsize::new(0));
        let router = || {
            guarded(
                Router::new()
                    .route(
                        "/api/setup",
                        get(counting(&declared)).post(counting(&extra)),
                    )
                    .route(
                        "/api/hub",
                        get(counting(&declared))
                            .put(counting(&extra))
                            .delete(counting(&extra)),
                    ),
                booted.app.clone(),
            )
        };
        for (method, path) in [
            ("POST", "/api/setup"),
            ("PUT", "/api/hub"),
            ("DELETE", "/api/hub"),
        ] {
            let mut call = Call::new(method, path);
            call.cookie = Some(&cookie);
            call.csrf = Some(&csrf);
            let (status, body) = send(router(), call).await;
            assert_eq!(
                status,
                StatusCode::METHOD_NOT_ALLOWED,
                "{method} {path}: {body}"
            );
        }
        assert_eq!(extra.load(Ordering::SeqCst), 0, "no undeclared method ran");
        // The declared methods still run.
        let (status, _) = send(router(), Call::new("GET", "/api/setup")).await;
        assert_eq!(status, StatusCode::OK);
        let mut call = Call::new("GET", "/api/hub");
        call.cookie = Some(&cookie);
        let (status, _) = send(router(), call).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(declared.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_refused_method_names_the_declared_ones_in_allow() {
        let scratch = Scratch::new();
        let booted = boot_only(&scratch);
        let runs = Arc::new(AtomicUsize::new(0));
        let router = guarded(
            Router::new().route(
                "/api/session",
                get(counting(&runs))
                    .post(counting(&runs))
                    .delete(counting(&runs))
                    .put(counting(&runs)),
            ),
            booted.app.clone(),
        );
        let mut request = Request::builder()
            .method("PUT")
            .uri("/api/session")
            .header(header::HOST, "localhost")
            .header(header::ORIGIN, "https://localhost")
            .body(Body::empty())
            .unwrap();
        request
            .extensions_mut()
            .insert(Peer(LOOPBACK_PEER.parse().unwrap()));
        let response = router.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(response.headers()[header::ALLOW], "POST, GET, DELETE");
        assert_eq!(runs.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn an_owner_route_whose_handler_checks_nothing_still_needs_a_session() {
        let scratch = Scratch::new();
        let booted = boot_only(&scratch);
        let (cookie, csrf) = session(&booted.app);
        let runs = Arc::new(AtomicUsize::new(0));
        let router = || {
            guarded(
                Router::new()
                    .route("/api/hub", get(counting(&runs)))
                    .route("/api/node/name", put(counting(&runs)))
                    .route("/api/step-up", post(counting(&runs))),
                booted.app.clone(),
            )
        };
        // No session, or one that is not a session: refused.
        for (method, path) in [
            ("GET", "/api/hub"),
            ("PUT", "/api/node/name"),
            ("POST", "/api/step-up"),
        ] {
            for cookie in [None, Some("not-a-session")] {
                let mut call = Call::new(method, path);
                call.peer = LOOPBACK_PEER;
                call.cookie = cookie;
                call.csrf = Some(&csrf);
                let (status, body) = send(router(), call).await;
                assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {path}: {body}");
            }
            // A mutation with the session but without its CSRF token, or with
            // another: refused.
            if method != "GET" {
                for csrf in [None, Some("wrong")] {
                    let mut call = Call::new(method, path);
                    call.cookie = Some(&cookie);
                    call.csrf = csrf;
                    let (status, body) = send(router(), call).await;
                    assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}: {body}");
                }
            }
        }
        assert_eq!(runs.load(Ordering::SeqCst), 0, "nothing ran unsigned");
        // A GET needs no CSRF token; a mutation runs with it.
        let mut call = Call::new("GET", "/api/hub");
        call.cookie = Some(&cookie);
        assert_eq!(send(router(), call).await.0, StatusCode::OK);
        for (method, path) in [("PUT", "/api/node/name"), ("POST", "/api/step-up")] {
            let mut call = Call::new(method, path);
            call.cookie = Some(&cookie);
            call.csrf = Some(&csrf);
            assert_eq!(
                send(router(), call).await.0,
                StatusCode::OK,
                "{method} {path}"
            );
        }
        assert_eq!(runs.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn the_status_route_is_open_to_loopback_and_needs_a_session_from_anyone_else() {
        let scratch = Scratch::new();
        let booted = boot_only(&scratch);
        let (cookie, _) = session(&booted.app);
        let runs = Arc::new(AtomicUsize::new(0));
        let router = || {
            guarded(
                Router::new().route("/api/status", get(counting(&runs))),
                booted.app.clone(),
            )
        };
        let (status, body) = send(router(), Call::new("GET", "/api/status")).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
        assert_eq!(runs.load(Ordering::SeqCst), 0);
        let mut call = Call::new("GET", "/api/status");
        call.peer = LOOPBACK_PEER;
        assert_eq!(send(router(), call).await.0, StatusCode::OK);
        let mut call = Call::new("GET", "/api/status");
        call.cookie = Some(&cookie);
        assert_eq!(send(router(), call).await.0, StatusCode::OK);
        assert_eq!(runs.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_stepped_up_route_whose_handler_checks_nothing_still_needs_the_step_up() {
        let scratch = Scratch::new();
        let booted = boot_only(&scratch);
        let app = booted.app.clone();
        let now = rikuri_control::status::unix_now().unwrap();
        owner::set_password(&app.0.dir, PASSWORD, now).unwrap();
        let (cookie, csrf) = session(&app);
        let runs = Arc::new(AtomicUsize::new(0));
        let router = || {
            guarded(
                Router::new().route("/api/owner/password", put(counting(&runs))),
                app.clone(),
            )
        };
        // A real step-up, through the real route, for `action`.
        let step_up = |method: &'static str, path: &'static str| {
            let app = app.clone();
            let (cookie, csrf) = (cookie.clone(), csrf.clone());
            async move {
                let mut call = Call::new("POST", "/api/step-up");
                call.cookie = Some(&cookie);
                call.csrf = Some(&csrf);
                call.body = Some(json!({ "password": PASSWORD, "method": method, "path": path }));
                let (status, body) = send(api_router(app), call).await;
                assert_eq!(status, StatusCode::CREATED, "{body}");
                serde_json::from_str::<serde_json::Value>(&body).unwrap()["token"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            }
        };
        let other = step_up("PUT", "/api/node/name").await;
        let right = step_up("PUT", "/api/owner/password").await;
        for (label, token) in [
            ("no token", None),
            ("a made-up token", Some("not-a-token")),
            ("a token for another action", Some(other.as_str())),
        ] {
            let mut call = Call::new("PUT", "/api/owner/password");
            call.cookie = Some(&cookie);
            call.csrf = Some(&csrf);
            call.step_up = token;
            let (status, body) = send(router(), call).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{label}: {body}");
        }
        // The right token, but no CSRF token, or no session: refused first.
        let mut call = Call::new("PUT", "/api/owner/password");
        call.cookie = Some(&cookie);
        call.step_up = Some(&right);
        assert_eq!(send(router(), call).await.0, StatusCode::FORBIDDEN);
        let mut call = Call::new("PUT", "/api/owner/password");
        call.csrf = Some(&csrf);
        call.step_up = Some(&right);
        assert_eq!(send(router(), call).await.0, StatusCode::UNAUTHORIZED);
        // Another session's right token: refused, and burned, as `consume`
        // burns a token presented where it is not good (EXEC-03).
        let (cookie_b, csrf_b) = session(&app);
        let mut call = Call::new("PUT", "/api/owner/password");
        call.cookie = Some(&cookie_b);
        call.csrf = Some(&csrf_b);
        call.step_up = Some(&right);
        assert_eq!(send(router(), call).await.0, StatusCode::FORBIDDEN);
        let mut call = Call::new("PUT", "/api/owner/password");
        call.cookie = Some(&cookie);
        call.csrf = Some(&csrf);
        call.step_up = Some(&right);
        let (status, body) = send(router(), call).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "burned: {body}");
        assert_eq!(
            runs.load(Ordering::SeqCst),
            0,
            "nothing ran without the step-up"
        );
        let right = step_up("PUT", "/api/owner/password").await;
        let mut call = Call::new("PUT", "/api/owner/password");
        call.cookie = Some(&cookie);
        call.csrf = Some(&csrf);
        call.step_up = Some(&right);
        let (status, body) = send(router(), call).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }

    // ---- the real server ------------------------------------------------------

    /// EXEC-05: the API's exact route surface. A route added, removed or moved to
    /// another level fails here, and must be declared on purpose.
    #[test]
    fn the_route_surface_is_pinned() {
        let surface: Vec<(&str, &str, Access)> = ROUTES
            .iter()
            .map(|r| (r.method, r.path, r.access))
            .collect();
        assert_eq!(
            surface,
            vec![
                ("GET", "/api/setup", Access::Anyone),
                ("POST", "/api/claim", Access::Anyone),
                ("POST", "/api/session", Access::Anyone),
                ("GET", "/api/session", Access::Owner),
                ("DELETE", "/api/session", Access::Owner),
                ("POST", "/api/step-up", Access::Owner),
                ("PUT", "/api/owner/password", Access::OwnerSteppedUp),
                ("GET", "/api/status", Access::LoopbackOrOwner),
                ("GET", "/api/hub", Access::Owner),
                ("PUT", "/api/node/name", Access::Owner),
                ("GET", "/api/node/name/suggestion", Access::Owner),
                ("POST", "/api/household/join", Access::OwnerSteppedUp),
                ("GET", "/api/household/join", Access::Owner),
                ("POST", "/api/household/join/answer", Access::Owner),
                ("GET", "/api/household", Access::Owner),
                ("POST", "/api/household/ticket", Access::Owner),
                ("POST", "/api/session/ticket", Access::Anyone),
            ]
        );
    }

    /// Spellings of `path` the router must not treat as `path`.
    fn spellings(path: &str) -> Vec<String> {
        let tail = path.strip_prefix("/api/").unwrap();
        let first = tail.chars().next().unwrap();
        let rest = &tail[first.len_utf8()..];
        vec![
            path.to_ascii_uppercase(),
            format!("/api/{}{rest}", first.to_ascii_uppercase()),
            format!("/API/{tail}"),
            format!("{path}/"),
            format!("/api/%{:02X}{rest}", first as u32),
            format!("/api/%{:02x}{rest}", first as u32),
            format!("/api/x/../{tail}"),
            format!("/api/./{tail}"),
            format!("/api//{tail}"),
            format!("/api/{tail}%2F"),
            format!("/api/{tail}/."),
            format!("/api%2F{tail}"),
        ]
    }

    fn request(method: &'static str, path: &str) -> Req {
        let req = Req::new(method, path).origin();
        if method == "GET" {
            req
        } else {
            req.json(json!({}))
        }
    }

    fn method_name(m: &str) -> &'static str {
        match m {
            "GET" => "GET",
            "POST" => "POST",
            "PUT" => "PUT",
            "DELETE" => "DELETE",
            "PATCH" => "PATCH",
            "HEAD" => "HEAD",
            other => panic!("{other}"),
        }
    }

    /// Every declared route, in its own spelling and in each other one, without
    /// a session and with one (but never with the CSRF token, so nothing
    /// changes): the own spelling answers as declared; every other spelling is
    /// the router's 404, or exactly the own spelling's answer.
    #[tokio::test]
    async fn every_declared_route_answers_as_declared_in_every_spelling() {
        let node = Node::start().await;
        let claimed = claim(&node, PASSWORD).await;
        assert_eq!(claimed.status, 201, "{}", claimed.body);
        let cookie = claimed.session_cookie();
        for route in ROUTES {
            let method = method_name(route.method);
            let mutation = method != "GET";
            let anon = ok(&node, request(method, route.path)).await;
            let signed = ok(&node, request(method, route.path).cookie(&cookie)).await;
            match route.access {
                Access::Anyone => {
                    assert!(
                        ![401, 403, 404, 405].contains(&anon.status),
                        "{method} {}: {} {}",
                        route.path,
                        anon.status,
                        anon.body
                    );
                }
                // The test client connects from loopback.
                Access::LoopbackOrOwner => assert_eq!(anon.status, 200, "{}", anon.body),
                Access::Owner | Access::OwnerSteppedUp => {
                    assert_eq!(anon.status, 401, "{method} {}: {}", route.path, anon.body);
                    if mutation {
                        assert_eq!(
                            signed.status, 403,
                            "{method} {}: {}",
                            route.path, signed.body
                        );
                        assert_eq!(signed.json()["error"], "csrf token missing or wrong");
                    } else {
                        assert!(
                            ![401, 403, 404, 405].contains(&signed.status),
                            "{method} {}: {} {}",
                            route.path,
                            signed.status,
                            signed.body
                        );
                    }
                }
            }
            for spelled in spellings(route.path) {
                for (label, own, req) in [
                    ("anon", &anon, request(method, &spelled)),
                    ("signed", &signed, request(method, &spelled).cookie(&cookie)),
                ] {
                    let got = ok(&node, req).await;
                    assert!(
                        got.status == 404 || (got.status == own.status && got.body == own.body),
                        "{method} {spelled} ({label}): {} {} (own spelling: {} {})",
                        got.status,
                        got.body,
                        own.status,
                        own.body
                    );
                }
            }
            // Every method the table does not declare at this path: 405.
            // HEAD too: the API declares exact methods, and axum's automatic
            // HEAD for a GET route is not one of them (B0.4).
            for other in ["GET", "HEAD", "POST", "PUT", "DELETE", "PATCH"] {
                if ROUTES
                    .iter()
                    .any(|r| r.path == route.path && r.method == other)
                {
                    continue;
                }
                let got = ok(&node, request(other, route.path).cookie(&cookie)).await;
                assert_eq!(got.status, 405, "{other} {}: {}", route.path, got.body);
            }
        }
        // The session survived the sweep: nothing signed it out.
        let me = ok(&node, Req::get("/api/session").cookie(&cookie)).await;
        assert_eq!(me.status, 200, "{}", me.body);
        node.stop().await;
    }
}
