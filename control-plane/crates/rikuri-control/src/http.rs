//! The HTTP surface. Two routers: the API, served over TLS by `serve`, and the
//! plain router, which serves only the CA certificate and a redirect to HTTPS
//! (D10: the first screen, reached over plain HTTP, offers the certificate).
//! Every request's `Host` must be this node (421 otherwise); every mutation's
//! `Origin` too (403); every API response is `no-store`. Who may call each
//! API route is declared in `access::ROUTES` and enforced by one check,
//! `access_check`, before any handler runs (B0.4): the handlers that need a
//! session take the one it verified, `Extension<Authenticated>`.
//!
//! Routes: `GET /api/setup` (public: claimed or not, the claim's state, the
//! CA's fingerprint); `POST /api/claim` (the code and the first password);
//! `POST`, `GET`, `DELETE /api/session` (sign in, read, sign out);
//! `POST /api/step-up` (the password again, for one action); `PUT
//! /api/owner/password` (needs a step-up); `GET /api/status` (open to a
//! loopback peer, a session for anyone else); `GET /api/hub` (5c.4a: the
//! node's UUID and what setup still needs, for a session only); `PUT
//! /api/node/name` (5c.4b-1: renames the node, for a session with its CSRF
//! token; the names the checks use and the certificate follow at once);
//! `POST /api/household/join` (household task 3: adding a node at a typed
//! LAN address with the code its screen shows, behind a step-up), `GET
//! /api/household/join` (where it stands) and `POST
//! /api/household/join/answer` (the owner's answer to the 6-digit check).

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::extract::{DefaultBodyLimit, Extension, MatchedPath, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use secrecy::{ExposeSecret, SecretBox};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use tokio::sync::watch;
use tracing::{error, info, warn};

use crate::access::{self, Access, Lookup};
use crate::address::Follower;
use crate::claim::{self, Attempt, ClaimState};
use crate::clock::{Floor, Reading};
use crate::front_page::{self, HouseholdReport};
use crate::hosting;
use crate::hostname::{self, NodeName};
use crate::hub;
use crate::join::Code;
use crate::join_host::{self, HostJoins, HostState};
use crate::limiter::{self, Gate, Limiter};
use crate::message::Refused;
use crate::names;
use crate::node_id;
use crate::owner;
use crate::pass;
use crate::password::{self, PolicyError};
use crate::peer_link::{PeerDesk, PeerError};
use crate::restart;
use crate::session::{self, Record, Store};
use crate::state::StateDir;
use crate::status::{self, Started};
use crate::stepup::{self, Action, Grants};
use crate::ticket::{self, TicketError};
use crate::trust;
use crate::ui;

/// JSON bodies above this are refused before they are read.
pub const BODY_LIMIT: usize = 16 * 1024;
/// Wrong passwords before the sign-in limiter starts delaying, and its cap;
/// step-up's limiter has the same.
pub const SIGNIN_DELAY_AFTER: u32 = 5;
pub const SIGNIN_DELAY_CAP: Duration = Duration::from_secs(300);

/// The peer's address, attached to every request by the accept loop.
#[derive(Clone, Copy, Debug)]
pub struct Peer(pub SocketAddr);

pub struct Inner {
    pub started: Started,
    pub dir: StateDir,
    /// The names in force and the certificate, followed (5c.4b-1).
    pub follower: Arc<Follower>,
    pub sessions: Store,
    pub ca_pem: String,
    pub ca_fingerprint: String,
    /// Where the node's name is read (5c.4a; `Config`).
    pub hostname_file: PathBuf,
    /// Where hostnamed is asked to rename the node (5c.4b-1; `Config`).
    pub bus_socket: PathBuf,
    /// Where why the node last restarted is read (D22; `Config`).
    pub restart_file: PathBuf,
    /// The latest time the node has seen: every time-based check reads the
    /// clock through it (#186 H6).
    clock: Floor,
    /// The clock itself: the system's, or a test's (`boot::boot_with_clock`).
    read_clock: fn() -> Option<u64>,
    /// Held for a whole rename: the bus's call, the names and the
    /// certificate, one rename at a time.
    rename_lock: tokio::sync::Mutex<()>,
    /// Held for a whole suggestion: one at a time, any other refused at once
    /// (the owner's choice), so no request waits in line.
    suggest_lock: tokio::sync::Mutex<()>,
    /// Held for the whole of a claim attempt, so claims are judged one at a
    /// time and the limiter's count is exact.
    claim_limiter: tokio::sync::Mutex<Limiter>,
    /// The same for sign-in: every password try without a sign-in pass passes
    /// here; anyone on the network can fill it (#186 H7: the pass gets past).
    signin_limiter: tokio::sync::Mutex<Limiter>,
    /// Step-up's own (#186 H7): only a signed-in caller reaches it.
    stepup_limiter: tokio::sync::Mutex<Limiter>,
    grants: Mutex<Grants>,
    /// Household task 3: adding a node from this node's page, one attempt
    /// at a time.
    joins: Arc<HostJoins>,
    /// Household task 4: whether this node hosts `rikuri.local`, given by
    /// the loop that hosts it (`host_loop.rs`); unset, it never does.
    front_door: OnceLock<watch::Receiver<bool>>,
    /// Household task 4: what this node heard from the household's other
    /// nodes, for the front door's page (P3); unset, that page is refused.
    peers: OnceLock<Arc<PeerDesk>>,
}

#[derive(Clone)]
pub struct App(pub Arc<Inner>);

impl App {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        started: Started,
        dir: StateDir,
        follower: Arc<Follower>,
        sessions: Store,
        ca_pem: String,
        ca_fingerprint: String,
        claim_wrong_tries: u32,
        hostname_file: PathBuf,
        bus_socket: PathBuf,
        restart_file: PathBuf,
        clock: Floor,
        read_clock: fn() -> Option<u64>,
    ) -> Self {
        let mut claim_limiter = Limiter::new(claim::DELAY_AFTER, claim::DELAY_CAP);
        claim_limiter.sync(claim_wrong_tries);
        let joins = HostJoins::for_node(dir.clone(), hostname_file.clone(), read_clock);
        App(Arc::new(Inner {
            started,
            dir,
            follower,
            sessions,
            ca_pem,
            ca_fingerprint,
            hostname_file,
            bus_socket,
            restart_file,
            clock,
            read_clock,
            rename_lock: tokio::sync::Mutex::new(()),
            suggest_lock: tokio::sync::Mutex::new(()),
            claim_limiter: tokio::sync::Mutex::new(claim_limiter),
            signin_limiter: tokio::sync::Mutex::new(Limiter::new(
                SIGNIN_DELAY_AFTER,
                SIGNIN_DELAY_CAP,
            )),
            stepup_limiter: tokio::sync::Mutex::new(Limiter::new(
                SIGNIN_DELAY_AFTER,
                SIGNIN_DELAY_CAP,
            )),
            grants: Mutex::new(Grants::default()),
            joins,
            front_door: OnceLock::new(),
            peers: OnceLock::new(),
        }))
    }

    /// From now on this node admits the household's front door,
    /// `rikuri.local`, while `hosting` says it hosts the name (P3, P8).
    /// Given once; a second call changes nothing and returns false.
    pub fn open_front_door(&self, hosting: watch::Receiver<bool>) -> bool {
        self.0.front_door.set(hosting).is_ok()
    }

    /// From now on `GET /api/household` answers from `desk`: the registry
    /// on disk and the heartbeats its listener records (P3). Given once; a
    /// second call changes nothing and returns false.
    pub fn serve_household(&self, desk: Arc<PeerDesk>) -> bool {
        self.0.peers.set(desk).is_ok()
    }

    /// Whether this node hosts `rikuri.local` now.
    fn hosts_front_door(&self) -> bool {
        self.0
            .front_door
            .get()
            .is_some_and(|hosting| *hosting.borrow())
    }

    /// The time, read through the floor (#186 H6), or none when the clock
    /// cannot be read or moved back and could not be handled: then nothing
    /// time-based is admitted. A clock moved back revokes every session and
    /// expires an armed claim code before the floor takes the new time, so
    /// nothing it could revive is left; the owner signs in again.
    pub fn clock_now(&self) -> Option<u64> {
        match self.0.clock.read((self.0.read_clock)()) {
            Reading::Now(now) => Some(now),
            Reading::Unreadable => {
                warn!("the clock cannot be read: nothing time-based is admitted");
                None
            }
            Reading::MovedBack { floor, now } => match self.clock_moved_back(now) {
                Ok((revoked, retired)) => {
                    warn!(
                        floor,
                        now,
                        revoked,
                        claim_expired = retired,
                        "the clock moved back: every session revoked and the claim code expired; the owner signs in again"
                    );
                    Some(now)
                }
                Err(e) => {
                    error!(floor, now, error = %e, "the clock moved back and the sessions could not be revoked: nothing time-based is admitted");
                    None
                }
            },
        }
    }

    /// The heartbeat's reading (D22): [`App::clock_now`], then the floor
    /// saved, so the next start, after a reboot too, compares the clock with
    /// it. A floor not saved is logged, and the next beat tries again.
    pub fn clock_tick(&self) -> Option<u64> {
        let now = self.clock_now()?;
        if let Err(e) = self.0.clock.save(&self.0.dir) {
            warn!(error = %e, "the clock floor was not saved: a rollback across a restart could go unseen");
        }
        Some(now)
    }

    fn clock_moved_back(&self, now: u64) -> Result<(usize, bool), String> {
        let revoked = self.0.sessions.revoke_all().map_err(|e| e.to_string())?;
        let retired = claim::expire(&self.0.dir).map_err(|e| e.to_string())?;
        self.0.clock.rebase(now);
        Ok((revoked, retired))
    }
}

