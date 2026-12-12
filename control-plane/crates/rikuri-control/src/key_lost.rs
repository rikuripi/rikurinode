//! The node with its node key lost or damaged (household plan P5; task 2's
//! flagged concern 2, closed in task 3 before any registry is written). Once
//! a household registry exists, other nodes know this node by its key, so a
//! new key is never made by itself; a damaged key is never replaced by
//! itself either. Instead of stopping (which the greenboot required check
//! would count toward rolling an update back, and no image can bring a key
//! back), the daemon serves no website: the plain listener answers every
//! request 503, says what happened and where to look, and carries
//! [`HEADER`], which the greenboot check reads; [`MARK`] tells the node's
//! screen. Every [`EVERY`] it looks for a whole key again, then boots.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

use std::future::Future;
use std::io;
use std::time::Duration;

use axum::Router;
use tokio::net::TcpListener;

use crate::state::{StateDir, StateError};

/// In the state folder while the node key is lost or damaged: what is wrong.
pub const MARK: &str = "node-key-lost";
/// On every answer while the node key is lost or damaged, with the value `lost`.
pub const HEADER: &str = "x-rikuri-node-key";
pub const EVERY: Duration = Duration::from_secs(5);

/// What is wrong with the node key, if anything stops the node from booting
/// with it: damaged, or missing while a household registry exists. `None`
/// when it loads, or when it is missing and none was ever needed (the boot
/// makes one).
pub fn problem(dir: &StateDir) -> Result<Option<String>, StateError> {
    // RED STUB: nothing is ever wrong.
    let _ = dir;
    Ok(None)
}

pub fn is_marked(dir: &StateDir) -> bool {
    dir.exists(MARK)
}

/// After a boot with a whole node key.
pub fn clear_mark(dir: &StateDir) -> Result<(), StateError> {
    dir.remove(MARK).map(|_| ())
}

/// Every request, whatever its method or path: 503, what happened, and
/// [`HEADER`].
pub fn router() -> Router {
    // RED STUB: serves nothing.
    Router::new()
}

/// How the wait ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waited {
    /// The node key is whole again: the caller boots again.
    Whole,
    /// `stop` completed: the caller stops.
    Stopped,
}

/// Marks the node key lost and serves [`router`] on `listener` (if the node
/// has a plain listener) until the key is whole again, looked for every
/// `every`, or `stop` completes. The listener is closed by the time it
/// returns.
pub async fn serve_until_whole(
    dir: StateDir,
    listener: Option<TcpListener>,
    every: Duration,
    stop: impl Future<Output = ()>,
) -> io::Result<Waited> {
    // RED STUB: waits for nothing.
    let _ = (dir, listener, every);
    stop.await;
    Ok(Waited::Stopped)
}
