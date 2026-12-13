//! Node-to-node TLS (household plan P5): mutual TLS 1.3 where each side is
//! accepted only by its pinned node key from the household registry, never
//! because the household CA signed something (every node holds the CA's
//! key, P1).
//!
//! Each side presents its node key as a raw public key (RFC 7250), not a
//! certificate: what is pinned is the key, so the handshake carries exactly
//! the key, compared byte for byte with the registry's, and proves its
//! possession by the handshake signature. No X.509 parsing, no CA, no names
//! or dates take part in the decision.
//!
//! - The server accepts a client only when its key is that of another,
//!   current node of the registry (`Peers::who`, asked at every handshake,
//!   so a node removed since the last call is refused at the next).
//! - The client accepts the server only when its key is the one pinned for
//!   the node it means to call.
//! - TLS 1.3 only, ECDSA P-384 with SHA-384 only, ALPN `rikuri-peer-v1`.
//!
//! Record: docs/build-records/2026-12-13-household-t4b-election.md

use std::fmt;
use std::sync::Arc;

use rustls::client::AlwaysResolvesClientRawPublicKeys;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls13_signature_with_raw_key};
use rustls::server::AlwaysResolvesServerRawPublicKeys;
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::sign::CertifiedKey;
use rustls::{
    ClientConfig, DigitallySignedStruct, DistinguishedName, Error, ServerConfig, ServerConnection,
    SignatureScheme,
};
use rustls_pki_types::{CertificateDer, ServerName, SubjectPublicKeyInfoDer, UnixTime};

use crate::household::Registry;
use crate::node_key::NodeKey;

/// The ALPN protocol of node-to-node calls.
pub const PEER_ALPN: &[u8] = b"rikuri-peer-v1";

/// The DER that precedes an uncompressed P-384 point in its
/// SubjectPublicKeyInfo: SEQUENCE { SEQUENCE { id-ecPublicKey, secp384r1 },
/// BIT STRING (no unused bits) }.
const SPKI_PREFIX: [u8; 23] = [
    0x30, 0x76, 0x30, 0x10, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x05, 0x2b,
    0x81, 0x04, 0x00, 0x22, 0x03, 0x62, 0x00,
];

/// Who holds a key: the household's other, current nodes.
pub trait Peers: Send + Sync + fmt::Debug {
    /// The UUID of the peer whose pinned node key is `point`, if any.
    fn who(&self, point: &[u8]) -> Option<String>;
}

impl Peers for Registry {
    fn who(&self, point: &[u8]) -> Option<String> {
        self.peer_with_key(point).map(str::to_owned)
    }
}

#[derive(Debug)]
pub enum PeerTlsError {
    /// rustls refused the configuration.
    Tls(Error),
}

impl fmt::Display for PeerTlsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PeerTlsError::Tls(e) => write!(f, "node-to-node TLS: {e}"),
        }
    }
}

impl std::error::Error for PeerTlsError {}

impl From<Error> for PeerTlsError {
    fn from(e: Error) -> Self {
        PeerTlsError::Tls(e)
    }
}

/// The SubjectPublicKeyInfo of an uncompressed P-384 point.
pub fn spki(point: &[u8]) -> Vec<u8> {
    let mut out = SPKI_PREFIX.to_vec();
    out.extend_from_slice(point);
    out
}

/// The point inside a P-384 SubjectPublicKeyInfo. Whatever follows the
/// prefix is compared whole with a pinned 97-byte point, so a shorter or
/// longer remainder never matches.
fn point_of(spki: &[u8]) -> Option<&[u8]> {
    spki.strip_prefix(SPKI_PREFIX.as_slice())
}

fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

fn certified(key: &NodeKey) -> Arc<CertifiedKey> {
    Arc::new(CertifiedKey::new(
        vec![CertificateDer::from(spki(key.public()))],
        key.tls_key(),
    ))
}

/// The one scheme advertised. The verifiers add no check of the scheme the
/// peer signed with (one was tried, and no test could tell it from none:
/// mutant P05): the key is a P-384 point, and webpki verifies a signature
/// only under an algorithm whose key identifier (type and curve) matches the
/// key's own.
const SCHEMES: [SignatureScheme; 1] = [SignatureScheme::ECDSA_NISTP384_SHA384];

fn verify_signature(
    provider: &CryptoProvider,
    message: &[u8],
    cert: &CertificateDer<'_>,
    dss: &DigitallySignedStruct,
) -> Result<HandshakeSignatureValid, Error> {
    verify_tls13_signature_with_raw_key(
        message,
        &SubjectPublicKeyInfoDer::from(cert.as_ref()),
        dss,
        &provider.signature_verification_algorithms,
    )
}

/// Unreachable: both configurations offer TLS 1.3 alone.
fn tls12_refused() -> Result<HandshakeSignatureValid, Error> {
    Err(Error::General(
        "node-to-node TLS is TLS 1.3 only".to_owned(),
    ))
}

fn not_pinned() -> Error {
    Error::InvalidCertificate(rustls::CertificateError::ApplicationVerificationFailure)
}

/// The server's check of a client: another, current node of the registry.
#[derive(Debug)]
struct PinnedClients {
    peers: Arc<dyn Peers>,
    provider: Arc<CryptoProvider>,
}

impl ClientCertVerifier for PinnedClients {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, Error> {
        match point_of(end_entity) {
            Some(point) if self.peers.who(point).is_some() => Ok(ClientCertVerified::assertion()),
            _ => Err(not_pinned()),
        }
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        tls12_refused()
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_signature(&self.provider, message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        SCHEMES.to_vec()
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}

/// The client's check of the server: the key pinned for the node it calls.
#[derive(Debug)]
struct PinnedServer {
    point: Vec<u8>,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for PinnedServer {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        match point_of(end_entity) {
            Some(point) if point == self.point.as_slice() => Ok(ServerCertVerified::assertion()),
            _ => Err(not_pinned()),
        }
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        tls12_refused()
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_signature(&self.provider, message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        SCHEMES.to_vec()
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}

/// The server side: this node's key, and a client accepted by `peers`.
pub fn server_config(
    key: &NodeKey,
    peers: Arc<dyn Peers>,
) -> Result<Arc<ServerConfig>, PeerTlsError> {
    let provider = provider();
    let verifier = Arc::new(PinnedClients {
        peers,
        provider: provider.clone(),
    });
    let mut config = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_client_cert_verifier(verifier)
        .with_cert_resolver(Arc::new(AlwaysResolvesServerRawPublicKeys::new(certified(
            key,
        ))));
    config.alpn_protocols = vec![PEER_ALPN.to_vec()];
    Ok(Arc::new(config))
}

/// The client side: this node's key, and the server accepted only with the
/// pinned key `server_point`.
pub fn client_config(
    key: &NodeKey,
    server_point: &[u8],
) -> Result<Arc<ClientConfig>, PeerTlsError> {
    let provider = provider();
    let verifier = Arc::new(PinnedServer {
        point: server_point.to_vec(),
        provider: provider.clone(),
    });
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_client_cert_resolver(Arc::new(AlwaysResolvesClientRawPublicKeys::new(certified(
            key,
        ))));
    config.alpn_protocols = vec![PEER_ALPN.to_vec()];
    Ok(Arc::new(config))
}

/// After the handshake: the peer the client proved to be, asked of `peers`
/// again (the verifier accepted the key a moment ago).
pub fn peer_of(conn: &ServerConnection, peers: &dyn Peers) -> Option<String> {
    let presented = conn.peer_certificates()?;
    let [only] = presented else { return None };
    peers.who(point_of(only)?)
}