/// The API, served over TLS.
pub fn api_router(app: App) -> Router {
    guarded(api_routes(), app)
}

/// The API's routes, each declared in `access::ROUTES`.
fn api_routes() -> Router<App> {
    Router::new()
        .route("/api/setup", get(setup))
        .route("/api/claim", post(claim_handler))
        .route(
            "/api/session",
            post(sign_in).get(session_get).delete(sign_out),
        )
        .route("/api/step-up", post(step_up))
        .route("/api/owner/password", put(change_password))
        .route("/api/status", get(status_handler))
        .route("/api/hub", get(hub_handler))
        .route("/api/node/name", put(rename))
        .route("/api/node/name/suggestion", get(suggestion))
        .route("/api/household/join", post(join_start).get(join_state))
        .route("/api/household/join/answer", post(join_answer))
        .route("/api/household", get(household_handler))
        .route("/api/household/ticket", post(ticket_issue))
        .route("/api/session/ticket", post(sign_in_with_ticket))
}

/// `routes` behind the API's checks, then the secure page: what
/// [`api_router`] serves, with `routes` as the API. Public so that tests can
/// put a route the table does not declare behind the same checks.
pub fn guarded(routes: Router<App>, app: App) -> Router {
    routes
        // B0.4: who may call each route, from `access::ROUTES`, before any
        // handler; a route layer, so a path no route matches stays the
        // router's 404.
        .route_layer(middleware::from_fn_with_state(app.clone(), access_check))
        .layer(middleware::from_fn_with_state(app.clone(), origin_check))
        // The secure page: read-only, so outside the origin check; a POST to
        // it is the method router's 405.
        .merge(ui::secure_routes())
        .layer(middleware::from_fn_with_state(app.clone(), host_check))
        .layer(middleware::map_response(no_store))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .with_state(app)
}

/// The plain listener's router: the CA certificate, the certificate screen
/// and its files, and a redirect for everything else. No API route exists
/// here by construction. The redirect names `https_port`, the port the HTTPS
/// listener is bound to: the caller passes the bound one, never the
/// configured one, which may be 0 (the system's choice).
pub fn plain_router(app: App, https_port: u16) -> Router {
    Router::new()
        .route("/ca.crt", get(ca_certificate))
        .merge(ui::plain_routes())
        .fallback(move |req: Request| redirect_to_https(https_port, req))
        .layer(middleware::from_fn_with_state(app.clone(), host_check))
        .with_state(app)
}

// ---- refusals ------------------------------------------------------------

enum Refusal {
    Status(StatusCode, String),
    RetryAfter(u64),
    /// Logged with its detail; the response says only that it failed.
    Internal(String),
}

fn refuse(status: StatusCode, message: &str) -> Refusal {
    Refusal::Status(status, message.to_owned())
}

fn internal(e: impl std::fmt::Display) -> Refusal {
    Refusal::Internal(e.to_string())
}

fn policy_refusal(e: PolicyError) -> Refusal {
    Refusal::Status(StatusCode::UNPROCESSABLE_ENTITY, e.to_string())
}

// Every refusal's body (5c.3b: the pages read it through its generated
// type). `retry_after_seconds` only on a 429, as before.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
struct ErrorReply {
    error: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    retry_after_seconds: Option<u64>,
}

impl ErrorReply {
    fn new(error: impl Into<String>) -> Json<Self> {
        Json(Self {
            error: error.into(),
            retry_after_seconds: None,
        })
    }
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        match self {
            Refusal::Status(status, message) => (status, ErrorReply::new(message)).into_response(),
            Refusal::RetryAfter(seconds) => (
                StatusCode::TOO_MANY_REQUESTS,
                [(header::RETRY_AFTER, seconds.to_string())],
                Json(ErrorReply {
                    error: "too many tries".to_owned(),
                    retry_after_seconds: Some(seconds),
                }),
            )
                .into_response(),
            Refusal::Internal(detail) => {
                error!(error = %detail, "request failed");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    ErrorReply::new("internal error"),
                )
                    .into_response()
            }
        }
    }
}

// ---- middleware ----------------------------------------------------------

fn header_str(headers: &HeaderMap, name: header::HeaderName) -> Option<&str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

fn peer_class(req: &Request) -> String {
    req.extensions().get::<Peer>().map_or_else(
        || "unknown".to_owned(),
        |Peer(addr)| trust::classify(addr.ip()).to_string(),
    )
}

