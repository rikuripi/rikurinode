//! The accept loops: TLS for the API, plain for the certificate and the
//! redirect. Each connection is served by hyper over HTTP/1.1 with the peer's
//! address attached to its requests; a shutdown stops accepting, then lets the
//! connections in flight finish within a bound. (axum's own `serve` cannot do
//! TLS; this is the loop its TLS example shows.)

use std::future::Future;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::server::graceful::{GracefulShutdown, Watcher};
use rustls::ServerConfig;
use rustls::server::Acceptor;
use tokio::net::{TcpListener, TcpStream};
use tokio::time::{Instant, timeout_at};
use tokio_rustls::{LazyConfigAcceptor, StartHandshake};
use tower::ServiceExt;
use tracing::{debug, info, warn};

use crate::http::Peer;
use crate::join_desk::JoinDesk;
use crate::join_wire::{self, JOIN_ALPN};
use crate::peer_link::{self, PeerDesk};
use crate::peer_tls::{self, PEER_ALPN};
use crate::trust;

/// A TLS handshake that takes longer than this is dropped.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// A client that has not sent its request headers by then is dropped.
pub const HEADER_TIMEOUT: Duration = Duration::from_secs(10);
/// How long connections in flight get to finish after a shutdown.
pub const DRAIN_TIMEOUT: Duration = Duration::from_secs(10);

/// Serves the API over TLS on `listener` until `shutdown` completes.
pub async fn serve_tls(
    listener: TcpListener,
    tls: Arc<ServerConfig>,
    router: Router,
    shutdown: impl Future<Output = ()>,
) -> io::Result<()> {
    serve_tls_inner(listener, tls, router, None, None, shutdown).await
}

/// As [`serve_tls`], and a connection that negotiated the join's ALPN
/// protocol goes to `desk` (household plan P4), from the LAN only.
pub async fn serve_tls_with_join(
    listener: TcpListener,
    tls: Arc<ServerConfig>,
    router: Router,
    desk: Arc<JoinDesk>,
    shutdown: impl Future<Output = ()>,
) -> io::Result<()> {
    serve_tls_inner(listener, tls, router, Some(desk), None, shutdown).await
}

/// As [`serve_tls_with_join`], and a connection that offers the
/// node-to-node ALPN protocol goes to `peers` (household plan P5, P8): the
/// heartbeats, from the LAN only.
pub async fn serve_tls_household(
    listener: TcpListener,
    tls: Arc<ServerConfig>,
    router: Router,
    desk: Arc<JoinDesk>,
    peers: Arc<PeerDesk>,
    shutdown: impl Future<Output = ()>,
) -> io::Result<()> {
    serve_tls_inner(listener, tls, router, Some(desk), Some(peers), shutdown).await
}

/// As [`serve_tls`], with the heartbeats and no join: for tests of the
/// node-to-node listener.
pub async fn serve_tls_with_peers(
    listener: TcpListener,
    tls: Arc<ServerConfig>,
    router: Router,
    peers: Arc<PeerDesk>,
    shutdown: impl Future<Output = ()>,
) -> io::Result<()> {
    serve_tls_inner(listener, tls, router, None, Some(peers), shutdown).await
}

/// Whether a join may come from `peer`: the household is one LAN, so this
/// machine, the link and the private ranges, never a public address.
pub fn join_allowed(peer: IpAddr) -> bool {
    trust::classify(peer) != trust::Trust::Public
}

