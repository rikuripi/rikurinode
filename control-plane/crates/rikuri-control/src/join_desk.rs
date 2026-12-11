//! The new node's join desk (household plan P4; the owner's answers 1a and 2A
//! of 2026-12-11). RED STUB: refuses everything; the tests fail as
//! assertions. Record: docs/build-records/2026-12-11-household-t3-join.md

use std::fmt;
use std::future::Future;
use std::io;
use std::path::Path;
use std::sync::Arc;

use tokio::io::{AsyncRead, AsyncWrite, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc;

use crate::join::SessionKey;
use crate::join_link::LinkError;
use crate::join_wire::CHANNEL_LEN;
use crate::state::StateDir;

pub const SOCKET: &str = "join.sock";
pub const JOIN_ALPN: &[u8] = b"rikuri-join/1";
pub const MAX_REQUEST: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen {
    Code(String),
    Check(String),
    Refused(String),
    Proven,
}

impl Screen {
    pub fn line(&self) -> String {
        String::new()
    }

    pub fn parse(_line: &str) -> Option<Screen> {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeskError {
    NotArmed,
    Busy,
    Clock,
    Random,
    Link(LinkError),
}

impl fmt::Display for DeskError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("stub")
    }
}

impl std::error::Error for DeskError {}

pub struct JoinDesk;

pub struct Ticket {
    pub screen: mpsc::UnboundedReceiver<Screen>,
}

impl JoinDesk {
    pub fn new(_now: fn() -> Option<u64>) -> Arc<JoinDesk> {
        Arc::new(JoinDesk)
    }

    pub fn arm(self: &Arc<Self>) -> Result<Ticket, DeskError> {
        Err(DeskError::Random)
    }

    pub fn armed(&self) -> bool {
        false
    }

    pub async fn serve<S>(
        &self,
        _stream: &mut S,
        _channel: [u8; CHANNEL_LEN],
    ) -> Result<SessionKey, DeskError>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        Err(DeskError::NotArmed)
    }
}

pub fn bind_console(dir: &StateDir) -> io::Result<UnixListener> {
    UnixListener::bind(dir.path(SOCKET))
}

pub async fn serve_console(
    _listener: UnixListener,
    _desk: Arc<JoinDesk>,
    shutdown: impl Future<Output = ()>,
) {
    shutdown.await;
}

pub async fn ask(dir: &Path) -> io::Result<BufReader<UnixStream>> {
    Ok(BufReader::new(UnixStream::connect(dir.join(SOCKET)).await?))
}
