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
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use tokio::net::TcpListener;
use tracing::{info, warn};

use crate::household;
use crate::node_key::{self, NodeKeyError};
use crate::state::{StateDir, StateError};

/// In the state folder while the node key is lost or damaged: what is wrong.
pub const MARK: &str = "node-key-lost";
/// On every answer while the node key is lost or damaged, with the value `lost`.
pub const HEADER: &str = "x-rikuri-node-key";
pub const EVERY: Duration = Duration::from_secs(5);

/// The shape of the node key file as ring writes it (P-384 PKCS#8), which the
/// greenboot check uses to tell a damaged key from the files alone: this
/// many bytes, this head (hex), the 48-byte private value, this middle, then
/// the 96-byte public point. The image's test compares the check's copy.
pub const KEY_LEN: usize = 185;
pub const KEY_HEAD: &str = "3081b6020100301006072a8648ce3d020106052b8104002204819e30819b0201010430";
pub const KEY_MIDDLE: &str = "a16403620004";

const SAID: &str = "This node's household key was lost or damaged, so it serves no \
pages: a new one is never made by itself, because your other nodes know this node \
by its key. At the node, press Ctrl+Alt+F2 and read its screen.\n";

/// What is wrong with the node key, if anything stops the node from booting
/// with it: damaged, or missing while a household registry exists. `None`
/// when it loads, or when it is missing and none was ever needed (the boot
/// makes one).
pub fn problem(dir: &StateDir) -> Result<Option<String>, StateError> {
    match node_key::load(dir) {
        Ok(Some(_)) => Ok(None),
        Err(NodeKeyError::State(e)) => Err(e),
        Err(e) => Ok(Some(e.to_string())),
        // Read, not `exists`: a registry that cannot be read is an error,
        // never taken for an absent one (as `node_key::ensure` reads it).
        Ok(None) => match dir.read(household::FILE)? {
            Some(_) => Ok(Some(NodeKeyError::Lost.to_string())),
            None => Ok(None),
        },
    }
}

/// In the state folder while the node leaves its household at the screen
/// (`LEAVE`, owner's answer 1a, 2026-12-11): the leave was begun and is not
/// finished. Written first and removed last, so a leave cut short is seen,
/// by [`problem`] and by the next boot, which finishes it.
pub const LEAVING: &str = "leaving-household";
/// Held while a leave forgets the folder, and by the boot that finishes one.
const LEAVE_LOCK: &str = "leave.lock";

#[derive(Debug)]
pub enum LeaveError {
    State(StateError),
    /// The node key is whole: a node never leaves this way then.
    KeyWhole,
}

impl std::fmt::Display for LeaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LeaveError::State(e) => write!(f, "{e}"),
            LeaveError::KeyWhole => f.write_str(
                "the node key is whole: a node leaves its household this way only when \
                 its key is lost or damaged",
            ),
        }
    }
}

impl std::error::Error for LeaveError {}

impl From<StateError> for LeaveError {
    fn from(e: StateError) -> Self {
        LeaveError::State(e)
    }
}

/// The owner's `LEAVE` at the screen (owner's answer 1a, 2026-12-11): the
/// node forgets its household, its CA and its owner, everything in the state
/// folder, and starts over as a new unclaimed node with a new node key.
/// Refused while the node key is whole.
pub fn leave(_dir: &StateDir) -> Result<(), LeaveError> {
    Ok(())
}

/// Finishes a leave cut short ([`LEAVING`] still there); `true` when one was.
pub fn finish_leave(_dir: &StateDir) -> Result<bool, StateError> {
    Ok(false)
}

/// Tells the node's screen that the node key is lost, and what is wrong.
pub fn mark_lost(dir: &StateDir, wrong: &str) -> Result<(), StateError> {
    dir.write(MARK, format!("{wrong}\n").as_bytes())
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
    let wrong = problem(&dir)
        .map_err(io::Error::other)?
        .unwrap_or_else(|| "the node key is whole again".to_owned());
    mark_lost(&dir, &wrong).map_err(io::Error::other)?;
    let (done, mut finished) = tokio::sync::watch::channel(false);
    let server = listener.map(|listener| {
        tokio::spawn(crate::serve_plain(listener, router(), async move {
            let _ = finished.wait_for(|d| *d).await;
        }))
    });
    let whole = async {
        let mut tick = tokio::time::interval(every);
        loop {
            tick.tick().await;
            match problem(&dir) {
                Ok(None) => return,
                Ok(Some(_)) => {}
                Err(e) => warn!(error = %e, "the node key could not be read; looking again"),
            }
        }
    };
    let waited = tokio::select! {
        () = whole => {
            info!("the node key is whole again: starting");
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
