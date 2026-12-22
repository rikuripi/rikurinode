//! The accept loops: TLS for the API, plain for the certificate and the
//! redirect. Each connection is served by hyper over HTTP/1.1 with the peer's
//! address attached to its requests; a shutdown stops accepting, then lets the
//! connections in flight finish within a bound. (axum's own `serve` cannot do
//! TLS; this is the loop its TLS example shows.)
//!
//! One node (owner's scope direction, 2026-12-17; household-https-plan.md
//! §11 R9, W1 and W2): the HTTPS port speaks HTTP/1.1 only. The join's and
//! the heartbeats' protocols are not offered, so a client that offers only
//! them is refused at the handshake (`no_application_protocol`).
//!
//! #232 (owner, 2026-12-18): both listeners share one [`Gate`]. It holds the
//! open connections to [`Limits::NODE`] in all and per peer address, so one
//! device on the network cannot use up the daemon's descriptors; a request
//! body must arrive within its deadline; and every refused connection and
//! every failed accept is counted for the owner's page, not only logged.
//! Record: docs/build-records/2026-12-19-conn-cap.md

use std::collections::HashMap;
use std::future::Future;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::Router;
use hyper::body::{Body, Bytes, Frame, Incoming, SizeHint};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::server::graceful::{GracefulShutdown, Watcher};
use rustls::ServerConfig;
use serde::Serialize;
use tokio::net::{TcpListener, TcpStream};
use tokio::time::{Sleep, timeout};
use tokio_rustls::TlsAcceptor;
use tower::ServiceExt;
use tracing::{debug, info, warn};

use crate::http::Peer;
use crate::status::unix_now;
use crate::trust;

/// A TLS handshake that takes longer than this is dropped.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// A client that has not sent its request headers by then is dropped.
pub const HEADER_TIMEOUT: Duration = Duration::from_secs(10);
/// How long connections in flight get to finish after a shutdown.
pub const DRAIN_TIMEOUT: Duration = Duration::from_secs(10);

/// How many connections the listeners hold open, and how long a request body
/// may take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Open connections on both listeners together.
    pub connections: usize,
    /// Open connections from one peer address, on both listeners together.
    pub per_peer: usize,
    /// From the request's headers to the last byte of its body.
    pub body: Duration,
}

impl Limits {
    /// The node's (owner, 2026-12-18: 256 connections, a 30-second body; the
    /// per-peer cap is the builder's, so that one device at its cap leaves
    /// room for the owner's own).
    pub const NODE: Limits = Limits {
        connections: 256,
        per_peer: 32,
        body: Duration::from_secs(30),
    };
}

/// What the listeners refused or failed, for the owner's page (#232).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ListenerReport {
    // Connections closed at once because a cap was reached, since this start.
    pub refused: u64,
    // When the last one was, in Unix seconds; `None` if none was, or the clock
    // could not be read then.
    pub last_refused_unix: Option<u64>,
    // Accepts that failed (out of descriptors, for example), since this start.
    pub accept_failed: u64,
    // When the last one was, as for `last_refused_unix`.
    pub last_accept_failed_unix: Option<u64>,
}

#[derive(Default)]
struct Counts {
    open: usize,
    by_peer: HashMap<IpAddr, usize>,
    report: ListenerReport,
}

/// The listeners' shared count of open connections and what they refused.
pub struct Gate {
    limits: Limits,
    counts: Mutex<Counts>,
}

/// One admitted connection; dropping it frees its place.
pub struct Admitted {
    gate: Arc<Gate>,
    peer: IpAddr,
}

impl Drop for Admitted {
    fn drop(&mut self) {
        let mut counts = self.gate.counts();
        counts.open = counts.open.saturating_sub(1);
        if let Some(n) = counts.by_peer.get_mut(&self.peer) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                counts.by_peer.remove(&self.peer);
            }
        }
    }
}

impl Gate {
    pub fn new(limits: Limits) -> Arc<Gate> {
        Arc::new(Gate {
            limits,
            counts: Mutex::new(Counts::default()),
        })
    }

    pub fn limits(&self) -> Limits {
        self.limits
    }

