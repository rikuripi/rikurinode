//! The node with its identity lost (#186 H8): its CA, half or whole, is gone
//! from the state folder of a node that has started before. It is never
//! re-issued by itself, since every device that installed the old one would
//! then meet a stranger. Until the owner makes a new CA at the node's screen
//! (`tls::recreate_ca`, the claim screen's `NEW`), the daemon serves no
//! website: the plain listener answers every request 503, says what happened
//! and where to look, and carries [`HEADER`], which the greenboot check reads;
//! [`MARK`] tells the claim screen. Every [`EVERY`] it looks for a whole CA,
//! then boots again.
//! Record: docs/build-records/2026-12-04-ca-never-silently.md

use std::future::Future;
use std::io;
use std::time::Duration;

use axum::Router;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use tokio::net::TcpListener;
use tracing::{info, warn};

use crate::state::{StateDir, StateError};
use crate::tls;

/// In the state folder while the identity is lost: what is missing.
pub const MARK: &str = "identity-lost";
/// On every answer while the identity is lost, with the value `lost`.
pub const HEADER: &str = "x-rikuri-identity";
pub const EVERY: Duration = Duration::from_secs(5);

const SAID: &str = "This node's certificate was lost, so it serves no pages: \
a new one is made only when you ask for it. Go to the node and follow \
the node's screen. Then install the new certificate again on each device.\n";

/// Tells the claim screen that the identity is lost, and what is missing.
pub fn mark_lost(dir: &StateDir, missing: &str) -> Result<(), StateError> {
    dir.write(MARK, format!("{missing}\n").as_bytes())
}

pub fn is_marked(dir: &StateDir) -> bool {
    dir.exists(MARK)
}

/// After a boot with a whole CA.
pub fn clear_mark(dir: &StateDir) -> Result<(), StateError> {
    dir.remove(MARK).map(|_| ())
}

/// Every request, whatever its method or path: 503, what happened, and
/// [`HEADER`]. Nothing else is served, not the old CA's half.
pub fn router() -> Router {
    Router::new().fallback(lost)
}

async fn lost() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::HeaderName::from_static(HEADER), "lost"),
        ],
        SAID,
    )
        .into_response()
}

/// How the wait ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waited {
    /// The CA is whole again: the caller boots again.
    Whole,
    /// `stop` completed: the caller stops.
    Stopped,
}

/// Marks the identity lost and serves [`router`] on `listener` (if the node
/// has a plain listener) until the CA is whole again, looked for every
/// `every`, or `stop` completes. The listener is closed by the time it
/// returns, so its port is free for the boot.
pub async fn serve_until_whole(
    dir: StateDir,
    listener: Option<TcpListener>,
    every: Duration,
    stop: impl Future<Output = ()>,
) -> io::Result<Waited> {
    let problem = tls::ca_problem(&dir)
        .map_err(io::Error::other)?
        .unwrap_or_else(|| "the CA is whole again".to_owned());
    mark_lost(&dir, &problem).map_err(io::Error::other)?;
    let (done, mut finished) = tokio::sync::watch::channel(false);
    let server = listener.map(|listener| {
        let gate = crate::serve::Gate::new(crate::serve::Limits::NODE);
        tokio::spawn(crate::serve_plain(listener, router(), gate, async move {
            let _ = finished.wait_for(|d| *d).await;
        }))
    });
    let whole = async {
        let mut tick = tokio::time::interval(every);
        loop {
            tick.tick().await;
            match tls::ca_problem(&dir) {
                Ok(None) => return,
                Ok(Some(_)) => {}
                Err(e) => warn!(error = %e, "the CA could not be read; looking again"),
            }
        }
    };
    let waited = tokio::select! {
        () = whole => {
            info!("the node has a whole CA again: starting");
            Waited::Whole
        }
        () = stop => Waited::Stopped,
    };
    let _ = done.send(true);
    if let Some(server) = server {
        server.await.map_err(io::Error::other)??;
    }
    Ok(waited)
}
