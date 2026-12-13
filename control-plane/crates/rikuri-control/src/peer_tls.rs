//! Node-to-node TLS (household plan P5): mutual TLS 1.3 where each side is
//! accepted only by its pinned node key from the household registry.
//!
//! RED PHASE STUB: refuses everything. Nothing calls it.
//! Record: docs/build-records/2026-12-13-household-t4b-election.md

use std::fmt;
use std::sync::Arc;

use rustls::{ClientConfig, ServerConfig, ServerConnection};

use crate::household::Registry;
use crate::node_key::NodeKey;

/// The ALPN protocol of node-to-node calls.
pub const PEER_ALPN: &[u8] = b"rikuri-peer-v1";

/// Who holds a key: the household's other, current nodes.
pub trait Peers: Send + Sync + fmt::Debug {
    /// The UUID of the peer whose pinned node key is `point`, if any.
    fn who(&self, point: &[u8]) -> Option<String>;
}

impl Peers for Registry {
    fn who(&self, _point: &[u8]) -> Option<String> {
        None
    }
}

#[derive(Debug)]
pub enum PeerTlsError {
    NotBuilt,
}

impl fmt::Display for PeerTlsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("node-to-node TLS not built")
    }
}

impl std::error::Error for PeerTlsError {}

/// The SubjectPublicKeyInfo of an uncompressed P-384 point.
pub fn spki(_point: &[u8]) -> Vec<u8> {
    Vec::new()
}

/// The server side: this node's key, and a peer accepted by `peers`.
pub fn server_config(
    _key: &NodeKey,
    _peers: Arc<dyn Peers>,
) -> Result<Arc<ServerConfig>, PeerTlsError> {
    Err(PeerTlsError::NotBuilt)
}

/// The client side: this node's key, and the server accepted only with the
/// pinned key `server_point`.
pub fn client_config(
    _key: &NodeKey,
    _server_point: &[u8],
) -> Result<Arc<ClientConfig>, PeerTlsError> {
    Err(PeerTlsError::NotBuilt)
}

/// After the handshake: the peer it proved to be.
pub fn peer_of(_conn: &ServerConnection, _peers: &dyn Peers) -> Option<String> {
    None
}
