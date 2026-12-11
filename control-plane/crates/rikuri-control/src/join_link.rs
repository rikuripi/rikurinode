//! The node join over one connection (household plan P4): red stub.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

use std::fmt;
use std::future::Future;

use tokio::io::{AsyncRead, AsyncWrite};

use crate::join::{Check, Code, CodeGate, JoinError, SessionKey};
use crate::join_wire::{CHANNEL_LEN, WireError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkError {
    Io,
    Closed,
    Timeout,
    Wire(WireError),
    Unexpected,
    Join(JoinError),
    NotConfirmed,
    Refused,
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for LinkError {}

pub async fn host<S, F, Fut>(
    _stream: &mut S,
    _channel: [u8; CHANNEL_LEN],
    _code: &Code,
    _confirm: F,
) -> Result<SessionKey, LinkError>
where
    S: AsyncRead + AsyncWrite + Unpin,
    F: FnOnce(Check) -> Fut,
    Fut: Future<Output = bool>,
{
    Err(LinkError::Io)
}

pub async fn joiner<S, N, C>(
    _stream: &mut S,
    _channel: [u8; CHANNEL_LEN],
    _gate: &CodeGate,
    _now: N,
    _show: C,
) -> Result<SessionKey, LinkError>
where
    S: AsyncRead + AsyncWrite + Unpin,
    N: Fn() -> u64,
    C: FnOnce(Check),
{
    Err(LinkError::Io)
}