    fn counts(&self) -> MutexGuard<'_, Counts> {
        self.counts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A place for a connection from `peer`, or `None` (counted and logged)
    /// when either cap is reached.
    pub fn admit(self: &Arc<Self>, peer: IpAddr) -> Option<Admitted> {
        let mut counts = self.counts();
        let from_peer = counts.by_peer.get(&peer).copied().unwrap_or(0);
        if counts.open >= self.limits.connections || from_peer >= self.limits.per_peer {
            counts.report.refused += 1;
            counts.report.last_refused_unix = unix_now();
            warn!(
                peer = %trust::classify(peer),
                open = counts.open,
                from_peer,
                refused = counts.report.refused,
                "connection refused: too many open"
            );
            return None;
        }
        counts.open += 1;
        counts.by_peer.insert(peer, from_peer + 1);
        Some(Admitted {
            gate: Arc::clone(self),
            peer,
        })
    }

    /// Counts a failed accept (the loop logs it).
    pub fn accept_failed(&self) {
        let mut counts = self.counts();
        counts.report.accept_failed += 1;
        counts.report.last_accept_failed_unix = unix_now();
    }

    /// What was refused or failed since this start.
    pub fn report(&self) -> ListenerReport {
        self.counts().report.clone()
    }

    /// Connections open now.
    pub fn open(&self) -> usize {
        self.counts().open
    }
}

/// Serves the API over TLS on `listener` until `shutdown` completes.
pub async fn serve_tls(
    listener: TcpListener,
    tls: Arc<ServerConfig>,
    router: Router,
    gate: Arc<Gate>,
    shutdown: impl Future<Output = ()>,
) -> io::Result<()> {
    let acceptor = TlsAcceptor::from(tls);
    let body = gate.limits().body;
    accept_loop(listener, gate, shutdown, move |stream, peer, watcher| {
        let acceptor = acceptor.clone();
        let router = router.clone();
        async move {
            let tls = match timeout(HANDSHAKE_TIMEOUT, acceptor.accept(stream)).await {
                Ok(Ok(tls)) => tls,
                Ok(Err(e)) => {
                    debug!(peer = %trust::classify(peer.ip()), error = %e, "TLS handshake failed");
                    return;
                }
                Err(_) => {
                    debug!(peer = %trust::classify(peer.ip()), "TLS handshake timed out");
                    return;
                }
            };
            serve_connection(TokioIo::new(tls), peer, router, body, watcher).await;
        }
    })
    .await
}

/// Serves `router` in the clear on `listener` until `shutdown` completes: the
/// plain router only, which has no API route.
pub async fn serve_plain(
    listener: TcpListener,
    router: Router,
    gate: Arc<Gate>,
    shutdown: impl Future<Output = ()>,
) -> io::Result<()> {
    let body = gate.limits().body;
    accept_loop(listener, gate, shutdown, move |stream, peer, watcher| {
        let router = router.clone();
        async move { serve_connection(TokioIo::new(stream), peer, router, body, watcher).await }
    })
    .await
}

/// Where connections come from: a TCP listener, or a test's stand-in.
trait Accept {
    fn accept(&self) -> impl Future<Output = io::Result<(TcpStream, SocketAddr)>> + Send;
}

impl Accept for TcpListener {
    fn accept(&self) -> impl Future<Output = io::Result<(TcpStream, SocketAddr)>> + Send {
        TcpListener::accept(self)
    }
}

async fn accept_loop<A, F, Fut>(
    listener: A,
    gate: Arc<Gate>,
    shutdown: impl Future<Output = ()>,
    mut connect: F,
) -> io::Result<()>
where
    A: Accept,
    F: FnMut(TcpStream, SocketAddr, Watcher) -> Fut,
    Fut: Future<Output = ()> + Send + 'static,
{
    let graceful = GracefulShutdown::new();
    let mut shutdown = pin!(shutdown);
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((stream, peer)) => {
                    // Over a cap the stream is dropped here: closed at once,
                    // its descriptor freed (the gate counted and logged it).
                    if let Some(admitted) = gate.admit(peer.ip()) {
                        let served = connect(stream, peer, graceful.watcher());
                        tokio::spawn(async move {
                            served.await;
                            drop(admitted);
                        });
                    }
                }
                Err(e) => {
                    // Out of descriptors, or a reset before accept: count it
                    // for the owner's page, say so, and keep serving rather
                    // than spin.
                    gate.accept_failed();
                    warn!(error = %e, "accept failed");
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            },
            () = &mut shutdown => break,
        }
    }
    info!("no longer accepting connections; letting those in flight finish");
    tokio::select! {
        () = graceful.shutdown() => {}
        () = tokio::time::sleep(DRAIN_TIMEOUT) => warn!("connections still open after {DRAIN_TIMEOUT:?}: closing"),
    }
    Ok(())
}