async fn serve_tls_inner(
    listener: TcpListener,
    tls: Arc<ServerConfig>,
    router: Router,
    desk: Option<Arc<JoinDesk>>,
    peers: Option<Arc<PeerDesk>>,
    shutdown: impl Future<Output = ()>,
) -> io::Result<()> {
    accept_loop(listener, shutdown, move |stream, peer, watcher| {
        let tls = tls.clone();
        let router = router.clone();
        let desk = desk.clone();
        let peers = peers.clone();
        async move {
            // One deadline for the whole handshake, whichever configuration
            // the client's hello picks.
            let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
            let start = match timeout_at(
                deadline,
                LazyConfigAcceptor::new(Acceptor::default(), stream),
            )
            .await
            {
                Ok(Ok(start)) => start,
                Ok(Err(e)) => {
                    debug!(peer = %trust::classify(peer.ip()), error = %e, "TLS handshake failed");
                    return;
                }
                Err(_) => {
                    debug!(peer = %trust::classify(peer.ip()), "TLS handshake timed out");
                    return;
                }
            };
            let offers_peer = start
                .client_hello()
                .alpn()
                .is_some_and(|mut offered| offered.any(|p| p == PEER_ALPN));
            if offers_peer {
                peer_connection(start, peer, peers, deadline).await;
                return;
            }
            let tls = match timeout_at(deadline, start.into_stream(tls)).await {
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
            if tls.get_ref().1.alpn_protocol() == Some(JOIN_ALPN) {
                join_connection(tls, peer, desk).await;
                return;
            }
            serve_connection(TokioIo::new(tls), peer, router, watcher).await;
        }
    })
    .await
}

/// A connection that offers the node-to-node protocol (household plan P5):
/// never read as a page request. Refused (closed, and logged) without the
/// heartbeats, from outside the LAN, without a household, or when the
/// handshake does not prove a current node; otherwise one heartbeat is read
/// and answered.
async fn peer_connection(
    start: StartHandshake<TcpStream>,
    peer: SocketAddr,
    peers: Option<Arc<PeerDesk>>,
    deadline: Instant,
) {
    let class = trust::classify(peer.ip());
    let Some(desk) = peers else {
        warn!(peer = %class, "node-to-node connection refused: this listener takes none");
        return;
    };
    if !join_allowed(peer.ip()) {
        warn!(peer = %class, "node-to-node connection refused: it came from outside the home network");
        return;
    }
    let made = desk
        .registry()
        .and_then(|registry| Ok((desk.server_config(registry.clone())?, registry)));
    let (config, registry) = match made {
        Ok(made) => made,
        Err(e) => {
            warn!(peer = %class, error = %e, "node-to-node connection refused");
            return;
        }
    };
    let mut tls = match timeout_at(deadline, start.into_stream(config)).await {
        Ok(Ok(tls)) => tls,
        Ok(Err(e)) => {
            warn!(peer = %class, error = %e, "node-to-node connection refused: the handshake failed");
            return;
        }
        Err(_) => {
            warn!(peer = %class, "node-to-node connection refused: the handshake timed out");
            return;
        }
    };
    let Some(proved) = peer_tls::peer_of(tls.get_ref().1, &registry) else {
        warn!(peer = %class, "node-to-node connection refused: no current node proved");
        return;
    };
    match peer_link::receive(&desk, &registry, &mut tls, &proved).await {
        Ok(from) => debug!(peer = %class, from = %from, "heartbeat heard"),
        Err(e) => warn!(peer = %class, from = %proved, error = %e, "heartbeat refused"),
    }
}

/// A connection that negotiated the join's protocol: never read as a page
/// request. Refused (closed, and logged) without a desk, from outside the
/// LAN, or without an exporter value; otherwise the desk runs the join and
/// tells the screen.
async fn join_connection(
    mut tls: tokio_rustls::server::TlsStream<TcpStream>,
    peer: SocketAddr,
    desk: Option<Arc<JoinDesk>>,
) {
    let class = trust::classify(peer.ip());
    let Some(desk) = desk else {
        warn!(peer = %class, "join refused: this listener takes no join");
        return;
    };
    if !join_allowed(peer.ip()) {
        warn!(peer = %class, "join refused: it came from outside the home network");
        return;
    }
    let channel = match join_wire::channel(tls.get_ref().1) {
        Ok(channel) => channel,
        Err(e) => {
            warn!(peer = %class, error = %e, "join refused");
            return;
        }
    };
    match desk.serve_and_join(&mut tls, channel).await {
        // The node holds the household on disk; the daemon starts again
        // under the household's CA (`join_desk::until_joined` in main.rs).
        Ok(name) => {
            info!(peer = %class, name = %name.as_str(), "join: this node installed the household")
        }
        Err(e) => warn!(peer = %class, error = %e, "join refused"),
    }
}

/// Serves `router` in the clear on `listener` until `shutdown` completes: the
/// plain router only, which has no API route.
pub async fn serve_plain(
    listener: TcpListener,
    router: Router,
    shutdown: impl Future<Output = ()>,
) -> io::Result<()> {
    accept_loop(listener, shutdown, move |stream, peer, watcher| {
        let router = router.clone();
        async move { serve_connection(TokioIo::new(stream), peer, router, watcher).await }
    })
    .await
}

async fn accept_loop<F, Fut>(
    listener: TcpListener,
    shutdown: impl Future<Output = ()>,
    mut connect: F,
) -> io::Result<()>
where
    F: FnMut(TcpStream, SocketAddr, Watcher) -> Fut,
    Fut: Future<Output = ()> + Send + 'static,
{
    let graceful = GracefulShutdown::new();
    let mut shutdown = pin!(shutdown);
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((stream, peer)) => {
                    tokio::spawn(connect(stream, peer, graceful.watcher()));
                }
                Err(e) => {
                    // Out of descriptors, or a reset before accept: say so and
                    // keep serving rather than spin.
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

async fn serve_connection<I>(io: I, peer: SocketAddr, router: Router, watcher: Watcher)
where
    I: hyper::rt::Read + hyper::rt::Write + Unpin + Send + 'static,
{
    let service = service_fn(move |mut req: hyper::Request<Incoming>| {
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