async fn host_check(State(app): State<App>, req: Request, next: Next) -> Response {
    let allowed = header_str(req.headers(), header::HOST).is_some_and(|h| {
        app.0.follower.names().host_allowed(h)
            || (names::is_front_door(h) && app.hosts_front_door())
    });
    if !allowed {
        warn!(peer = %peer_class(&req), "request for a host that is not this node refused");
        // Household task 4: the connection ends with the refusal, so a
        // browser that kept it after `rikuri.local` moved asks the name
        // afresh on its next try, rather than this node again (P3, P8).
        let mut refused =
            refuse(StatusCode::MISDIRECTED_REQUEST, "host is not this node").into_response();
        refused
            .headers_mut()
            .insert(header::CONNECTION, HeaderValue::from_static("close"));
        return refused;
    }
    next.run(req).await
}

async fn origin_check(State(app): State<App>, req: Request, next: Next) -> Response {
    if is_mutation(req.method()) {
        let allowed = header_str(req.headers(), header::ORIGIN).is_some_and(|o| {
            app.0.follower.names().origin_allowed(o)
                || (names::origin_is_front_door(o) && app.hosts_front_door())
        });
        if !allowed {
            warn!(peer = %peer_class(&req), "mutation from an origin that is not this node refused");
            return refuse(StatusCode::FORBIDDEN, "origin is not this node").into_response();
        }
    }
    next.run(req).await
}

fn is_mutation(method: &Method) -> bool {
    matches!(
        *method,
        Method::POST | Method::PUT | Method::DELETE | Method::PATCH
    )
}

/// B0.4: the one access check. The router's matched path and the method
/// look up `access::ROUTES`; what the table does not declare is refused, and
/// what it declares is admitted only with the access it names. The session
/// it verified goes to the handler as `Extension<Authenticated>`.
async fn access_check(State(app): State<App>, mut req: Request, next: Next) -> Response {
    // Always set by the router for a route layer; a request without one is
    // looked up as the empty path, which nothing declares.
    let path = req
        .extensions()
        .get::<MatchedPath>()
        .map(|p| p.as_str().to_owned())
        .unwrap_or_default();
    let access = match access::lookup(req.method().as_str(), &path) {
        Lookup::Declared(access) => access,
        Lookup::MethodNotDeclared => {
            warn!(method = %req.method(), path, "a method the route does not declare refused");
            let allow = access::methods_at(&path).join(", ");
            let mut response =
                refuse(StatusCode::METHOD_NOT_ALLOWED, "method not allowed").into_response();
            if let Ok(value) = HeaderValue::from_str(&allow) {
                response.headers_mut().insert(header::ALLOW, value);
            }
            return response;
        }
        Lookup::Undeclared => {
            error!(method = %req.method(), path, "a route the access table does not declare refused");
            return refuse(StatusCode::NOT_FOUND, "no such route").into_response();
        }
    };
    match admit(&app, access, &req, &path) {
        Ok(Some(auth)) => {
            req.extensions_mut().insert(auth);
        }
        Ok(None) => {}
        Err(refusal) => return refusal.into_response(),
    }
    next.run(req).await
}

/// Whether `req` has the access `access`; the session behind it when one
/// was verified.
fn admit(
    app: &App,
    access: Access,
    req: &Request,
    path: &str,
) -> Result<Option<Authenticated>, Refusal> {
    let headers = req.headers();
    match access {
        Access::Anyone => Ok(None),
        Access::LoopbackOrOwner => {
            let loopback = req
                .extensions()
                .get::<Peer>()
                .is_some_and(|Peer(addr)| trust::classify(addr.ip()).is_loopback());
            if loopback {
                Ok(None)
            } else {
                authenticate(app, headers).map(Some)
            }
        }
        Access::Owner | Access::OwnerSteppedUp => {
            let auth = authenticate(app, headers)?;
            if is_mutation(req.method()) {
                csrf_check(&auth, headers)?;
            }
            if access == Access::OwnerSteppedUp {
                step_up_check(app, &auth, headers, req.method().as_str(), path)?;
            }
            Ok(Some(auth))
        }
    }
}

/// A live step-up token for exactly this method, path and session, looked
/// at, not consumed: the handler consumes it after its own checks, as
/// before. A token that is not good here is burned now, as `consume` burns
/// a token presented at the wrong route (EXEC-03).
fn step_up_check(
    app: &App,
    auth: &Authenticated,
    headers: &HeaderMap,
    method: &str,
    path: &str,
) -> Result<(), Refusal> {
    let token = headers
        .get(stepup::HEADER)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let action = Action::normalize(method, path);
    let mut grants = app
        .0
        .grants
        .lock()
        .map_err(|_| internal("step-up grants unavailable"))?;
    let now = Instant::now();
    if grants.valid(token, &action, &auth.record.id_sha256, now) {
        return Ok(());
    }
    grants.consume(token, &action, &auth.record.id_sha256, now);
    warn!(method, path, "refused: no step-up for this action");
    Err(refuse(StatusCode::FORBIDDEN, "step-up required"))
}

/// `no-store` on everything the TLS listener sends, refusals included,
/// unless the response set its own: only the setup pages' files do.
async fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    response
}

// ---- sessions ------------------------------------------------------------

fn now_unix(app: &App) -> Result<u64, Refusal> {
    app.clock_now().ok_or_else(|| {
        refuse(
            StatusCode::SERVICE_UNAVAILABLE,
            "the node's clock cannot be trusted",
        )
    })
}

/// A session the access check verified, handed to the handler.
#[derive(Clone)]
struct Authenticated {
    id: String,
    record: Record,
}

/// The session behind the request's cookie, or 401. A sessions file that
/// cannot be read admits nobody.
fn authenticate(app: &App, headers: &HeaderMap) -> Result<Authenticated, Refusal> {
    let id = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find_map(session::cookie_value)
        .ok_or_else(|| refuse(StatusCode::UNAUTHORIZED, "sign-in required"))?;
    match app.0.sessions.verify(id, now_unix(app)?) {
        Ok(Some(record)) => Ok(Authenticated {
            id: id.to_owned(),
            record,
        }),
        Ok(None) => Err(refuse(StatusCode::UNAUTHORIZED, "sign-in required")),
        Err(e) => {
            warn!(error = %e, "sessions unreadable: admitting nobody");
            Err(refuse(StatusCode::UNAUTHORIZED, "sign-in required"))
        }
    }
}