/// A request body that fails once its deadline passes: a client that sent
/// its headers cannot then hold the connection by trickling the body (#232).
/// Generic over the body so its tests can wrap bodies they make (hyper's
/// `Incoming` has no public constructor); the server wraps `Incoming`.
struct Deadline<B> {
    inner: B,
    sleep: Pin<Box<Sleep>>,
}

/// Why a body was cut off.
#[derive(Debug)]
struct BodyTooSlow;

impl std::fmt::Display for BodyTooSlow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the request body did not arrive in time")
    }
}

impl std::error::Error for BodyTooSlow {}

impl<B> Body for Deadline<B>
where
    B: Body<Data = Bytes> + Unpin,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    type Data = Bytes;
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        let this = self.get_mut();
        if let Poll::Ready(frame) = Pin::new(&mut this.inner).poll_frame(cx) {
            return Poll::Ready(frame.map(|f| f.map_err(Into::into)));
        }
        if this.sleep.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Some(Err(Box::new(BodyTooSlow))));
        }
        Poll::Pending
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.inner.size_hint()
    }
}

async fn serve_connection<I>(
    io: I,
    peer: SocketAddr,
    router: Router,
    body: Duration,
    watcher: Watcher,
) where
    I: hyper::rt::Read + hyper::rt::Write + Unpin + Send + 'static,
{
    let service = service_fn(move |req: hyper::Request<Incoming>| {
        let mut req = req.map(|inner| Deadline {
            inner,
            sleep: Box::pin(tokio::time::sleep(body)),
        });
        req.extensions_mut().insert(Peer(peer));
        let router = router.clone();
        async move { router.oneshot(req).await }
    });
    // A timeout needs a timer, or hyper panics on the first connection.
    let connection = http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(HEADER_TIMEOUT)
        .serve_connection(io, service);
    if let Err(e) = watcher.watch(connection).await {
        debug!(peer = %trust::classify(peer.ip()), error = %e, "connection ended with an error");
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn the_node_limits_are_the_owners() {
        assert_eq!(Limits::NODE.connections, 256);
        assert_eq!(Limits::NODE.per_peer, 32);
        assert_eq!(Limits::NODE.body, Duration::from_secs(30));
    }

    fn ip(last: u8) -> IpAddr {
        IpAddr::from([192, 168, 1, last])
    }

    #[test]
    fn a_peer_at_its_cap_is_refused_and_another_is_not() {
        let gate = Gate::new(Limits {
            connections: 5,
            per_peer: 2,
            body: Duration::from_secs(1),
        });
        let held: Vec<_> = (0..2).map(|_| gate.admit(ip(9)).unwrap()).collect();
        assert!(gate.admit(ip(9)).is_none());
        let owner = gate.admit(ip(2)).expect("another peer still gets in");
        assert_eq!(gate.open(), 3);
        let report = gate.report();
        assert_eq!(report.refused, 1);
        assert!(report.last_refused_unix.is_some());
        drop(held);
        drop(owner);
        assert_eq!(gate.open(), 0);
        assert_eq!(
            gate.counts().by_peer.len(),
            0,
            "a peer with nothing open is forgotten"
        );
        assert!(gate.admit(ip(9)).is_some(), "a freed place is free again");
    }

    #[test]
    fn one_closed_connection_frees_exactly_one_place_for_its_peer() {
        let gate = Gate::new(Limits {
            connections: 10,
            per_peer: 2,
            body: Duration::from_secs(1),
        });
        let first = gate.admit(ip(9)).unwrap();
        let _second = gate.admit(ip(9)).unwrap();
        drop(first);
        let _third = gate.admit(ip(9)).expect("the freed place");
        assert!(gate.admit(ip(9)).is_none(), "still two open from the peer");
        assert_eq!(gate.open(), 2);
    }

    #[test]
    fn the_total_cap_holds_across_peers() {
        let gate = Gate::new(Limits {
            connections: 3,
            per_peer: 2,
            body: Duration::from_secs(1),
        });
        let _a = gate.admit(ip(1)).unwrap();
        let _b = gate.admit(ip(2)).unwrap();
        let _c = gate.admit(ip(3)).unwrap();
        assert!(gate.admit(ip(4)).is_none());
        assert_eq!(gate.open(), 3);
        assert_eq!(gate.report().refused, 1);
    }

    #[test]
    fn nothing_refused_or_failed_reads_as_zero_and_never() {
        let gate = Gate::new(Limits::NODE);
        assert_eq!(gate.report(), ListenerReport::default());
        let value = serde_json::to_value(gate.report()).unwrap();
        assert_eq!(
            value,
            serde_json::json!({"refused": 0, "last_refused_unix": null,
                "accept_failed": 0, "last_accept_failed_unix": null})
        );
    }

    /// Fails `left` accepts as an exhausted process would, then waits.
    struct Exhausted {
        left: AtomicUsize,
    }

    impl Accept for Exhausted {
        fn accept(&self) -> impl Future<Output = io::Result<(TcpStream, SocketAddr)>> + Send {
            let fail = self
                .left
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                .is_ok();
            async move {
                if fail {
                    Err(io::Error::from_raw_os_error(24))
                } else {
                    std::future::pending().await
                }
            }
        }
    }

    #[tokio::test]
    async fn every_failed_accept_is_counted_for_the_page() {
        let gate = Gate::new(Limits::NODE);
        let watched = Arc::clone(&gate);
        let until_three = async move {
            while watched.report().accept_failed < 3 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        let listener = Exhausted {
            left: AtomicUsize::new(3),
        };
        let run = accept_loop(listener, Arc::clone(&gate), until_three, |_, _, _| async {});
        tokio::time::timeout(Duration::from_secs(5), run)
            .await
            .expect("the loop counted three failures")
            .unwrap();
        let report = gate.report();
        assert_eq!(report.accept_failed, 3);
        assert!(report.last_accept_failed_unix.is_some());
        assert_eq!(report.refused, 0);
    }

    fn deadline<B>(inner: B, body: Duration) -> Deadline<B> {
        Deadline {
            inner,
            sleep: Box::pin(tokio::time::sleep(body)),
        }
    }

    // The wrapper must not change what the body says of itself: whether it
    // has ended and how long it is (verifier r1 I-1, CI's mutants on
    // `is_end_stream` and `size_hint`).
    #[tokio::test]
    async fn the_deadline_passes_the_body_and_its_length_through() {
        use http_body_util::{BodyExt, Empty, Full};

        let empty = deadline(Empty::<Bytes>::new(), Duration::from_secs(30));
        assert!(empty.is_end_stream());
        assert_eq!(empty.size_hint().exact(), Some(0));

        let mut full = deadline(
            Full::new(Bytes::from_static(b"abc")),
            Duration::from_secs(30),
        );
        assert!(!full.is_end_stream());
        assert_eq!(full.size_hint().exact(), Some(3));
        let frame = full.frame().await.expect("one frame").expect("no error");
        assert_eq!(frame.into_data().expect("data").as_ref(), b"abc");
        assert!(full.is_end_stream());
        assert!(full.frame().await.is_none());
    }

    /// A body whose bytes never come.
    struct Stalled;

    impl Body for Stalled {
        type Data = Bytes;
        type Error = std::convert::Infallible;

        fn poll_frame(
            self: Pin<&mut Self>,
            _: &mut Context<'_>,
        ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
            Poll::Pending
        }
    }

    #[tokio::test]
    async fn a_stalled_body_fails_at_its_deadline_and_says_why() {
        use http_body_util::BodyExt;

        let started = tokio::time::Instant::now();
        let err = deadline(Stalled, Duration::from_millis(50))
            .collect()
            .await
            .expect_err("the deadline cuts the body off");
        assert!(started.elapsed() >= Duration::from_millis(50));
        assert!(err.downcast_ref::<BodyTooSlow>().is_some());
        assert_eq!(err.to_string(), "the request body did not arrive in time");
    }
}
