//! The node with its node key lost or damaged (household plan P5; task 2's
//! flagged concern 2, closed in task 3 before any registry is written). Once
//! a household registry exists, other nodes know this node by its key, so a
//! new key is never made by itself, and a damaged key is never replaced by
//! itself either (with no registry, the boot replaces a damaged key and logs
//! it: the owner's answer 2a, 2026-12-11). Instead of stopping (which the greenboot required check
//! would count toward rolling an update back, and no image can bring a key
//! back), the daemon serves no website: the plain listener answers every
//! request 503, says what happened and where to look, and carries
//! [`HEADER`], which the greenboot check reads; [`MARK`] tells the node's
//! screen. Every [`EVERY`] it looks for a whole key again, then boots. At
//! the screen the owner may type `LEAVE` ([`leave`], the owner's answer 1a,
//! 2026-12-11): the node forgets its household and starts over as a new
//! unclaimed node, to be added again with "Add a node".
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
by its key. Go to the node and read the node's screen.\n";

/// What is wrong with the node key, if anything stops the node from booting
/// with it: damaged or missing while a household registry exists, or a leave
/// cut short. `None` when it loads, or when no registry needs it (the boot
/// makes one, for a damaged key too: the owner's answer 2a, 2026-12-11).
pub fn problem(dir: &StateDir) -> Result<Option<String>, StateError> {
    if dir.read(LEAVING)?.is_some() {
        return Ok(Some(CUT_SHORT.to_owned()));
    }
    let wrong = match node_key::load(dir) {
        Ok(Some(_)) => return Ok(None),
        Err(NodeKeyError::State(e)) => return Err(e),
        Err(e) => e,
        Ok(None) => NodeKeyError::Lost,
    };
    // Read, not `exists`: a registry that cannot be read is an error, never
    // taken for an absent one (as `node_key::ensure` reads it).
    Ok(dir.read(household::FILE)?.map(|_| wrong.to_string()))
}

/// In the state folder while the node leaves its household at the screen
/// (`LEAVE`, owner's answer 1a, 2026-12-11): the leave was begun and is not
/// finished. Written first and removed last, so a leave cut short is seen,
/// by [`problem`] and by the next boot, which finishes it.
pub const LEAVING: &str = "leaving-household";
/// Held while a leave forgets the folder, and by the boot that finishes one.
const LEAVE_LOCK: &str = "leave.lock";
const CUT_SHORT: &str = "leaving the household was cut short: type LEAVE again, or restart \
the node, to finish it";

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
pub fn leave(dir: &StateDir) -> Result<(), LeaveError> {
    let _held = dir.lock(LEAVE_LOCK)?;
    if dir.read(LEAVING)?.is_none() && problem(dir)?.is_none() {
        return Err(LeaveError::KeyWhole);
    }
    dir.write(LEAVING, b"")?;
    forget(dir, LEAVING)?;
    // The screen has no log: the waiting daemon logs the leave when it
    // sees the folder forgotten (`Waited::Left`).
    Ok(())
}

/// Finishes a leave cut short ([`LEAVING`] still there); `true` when one was.
pub fn finish_leave(dir: &StateDir) -> Result<bool, StateError> {
    let _held = dir.lock(LEAVE_LOCK)?;
    if dir.read(LEAVING)?.is_none() {
        return Ok(false);
    }
    forget(dir, LEAVING)?;
    warn!("a leave of the household cut short was finished: this node starts over as a new node");
    Ok(true)
}

/// Removes every file in the folder but the `.lock` files (another process
/// may hold one: removing it would let a second holder in), in name order,
/// `mark` last ([`LEAVING`] for a leave, `boot::JOINING` for an
/// install cut short). Anything that cannot be removed (never a folder in a
/// real one) stops it with an error, and `mark` stays.
pub(crate) fn forget(dir: &StateDir, mark: &str) -> Result<(), StateError> {
    let io = |source| StateError::Io {
        path: dir.root().to_path_buf(),
        source,
    };
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir.root()).map_err(io)? {
        let name = entry.map_err(io)?.file_name();
        // A name that is not UTF-8 is never one the node writes; it is
        // refused by name, never skipped.
        let Some(name) = name.to_str() else {
            return Err(io(io::Error::other(format!(
                "{name:?} in the state folder is not a name the node writes"
            ))));
        };
        if name.ends_with(".lock") || name == mark {
            continue;
        }
        names.push(name.to_owned());
    }
    // In name order, so that a failure stops at the same file every time.
    names.sort();
    for name in names {
        dir.remove(&name)?;
    }
    dir.remove(mark).map(|_| ())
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
    /// The owner typed `LEAVE` at the screen and the folder was forgotten:
    /// the caller boots again, as a new node.
    Left,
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
        let gate = crate::serve::Gate::new(crate::serve::Limits::NODE);
        tokio::spawn(crate::serve_plain(listener, router(), gate, async move {
            let _ = finished.wait_for(|d| *d).await;
        }))
    });
    let whole = async {
        let mut tick = tokio::time::interval(every);
        loop {
            tick.tick().await;
            match problem(&dir) {
                // No node key and no node record: the folder was forgotten
                // by LEAVE at the screen (the owner's answer 1a).
                Ok(None) if !dir.exists(node_key::FILE) && !dir.exists(crate::boot::NODE_FILE) => {
                    return Waited::Left;
                }
                Ok(None) => return Waited::Whole,
                Ok(Some(_)) => {}
                Err(e) => warn!(error = %e, "the node key could not be read; looking again"),
            }
        }
    };
    let waited = tokio::select! {
        waited = whole => {
            match waited {
                Waited::Left => warn!(
                    "this node left its household at its screen (LEAVE): it starts over as a \
                     new node, with no owner and a new certificate"
                ),
                _ => info!("the node key is whole again: starting"),
            }
            waited
        }
        () = stop => Waited::Stopped,
    };
    let _ = done.send(true);
    if let Some(server) = server {
        server.await.map_err(io::Error::other)??;
    }
    Ok(waited)
}
