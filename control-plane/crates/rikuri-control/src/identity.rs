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

use crate::state::{StateDir, StateError};

/// In the state folder while the identity is lost: what is missing.
pub const MARK: &str = "identity-lost";
/// On every answer while the identity is lost, with the value `lost`.
pub const HEADER: &str = "x-rikuri-identity";
pub const EVERY: Duration = Duration::from_secs(5);

/// RED STUB.
pub fn mark_lost(_dir: &StateDir, _missing: &str) -> Result<(), StateError> {
    Ok(())
}

/// RED STUB.
pub fn is_marked(_dir: &StateDir) -> bool {
    false
}

/// RED STUB.
pub fn router() -> Router {
    Router::new()
}

/// RED STUB.
pub async fn serve_until_whole(
    _dir: StateDir,
    _listener: Option<tokio::net::TcpListener>,
    _every: Duration,
    _stop: impl Future<Output = ()> + Send + 'static,
) -> io::Result<bool> {
    Ok(false)
}
