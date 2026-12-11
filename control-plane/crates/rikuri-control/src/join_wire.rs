//! The node join on the wire (household plan P4): the TLS client the host
//! uses to reach the new node, the channel value both sides feed into
//! `join.rs`, and the join's messages as size-capped JSON. Red stub.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

use std::fmt;
use std::sync::Arc;

use rustls::{ClientConfig, ConnectionCommon};

use crate::join::{Commit, Offer, Proof, Reveal};

pub const MAX_BYTES: usize = 2048;
pub const EXPORTER_LABEL: &[u8] = b"EXPORTER-rikuri-node-join-v1";
pub const CHANNEL_LEN: usize = 48;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Commit(Commit),
    Offer(Offer),
    Reveal(Reveal),
    HostProof(Proof),
    JoinerProof(Proof),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireError {
    TooLarge,
    Malformed,
    WrongLength,
    Exporter,
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for WireError {}

pub fn encode(_step: &Step) -> Vec<u8> {
    Vec::new()
}

pub fn decode(_bytes: &[u8]) -> Result<Step, WireError> {
    Err(WireError::Malformed)
}

pub fn channel<D>(_conn: &ConnectionCommon<D>) -> Result<[u8; CHANNEL_LEN], WireError> {
    Err(WireError::Exporter)
}

pub fn host_client_config() -> Arc<ClientConfig> {
    Arc::new(
        ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap_or_else(|_| unreachable!())
            .with_root_certificates(rustls::RootCertStore::empty())
            .with_no_client_auth(),
    )
}