fn csrf_check(auth: &Authenticated, headers: &HeaderMap) -> Result<(), Refusal> {
    let presented = headers
        .get(session::CSRF_HEADER)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if bool::from(presented.as_bytes().ct_eq(auth.record.csrf.as_bytes())) {
        Ok(())
    } else {
        Err(refuse(StatusCode::FORBIDDEN, "csrf token missing or wrong"))
    }
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
struct SessionOpened {
    csrf_token: String,
    issued_unix: u64,
    expires_unix: u64,
}

fn open_session(app: &App, now_unix: u64) -> Result<Response, Refusal> {
    let (id, record) = app.0.sessions.create(now_unix).map_err(internal)?;
    let cookie =
        HeaderValue::from_str(&session::set_cookie(id.expose_secret())).map_err(internal)?;
    let body = SessionOpened {
        csrf_token: record.csrf,
        issued_unix: record.issued_unix,
        expires_unix: record.expires_unix,
    };
    Ok((
        StatusCode::CREATED,
        [(header::SET_COOKIE, cookie)],
        Json(body),
    )
        .into_response())
}

async fn verify_owner_password(app: &App, password: SecretBox<String>) -> Result<bool, Refusal> {
    let dir = app.0.dir.clone();
    tokio::task::spawn_blocking(move || owner::verify_password(&dir, password.expose_secret()))
        .await
        .map_err(internal)?
        .map_err(internal)
}

// ---- handlers: setup and claim ------------------------------------------

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
enum SetupClaim {
    Done,
    Armed,
    Expired,
    Retired,
    Unarmed,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
struct SetupReport {
    claimed: bool,
    claim: SetupClaim,
    ca_fingerprint_sha256: String,
    names: Vec<String>,
}

async fn setup(State(app): State<App>) -> Result<Json<SetupReport>, Refusal> {
    let dir = &app.0.dir;
    let claimed = owner::exists(dir);
    let claim = if claimed {
        SetupClaim::Done
    } else {
        // The clock first: a rollback it finds retires the claim on disk.
        let now = now_unix(&app)?;
        match claim::load(dir).map_err(internal)? {
            Some(file) => match file.state(now) {
                ClaimState::Armed => SetupClaim::Armed,
                ClaimState::Expired => SetupClaim::Expired,
                ClaimState::Retired => SetupClaim::Retired,
            },
            None => SetupClaim::Unarmed,
        }
    };
    Ok(Json(SetupReport {
        claimed,
        claim,
        ca_fingerprint_sha256: app.0.ca_fingerprint.clone(),
        names: app
            .0
            .follower
            .names()
            .get()
            .iter()
            .map(str::to_owned)
            .collect(),
    }))
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
struct ClaimRequest {
    #[cfg_attr(test, ts(type = "string"))]
    code: SecretBox<String>,
    #[cfg_attr(test, ts(type = "string"))]
    password: SecretBox<String>,
}

async fn claim_handler(
    State(app): State<App>,
    peer: Option<Extension<Peer>>,
    Json(body): Json<ClaimRequest>,
) -> Result<Response, Refusal> {
    let peer = peer.map_or_else(
        || "unknown".to_owned(),
        |Extension(Peer(a))| trust::classify(a.ip()).to_string(),
    );
    let dir = app.0.dir.clone();
    if owner::exists(&dir) {
        return Err(refuse(StatusCode::CONFLICT, "already claimed"));
    }
    // The clock first: a rollback it finds retires the claim on disk.
    let now = now_unix(&app)?;
    let mut limiter = app.0.claim_limiter.lock().await;
    let file = claim::load(&dir).map_err(internal)?;
    limiter.sync(file.as_ref().map_or(0, |f| f.wrong_tries));
    if let Gate::Blocked { retry_after } = limiter.check(Instant::now()) {
        return Err(Refusal::RetryAfter(limiter::retry_after_seconds(
            retry_after,
        )));
    }
    let code = body.code;
    let judged_in = dir.clone();
    let (verdict, _) =
        tokio::task::spawn_blocking(move || claim::attempt(&judged_in, code.expose_secret(), now))
            .await
            .map_err(internal)?
            .map_err(internal)?;
    match verdict {
        Attempt::Refused { counted } => {
            if counted {
                let delay = limiter.record_failure(Instant::now());
                warn!(%peer, failures = limiter.failures(), delay_seconds = delay.as_secs(), "claim refused: wrong code");
            } else {
                warn!(%peer, "claim refused: no armed claim");
            }
            Err(refuse(StatusCode::UNAUTHORIZED, "claim refused"))
        }
        Attempt::Accepted => {
            let password = body.password;
            password::check_policy(password.expose_secret()).map_err(policy_refusal)?;
            // 5c.4a: the node's UUID, before it has an owner: a failure here
            // refuses the claim with nothing changed. Made once; a later
            // call returns the same one.
            node_id::ensure(&dir, now).map_err(internal)?;
            let owner_in = dir.clone();
            // The first owner only (verifier I1, PR #220): a household
            // installed while this claim ran made the owner already, and
            // then this claim sets nothing and opens no session.
            let first = tokio::task::spawn_blocking(move || {
                owner::set_first(&owner_in, password.expose_secret(), now)
            })
            .await
            .map_err(internal)?
            .map_err(internal)?;
            if first == owner::First::AlreadyOwned {
                warn!(%peer, "claim refused: the node joined a household while the claim ran");
                return Err(refuse(StatusCode::CONFLICT, "already claimed"));
            }
            claim::finish(&dir).map_err(internal)?;
            limiter.record_success();
            info!(%peer, "node claimed: the owner's password is set");
            open_session(&app, now)
        }
    }
}

// ---- handlers: sessions --------------------------------------------------

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
struct SignInRequest {
    #[cfg_attr(test, ts(type = "string"))]
    password: SecretBox<String>,
    // The sign-in pass from the node's screen (#186 H7): lifts the wait. A
    // plain comment: ts-rs copies a doc comment into the generated file with
    // a trailing space, which the whitespace check refuses.
    #[serde(default)]
    #[cfg_attr(test, ts(type = "string", optional))]
    pass: Option<SecretBox<String>>,
}

async fn sign_in(
    State(app): State<App>,
    peer: Option<Extension<Peer>>,
    Json(body): Json<SignInRequest>,
) -> Result<Response, Refusal> {
    let peer = peer.map_or_else(
        || "unknown".to_owned(),
        |Extension(Peer(a))| trust::classify(a.ip()).to_string(),
    );
    // Before the password: an untrusted clock refuses every try alike, and
    // says nothing about the password.
    let now = now_unix(&app)?;
    if let Some(pass) = body.pass {
        return sign_in_with_pass(&app, &peer, pass, body.password, now).await;
    }
    let mut limiter = app.0.signin_limiter.lock().await;
    if let Gate::Blocked { retry_after } = limiter.check(Instant::now()) {
        return Err(Refusal::RetryAfter(limiter::retry_after_seconds(
            retry_after,
        )));
    }
    if !verify_owner_password(&app, body.password).await? {
        let delay = limiter.record_failure(Instant::now());
        warn!(%peer, failures = limiter.failures(), delay_seconds = delay.as_secs(), "sign-in refused");
        return Err(refuse(StatusCode::UNAUTHORIZED, "sign-in refused"));
    }
    limiter.record_success();
    info!(%peer, "owner signed in");
    open_session(&app, now)
}

/// Sign-in with the pass from the node's screen (#186 H7): never held by the
/// node-wide limiter, which a peer can fill. A wrong, expired, used or
/// retired pass is refused as a wrong password is, before the password is
/// read, and counts nowhere, so a peer sending passes changes nothing. With
/// the right pass, the try is counted before its password is checked (repair
/// 1, verifier I1), so five tries end the pass whether they come in a row or
/// at once; the right password uses the pass up and clears the wait.
async fn sign_in_with_pass(
    app: &App,
    peer: &str,
    pass: SecretBox<String>,
    password: SecretBox<String>,
    now: u64,
) -> Result<Response, Refusal> {
    let dir = app.0.dir.clone();
    let begun = tokio::task::spawn_blocking(move || pass::begin(&dir, pass.expose_secret(), now))
        .await
        .map_err(internal)?
        .map_err(internal)?;
    let Some(judged) = begun else {
        warn!(%peer, "sign-in refused: not a live sign-in pass");
        return Err(refuse(StatusCode::UNAUTHORIZED, "sign-in refused"));
    };
    if !verify_owner_password(app, password).await? {
        warn!(%peer, tries = judged.wrong_passwords, "sign-in refused: the pass with a wrong password");
        return Err(refuse(StatusCode::UNAUTHORIZED, "sign-in refused"));
    }
    let dir = app.0.dir.clone();
    let finished = tokio::task::spawn_blocking(move || pass::finish(&dir, &judged))
        .await
        .map_err(internal)?
        .map_err(internal)?;
    if !finished {
        warn!(%peer, "sign-in refused: the pass was used or replaced meanwhile");
        return Err(refuse(StatusCode::UNAUTHORIZED, "sign-in refused"));
    }
    app.0.signin_limiter.lock().await.record_success();
    info!(%peer, "owner signed in with the pass from the node's screen");
    open_session(app, now)
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
struct SessionInfo {
    csrf_token: String,
    issued_unix: u64,
    expires_unix: u64,
}

async fn session_get(Extension(auth): Extension<Authenticated>) -> Json<SessionInfo> {
    Json(SessionInfo {
        csrf_token: auth.record.csrf,
        issued_unix: auth.record.issued_unix,
        expires_unix: auth.record.expires_unix,
    })
}

async fn sign_out(
    State(app): State<App>,
    Extension(auth): Extension<Authenticated>,
) -> Result<Response, Refusal> {
    app.0.sessions.revoke(&auth.id).map_err(internal)?;
    let cookie = HeaderValue::from_str(&session::clear_cookie()).map_err(internal)?;
    info!("owner signed out");
    Ok((StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response())
}

// ---- handlers: step-up and the password ---------------------------------

#[derive(Deserialize)]
struct StepUpRequest {
    password: SecretBox<String>,
    method: String,
    path: String,
}

#[derive(Serialize)]
struct StepUpGranted {
    token: String,
    expires_in_seconds: u64,
    bound_to: Action,
}

async fn step_up(
    State(app): State<App>,
    Extension(auth): Extension<Authenticated>,
    Json(body): Json<StepUpRequest>,
) -> Result<(StatusCode, Json<StepUpGranted>), Refusal> {
    // Its own limiter (#186 H7): only a signed-in caller feeds it, so a peer's
    // wrong sign-ins never hold the owner's step-up.
    let mut limiter = app.0.stepup_limiter.lock().await;
    if let Gate::Blocked { retry_after } = limiter.check(Instant::now()) {
        return Err(Refusal::RetryAfter(limiter::retry_after_seconds(
            retry_after,
        )));
    }
    if !verify_owner_password(&app, body.password).await? {
        let delay = limiter.record_failure(Instant::now());
        warn!(
            failures = limiter.failures(),
            delay_seconds = delay.as_secs(),
            "step-up refused: wrong password"
        );
        return Err(refuse(StatusCode::UNAUTHORIZED, "password refused"));
    }
    limiter.record_success();
    drop(limiter);
    let action = Action::normalize(&body.method, &body.path);
    let token = app
        .0
        .grants
        .lock()
        .map_err(|_| internal("step-up grants unavailable"))?
        .issue(action.clone(), &auth.record.id_sha256, Instant::now())
        .map_err(internal)?;
    info!(method = %action.method, path = %action.path, "step-up granted for one action");
    Ok((
        StatusCode::CREATED,
        Json(StepUpGranted {
            token,
            expires_in_seconds: stepup::LIFETIME.as_secs(),
            bound_to: action,
        }),
    ))
}

#[derive(Deserialize)]
struct PasswordChange {
    password: SecretBox<String>,
}

async fn change_password(
    State(app): State<App>,
    Extension(auth): Extension<Authenticated>,
    headers: HeaderMap,
    Json(body): Json<PasswordChange>,
) -> Result<Response, Refusal> {
    // The access check verified the step-up without consuming it; it is
    // consumed here, after the password policy, as before B0.4.
    password::check_policy(body.password.expose_secret()).map_err(policy_refusal)?;
    let token = headers
        .get(stepup::HEADER)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let action = Action::normalize("PUT", "/api/owner/password");
    let granted = app
        .0
        .grants
        .lock()
        .map_err(|_| internal("step-up grants unavailable"))?
        .consume(token, &action, &auth.record.id_sha256, Instant::now());
    if !granted {
        warn!("password change refused: no step-up for this action");
        return Err(refuse(StatusCode::FORBIDDEN, "step-up required"));
    }
    let dir = app.0.dir.clone();
    let now = now_unix(&app)?;
    let password = body.password;
    tokio::task::spawn_blocking(move || owner::set_password(&dir, password.expose_secret(), now))
        .await
        .map_err(internal)?
        .map_err(internal)?;
    let revoked = app
        .0
        .sessions
        .revoke_others(&auth.record.id_sha256)
        .map_err(internal)?;
    info!(
        revoked,
        "owner password changed; the other sessions revoked"
    );
    Ok(StatusCode::NO_CONTENT.into_response())
}

// ---- handlers: status ----------------------------------------------------

/// Open to a loopback peer, a session for anyone else: the access check.
async fn status_handler(State(app): State<App>) -> Json<status::Report> {
    Json(status::report(
        app.0.started,
        restart::now(&app.0.restart_file),
    ))
}

// ---- handlers: the node's name (5c.4b-1) ---------------------------------

#[derive(Deserialize)]
struct RenameRequest {
    name: String,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
struct Renamed {
    name: String,
    host: String,
}

// 5c.4b-2: the first free `rikuriNN`, or none. (A plain comment: ts-rs
// copies a doc comment into the generated type.)
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
struct NameSuggestion {
    name: Option<String>,
}

/// 5c.4b-2: the first of `rikuri01` to `rikuri99` that nothing on the
/// network answers, asked of resolved one at a time. One suggestion runs at
/// a time; another gets 429 at once.
async fn suggestion(
    State(app): State<App>,
    Extension(_owner): Extension<Authenticated>,
) -> Result<Json<NameSuggestion>, Refusal> {
    // After the session check: without one, nothing says a check runs.
    let Ok(_one) = app.0.suggest_lock.try_lock() else {
        return Err(refuse(
            StatusCode::TOO_MANY_REQUESTS,
            "a suggestion is already being checked",
        ));
    };
    let uid = hostname::own_uid().map_err(internal)?;
    let socket = app.0.bus_socket.clone();
    let found = hostname::suggest(
        |name| {
            let socket = socket.clone();
            async move { hostname::name_answers(&socket, uid, &name, hostname::BUS_TIMEOUT).await }
        },
        hostname::SUGGEST_LIMIT,
    )
    .await;
    match found {
        Ok(name) => Ok(Json(NameSuggestion {
            name: name.map(|n| n.as_str().to_owned()),
        })),
        Err(unchecked) => {
            match unchecked {
                hostname::Unchecked::Unknown(why) => {
                    error!(why = %why, "resolved could not say which names are free");
                }
                hostname::Unchecked::OutOfTime(limit) => {
                    error!(
                        limit = ?limit,
                        "resolved did not answer within the suggestion's time limit"
                    );
                }
            }
            Err(refuse(
                StatusCode::SERVICE_UNAVAILABLE,
                "the node could not check which names are free",
            ))
        }
    }
}

/// Renames the node: hostnamed sets the static name (polkit lets only this
/// service's user ask), then the names the checks use and the certificate are
/// read again from the hostname file, as the next tick would. The answer
/// says what the node is called now; until the page moves there, the
/// connection it came in on still works.
async fn rename(
    State(app): State<App>,
    Extension(_owner): Extension<Authenticated>,
    Json(body): Json<RenameRequest>,
) -> Result<Json<Renamed>, Refusal> {
    let name = NodeName::parse(&body.name)
        .map_err(|_| refuse(StatusCode::BAD_REQUEST, "not a name for the node"))?;
    let _one = app.0.rename_lock.lock().await;
    // 5c.4b-2: during setup only. A node its owner has named keeps its name.
    match std::fs::read_to_string(&app.0.hostname_file) {
        Ok(text) if hostname::first_line(&text) == Some(hub::SETUP_HOSTNAME) => {}
        Ok(_) => {
            return Err(refuse(StatusCode::CONFLICT, "the node already has a name"));
        }
        Err(e) => {
            error!(error = %e, "the hostname could not be read: no rename");
            return Err(refuse(
                StatusCode::SERVICE_UNAVAILABLE,
                "the node could not be renamed",
            ));
        }
    }
    let uid = hostname::own_uid().map_err(internal)?;
    // 5c.4b-2: never a name something on the network answers.
    match hostname::name_answers(&app.0.bus_socket, uid, &name, hostname::BUS_TIMEOUT).await {
        hostname::Lookup::Free => {}
        hostname::Lookup::Taken => {
            return Err(refuse(
                StatusCode::CONFLICT,
                "that name is already in use on this network",
            ));
        }
        hostname::Lookup::Unknown(why) => {
            error!(why = %why, name = %name, "resolved could not say whether the name is free: no rename");
            return Err(refuse(
                StatusCode::SERVICE_UNAVAILABLE,
                "the node could not be renamed",
            ));
        }
    }
    if let Err(e) =
        hostname::set_static_hostname(&app.0.bus_socket, uid, &name, hostname::BUS_TIMEOUT).await
    {
        error!(error = %e, name = %name, "the node could not be renamed");
        return Err(refuse(
            StatusCode::SERVICE_UNAVAILABLE,
            "the node could not be renamed",
        ));
    }
    let follower = app.0.follower.clone();
    let issued = tokio::task::spawn_blocking(move || follower.renamed())
        .await
        .map_err(internal)?;
    if !app
        .0
        .follower
        .names()
        .get()
        .iter()
        .any(|n| n == name.local())
    {
        error!(name = %name, "renamed, but the hostname file names another node name");
        return Err(refuse(
            StatusCode::SERVICE_UNAVAILABLE,
            "the node could not be renamed",
        ));
    }
    if let Err(e) = issued {
        error!(error = %e, name = %name, "renamed, but the certificate was not renewed for the new name; the next look tries again");
        return Err(refuse(
            StatusCode::SERVICE_UNAVAILABLE,
            "the node was renamed, but its certificate was not renewed",
        ));
    }
    info!(name = %name, "the node was renamed");
    Ok(Json(Renamed {
        host: name.local(),
        name: name.as_str().to_owned(),
    }))
}

/// 5c.4a: the SetupHub, read from the node's state on each request.
async fn hub_handler(
    State(app): State<App>,
    Extension(_owner): Extension<Authenticated>,
) -> Result<Json<hub::HubReport>, Refusal> {
    let dir = &app.0.dir;
    // A node claimed with 5c.4a has one already. One claimed before it, or
    // whose file was lost, gets it here, and `ensure` logs that it made one.
    // A file that is not a UUID stays an error.
    let node_id = node_id::ensure(dir, now_unix(&app)?).map_err(internal)?;
    let hostname = std::fs::read_to_string(&app.0.hostname_file);
    if let Err(e) = &hostname {
        warn!(error = %e, "the hostname could not be read: the name step is unknown");
    }
    Ok(Json(hub::report(
        node_id,
        owner::exists(dir),
        &hostname,
        restart::now(&app.0.restart_file),
    )))
}

/// Household task 4 (P3): the household's nodes and what this node heard
/// from each. Refused, never guessed, when this node does not serve the
/// household, its clock cannot be read or its registry is damaged.
async fn household_handler(
    State(app): State<App>,
    Extension(_owner): Extension<Authenticated>,
) -> Result<Json<HouseholdReport>, Refusal> {
    let Some(desk) = app.0.peers.get() else {
        return Err(refuse(
            StatusCode::SERVICE_UNAVAILABLE,
            "this node does not serve the household",
        ));
    };
    let now = desk.clock().map_err(|_| {
        warn!("the household page was refused: the clock cannot be read");
        refuse(
            StatusCode::SERVICE_UNAVAILABLE,
            "the node's clock cannot be read",
        )
    })?;
    let me = desk.me().map_err(|e| {
        warn!(error = %e, "the household page was refused: this node's ID cannot be read");
        internal(e)
    })?;
    let members = match desk.registry() {
        Ok(registry) => Some(registry.members()),
        Err(PeerError::NoHousehold) => None,
        Err(e) => {
            warn!(error = %e, "the household page was refused: the registry cannot be read");
            return Err(internal(e));
        }
    };
    Ok(Json(front_page::report(
        me,
        members.as_deref(),
        &desk.beats(),
        app.hosts_front_door(),
        now,
    )))
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
struct TicketAsk {
    node: String,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
struct TicketIssued {
    url: String,
}

/// Household task 4 (P3, §10 question 7): a one-time ticket that signs the
/// owner in at `node`'s own pages. Issued only while this node hosts the
/// front door, and only for another current node of the household.
async fn ticket_issue(
    State(app): State<App>,
    Extension(_owner): Extension<Authenticated>,
    Json(body): Json<TicketAsk>,
) -> Result<(StatusCode, Json<TicketIssued>), Refusal> {
    let Some(desk) = app.0.peers.get() else {
        return Err(refuse(
            StatusCode::SERVICE_UNAVAILABLE,
            "this node does not serve the household",
        ));
    };
    let now = now_unix(&app)?;
    if !app.hosts_front_door() {
        return Err(refuse(
            StatusCode::CONFLICT,
            "this node does not answer rikuri.local now",
        ));
    }
    let registry = match desk.registry() {
        Ok(registry) => registry,
        Err(PeerError::NoHousehold) => {
            return Err(refuse(
                StatusCode::CONFLICT,
                "this node is not in a household",
            ));
        }
        Err(e) => {
            warn!(error = %e, "no sign-in ticket: the registry cannot be read");
            return Err(internal(e));
        }
    };
    let me = registry.me().to_owned();
    let Some(target) = registry
        .members()
        .into_iter()
        .find(|m| m.name == body.node && m.uuid != me && !m.removed && !m.pending)
    else {
        return Err(refuse(
            StatusCode::NOT_FOUND,
            "no such node in this household",
        ));
    };
    let ticket = ticket::make(desk.key(), &me, &target.uuid, now).map_err(|e| {
        warn!(error = %e, "no sign-in ticket: it could not be made");
        internal(e)
    })?;
    info!(node = %target.name, "a sign-in ticket was issued");
    Ok((
        StatusCode::CREATED,
        Json(TicketIssued {
            url: format!("https://{}.local/ticket#{ticket}", target.name),
        }),
    ))
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
struct TicketExchange {
    ticket: String,
}

/// Household task 4: a ticket from the node this node itself sees hosting
/// `rikuri.local` (verifier I1 at cb2dd57, owner 2026-12-14), naming this
/// node, within 60 s and never seen before, opens this node's own
/// session; a ticket from any other current node is refused. Every refused
/// ticket is logged with its reason and answered as a wrong password is; it
/// counts nowhere, since anyone can send one.
async fn sign_in_with_ticket(
    State(app): State<App>,
    peer: Option<Extension<Peer>>,
    Json(body): Json<TicketExchange>,
) -> Result<Response, Refusal> {
    let peer = peer.map_or_else(
        || "unknown".to_owned(),
        |Extension(Peer(a))| trust::classify(a.ip()).to_string(),
    );
    let now = now_unix(&app)?;
    let Some(desk) = app.0.peers.get() else {
        return Err(refuse(
            StatusCode::SERVICE_UNAVAILABLE,
            "this node does not serve the household",
        ));
    };
    let registry = match desk.registry() {
        Ok(registry) => registry,
        Err(e @ (PeerError::NoHousehold | PeerError::NoNodeId)) => {
            warn!(%peer, reason = %e, "sign-in refused: a ticket, but this node is in no household");
            return Err(refuse(StatusCode::UNAUTHORIZED, "sign-in refused"));
        }
        Err(e) => {
            warn!(%peer, error = %e, "sign-in refused: a ticket, and the registry cannot be read");
            return Err(internal(e));
        }
    };
    let dir = app.0.dir.clone();
    let read = tokio::task::spawn_blocking(move || {
        let read = ticket::read(&dir, &registry, &body.ticket, now);
        (read, registry)
    })
    .await
    .map_err(internal)?;
    match read {
        (Ok(from), registry) => {
            // Taken only from the node this node itself sees hosting
            // `rikuri.local` now (plan P3: signed with the host's node
            // key); while the views differ it is refused, and the page
            // asks again (verifier I1 at cb2dd57, owner 2026-12-14).
            let host = match hosting::heard_host(desk, &registry, app.hosts_front_door(), now) {
                Ok(host) => host,
                Err(e) => {
                    warn!(%peer, %from, error = %e, "sign-in refused: a ticket, and who hosts rikuri.local cannot be told");
                    return Err(internal(e));
                }
            };
            if host.as_deref() != Some(from.as_str()) {
                let host = host.as_deref().unwrap_or("none heard");
                warn!(%peer, %from, %host, "sign-in refused: a ticket from a node this node does not see hosting rikuri.local");
                return Err(refuse(StatusCode::UNAUTHORIZED, "sign-in refused"));
            }
            info!(%peer, %from, "owner signed in with a ticket from the household's front door");
            open_session(&app, now)
        }
        (Err(TicketError::Refused(Refused::State(e))), _) => {
            warn!(%peer, error = %e, "sign-in refused: a ticket, and the seen messages cannot be read");
            Err(internal(e))
        }
        (Err(e), _) => {
            warn!(%peer, reason = %e, "sign-in refused: not a live ticket");
            Err(refuse(StatusCode::UNAUTHORIZED, "sign-in refused"))
        }
    }
}

// ---- handlers: adding a node (household task 3) --------------------------

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
struct JoinStart {
    address: String,
    code: String,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
struct JoinAnswer {
    same: bool,
}

// Where adding a node stands, for the page. (A plain comment: ts-rs copies a
// doc comment into the generated type.)
#[derive(Serialize, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "state", rename_all = "lowercase")]
enum JoinReport {
    Idle,
    Connecting,
    Check { check: String },
    Confirmed,
    Proven,
    Added { name: String },
    Unsure { name: String, why: String },
    Refused { why: String },
}

/// Starts adding the node at the typed address with the code its screen
/// shows. Needs a step-up for this action (D31: the password confirmed),
/// consumed only once the address and the code are read, so a typing
/// mistake does not ask for the password again.
async fn join_start(
    State(app): State<App>,
    Extension(auth): Extension<Authenticated>,
    headers: HeaderMap,
    Json(body): Json<JoinStart>,
) -> Result<Response, Refusal> {
    let target = join_host::parse_target(&body.address)
        .map_err(|e| refuse(StatusCode::BAD_REQUEST, &e.to_string()))?;
    let code = Code::parse(&body.code).ok_or_else(|| {
        refuse(
            StatusCode::BAD_REQUEST,
            "type the 8-digit code the new node's screen shows",
        )
    })?;
    let token = headers
        .get(stepup::HEADER)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let action = Action::normalize("POST", "/api/household/join");
    let granted = app
        .0
        .grants
        .lock()
        .map_err(|_| internal("step-up grants unavailable"))?
        .consume(token, &action, &auth.record.id_sha256, Instant::now());
    if !granted {
        warn!("adding a node refused: no step-up for this action");
        return Err(refuse(StatusCode::FORBIDDEN, "step-up required"));
    }
    match app.0.joins.start(target.to_string(), code) {
        Ok(_) => Ok(StatusCode::ACCEPTED.into_response()),
        Err(e) => {
            warn!(error = %e, "adding a node refused");
            Err(refuse(StatusCode::CONFLICT, &e.to_string()))
        }
    }
}

/// Where adding a node stands: the latest attempt since this node started,
/// running or ended, or `idle`.
async fn join_state(
    State(app): State<App>,
    Extension(_auth): Extension<Authenticated>,
) -> Json<JoinReport> {
    Json(match app.0.joins.state() {
        None => JoinReport::Idle,
        Some(HostState::Connecting) => JoinReport::Connecting,
        Some(HostState::Check(check)) => JoinReport::Check { check },
        Some(HostState::Confirmed) => JoinReport::Confirmed,
        Some(HostState::Proven) => JoinReport::Proven,
        Some(HostState::Added(name)) => JoinReport::Added { name },
        Some(HostState::Unsure { name, why }) => JoinReport::Unsure { name, why },
        Some(HostState::Refused(why)) => JoinReport::Refused { why },
    })
}

/// The owner's answer to the check: the same digits on both screens, or not.
async fn join_answer(
    State(app): State<App>,
    Extension(_auth): Extension<Authenticated>,
    Json(body): Json<JoinAnswer>,
) -> Result<StatusCode, Refusal> {
    match app.0.joins.confirm(body.same) {
        Ok(()) => {
            info!(same = body.same, "the owner answered the join's check");
            Ok(StatusCode::NO_CONTENT)
        }
        Err(e) => {
            warn!(error = %e, "an answer to the join's check refused");
            Err(refuse(StatusCode::CONFLICT, &e.to_string()))
        }
    }
}

// ---- the plain router ----------------------------------------------------

async fn ca_certificate(State(app): State<App>) -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/x-x509-ca-cert"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"rikuri-node-ca.crt\"",
            ),
            (header::CACHE_CONTROL, "no-store"),
        ],
        app.0.ca_pem.clone(),
    )
        .into_response()
}

/// The host part of a `Host` value, without the port, as a URL authority
/// (`[::1]` keeps its brackets).
fn authority_host(host: &str) -> &str {
    let host = host.trim();
    if host.starts_with('[') {
        return host.find(']').map_or(host, |end| &host[..=end]);
    }
    match host.rsplit_once(':') {
        Some((name, _)) if !name.contains(':') => name,
        _ => host,
    }
}

async fn redirect_to_https(https_port: u16, req: Request) -> Response {
    let host = header_str(req.headers(), header::HOST).map_or("localhost", authority_host);
    let authority = if https_port == 443 {
        host.to_owned()
    } else {
        format!("{host}:{https_port}")
    };
    let path = req.uri().path_and_query().map_or("/", |p| p.as_str());
    let location = format!("https://{authority}{path}");
    match HeaderValue::from_str(&location) {
        Ok(value) => (StatusCode::PERMANENT_REDIRECT, [(header::LOCATION, value)]).into_response(),
        Err(_) => StatusCode::BAD_REQUEST.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// D23: the UI's types are generated from these (ts-rs). The committed
    /// files must be exactly what ts-rs makes of them, so a renamed field
    /// fails here, and the UI's type check fails on the code that read it.
    /// This test only compares; it never writes.
    #[test]
    fn the_ui_types_are_the_rust_types() {
        use ts_rs::TS;
        // 5c.3b: the session's times are JSON numbers, so u64 is `number`
        // here (ts-rs's default is `bigint`, which the environment can also
        // set; set here, it is the same in every build).
        let cfg = ts_rs::Config::new().with_large_int("number");
        let dir = std::path::Path::new(env!("RIKURI_UI_DIR")).join("src/generated");
        for (file, ts) in [
            ("SetupClaim.ts", SetupClaim::export_to_string(&cfg).unwrap()),
            (
                "SetupReport.ts",
                SetupReport::export_to_string(&cfg).unwrap(),
            ),
            (
                "ClaimRequest.ts",
                ClaimRequest::export_to_string(&cfg).unwrap(),
            ),
            (
                "SignInRequest.ts",
                SignInRequest::export_to_string(&cfg).unwrap(),
            ),
            (
                "SessionOpened.ts",
                SessionOpened::export_to_string(&cfg).unwrap(),
            ),
            (
                "SessionInfo.ts",
                SessionInfo::export_to_string(&cfg).unwrap(),
            ),
            ("ErrorReply.ts", ErrorReply::export_to_string(&cfg).unwrap()),
            // 5c.4a: the SetupHub.
            (
                "SetupStep.ts",
                crate::hub::SetupStep::export_to_string(&cfg).unwrap(),
            ),
            (
                "StepState.ts",
                crate::hub::StepState::export_to_string(&cfg).unwrap(),
            ),
            (
                "HubStep.ts",
                crate::hub::HubStep::export_to_string(&cfg).unwrap(),
            ),
            (
                "HubReport.ts",
                crate::hub::HubReport::export_to_string(&cfg).unwrap(),
            ),
            // D22: why the node last restarted.
            (
                "RestartCause.ts",
                crate::restart::RestartCause::export_to_string(&cfg).unwrap(),
            ),
            (
                "LastRestart.ts",
                crate::restart::LastRestart::export_to_string(&cfg).unwrap(),
            ),
            // 5c.4b-2: naming the node.
            ("Renamed.ts", Renamed::export_to_string(&cfg).unwrap()),
            (
                "NameSuggestion.ts",
                NameSuggestion::export_to_string(&cfg).unwrap(),
            ),
            // Household task 3: adding a node.
            ("JoinStart.ts", JoinStart::export_to_string(&cfg).unwrap()),
            ("JoinAnswer.ts", JoinAnswer::export_to_string(&cfg).unwrap()),
            ("JoinReport.ts", JoinReport::export_to_string(&cfg).unwrap()),
            // Household task 4: the front door's page.
            (
                "NodeState.ts",
                crate::front_page::NodeState::export_to_string(&cfg).unwrap(),
            ),
            (
                "HouseholdNode.ts",
                crate::front_page::HouseholdNode::export_to_string(&cfg).unwrap(),
            ),
            (
                "HouseholdReport.ts",
                crate::front_page::HouseholdReport::export_to_string(&cfg).unwrap(),
            ),
            ("TicketAsk.ts", TicketAsk::export_to_string(&cfg).unwrap()),
            (
                "TicketIssued.ts",
                TicketIssued::export_to_string(&cfg).unwrap(),
            ),
            (
                "TicketExchange.ts",
                TicketExchange::export_to_string(&cfg).unwrap(),
            ),
        ] {
            let committed = std::fs::read_to_string(dir.join(file)).unwrap_or_default();
            assert_eq!(
                committed, ts,
                "ui/src/generated/{file} is not the Rust type; it must read exactly:\n{ts}"
            );
        }
    }

    /// 5c.3b: the pages read every refusal as `ErrorReply`; its JSON stays
    /// the API's as it was (B0.2), byte for byte, for each kind.
    #[tokio::test]
    async fn every_refusal_is_an_error_reply_as_before() {
        use http_body_util::BodyExt;
        async fn body(r: Refusal) -> (StatusCode, String) {
            let response = r.into_response();
            let status = response.status();
            let bytes = response.into_body().collect().await.unwrap().to_bytes();
            (status, String::from_utf8(bytes.to_vec()).unwrap())
        }
        assert_eq!(
            body(refuse(StatusCode::UNAUTHORIZED, "claim refused")).await,
            (
                StatusCode::UNAUTHORIZED,
                r#"{"error":"claim refused"}"#.to_owned()
            )
        );
        assert_eq!(
            body(Refusal::RetryAfter(7)).await,
            (
                StatusCode::TOO_MANY_REQUESTS,
                r#"{"error":"too many tries","retry_after_seconds":7}"#.to_owned()
            )
        );
        assert_eq!(
            body(internal("a detail that never reaches the client")).await,
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                r#"{"error":"internal error"}"#.to_owned()
            )
        );
    }

    #[test]
    fn the_authority_keeps_the_host_and_drops_the_port() {
        assert_eq!(authority_host("localhost:80"), "localhost");
        assert_eq!(authority_host("localhost"), "localhost");
        assert_eq!(authority_host("[::1]:80"), "[::1]");
        assert_eq!(authority_host("[::1]"), "[::1]");
        assert_eq!(authority_host("192.168.1.5:8080"), "192.168.1.5");
        assert_eq!(
            authority_host("a:b:c"),
            "a:b:c",
            "several colons: not a port"
        );
        assert_eq!(authority_host(" localhost:80 "), "localhost");
    }

    #[test]
    fn a_request_body_never_shows_its_secrets_in_debug_form() {
        let body: ClaimRequest =
            serde_json::from_str(r#"{"code":"K7QM-4XD9-TR","password":"hunter2hunter2"}"#).unwrap();
        let shown = format!("{:?} {:?}", body.code, body.password);
        assert!(
            !shown.contains("K7QM") && !shown.contains("hunter2"),
            "{shown}"
        );
        assert_eq!(body.code.expose_secret(), "K7QM-4XD9-TR");
    }
}

// Property tests (THREAT_MODEL.md §6). Record:
// docs/build-records/2026-12-07-proptest-first-targets.md
#[cfg(test)]
#[path = "properties/http.rs"]
mod properties;
