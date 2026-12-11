//! The node join on the wire (household plan P4): the TLS client the host
//! uses to reach the new node, the channel value both sides feed into
//! `join.rs`, and the join's messages as size-capped JSON.
//!
//! The new node has no household CA yet, so the host cannot check its
//! certificate: the host's client accepts any certificate, over TLS 1.3 only,
//! and the join exchange decides instead. Both ends take the connection's
//! TLS exporter value (RFC 8446 §7.5) under a label of our own as `join.rs`'s
//! `channel`: a relay that ends TLS on both sides makes two connections with
//! two different values, so the proofs fail and the checks differ. This
//! client is for the join only; every other node-to-node call pins the
//! peer's node key (P5).
//! Record: docs/build-records/2026-12-11-household-t3-join.md

use std::fmt;
use std::sync::Arc;

use base64ct::{Base64, Encoding};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls13_signature};
use rustls::{ClientConfig, ConnectionCommon, DigitallySignedStruct, SignatureScheme};
use rustls_pki_types::{CertificateDer, ServerName, UnixTime};
use serde::{Deserialize, Serialize};

use crate::join::{Commit, NONCE_LEN, Offer, PROOF_LEN, PUBLIC_LEN, Proof, Reveal};

/// The largest join message; the largest real one is under 300 bytes.
pub const MAX_BYTES: usize = 2048;
/// The exporter label both ends use.
pub const EXPORTER_LABEL: &[u8] = b"EXPORTER-rikuri-node-join-v1";
/// The ALPN protocol the host's join client offers, and the only one; the
/// node's HTTPS listener hands a connection that negotiated it to the join
/// desk instead of the pages.
pub const JOIN_ALPN: &[u8] = b"rikuri-join/1";
pub const CHANNEL_LEN: usize = 48;

/// One message of the join, in protocol order.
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
    /// Larger than [`MAX_BYTES`]: refused before parsing.
    TooLarge,
    /// Not JSON of a known step, an unknown field, or not base64.
    Malformed,
    /// A key, nonce, commitment or proof of the wrong length.
    WrongLength,
    /// The TLS connection gave no exporter value.
    Exporter,
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WireError::TooLarge => write!(f, "the join message is larger than {MAX_BYTES} bytes"),
            WireError::Malformed => f.write_str("the join message is malformed"),
            WireError::WrongLength => {
                f.write_str("a field of the join message has the wrong length")
            }
            WireError::Exporter => f.write_str("the TLS connection gave no exporter value"),
        }
    }
}

impl std::error::Error for WireError {}

#[derive(Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case", deny_unknown_fields)]
enum Wire {
    Commit { commit: String },
    Offer { public: String, nonce: String },
    Reveal { public: String, nonce: String },
    HostProof { proof: String },
    JoinerProof { proof: String },
}

fn b64(data: &[u8]) -> String {
    Base64::encode_string(data)
}

fn fixed<const N: usize>(text: &str) -> Result<[u8; N], WireError> {
    let bytes = Base64::decode_vec(text).map_err(|_| WireError::Malformed)?;
    bytes.try_into().map_err(|_| WireError::WrongLength)
}

fn public(text: &str) -> Result<Vec<u8>, WireError> {
    Ok(fixed::<PUBLIC_LEN>(text)?.to_vec())
}

pub fn encode(step: &Step) -> Vec<u8> {
    let wire = match step {
        Step::Commit(c) => Wire::Commit { commit: b64(&c.0) },
        Step::Offer(o) => Wire::Offer {
            public: b64(&o.public),
            nonce: b64(&o.nonce),
        },
        Step::Reveal(r) => Wire::Reveal {
            public: b64(&r.public),
            nonce: b64(&r.nonce),
        },
        Step::HostProof(p) => Wire::HostProof { proof: b64(&p.0) },
        Step::JoinerProof(p) => Wire::JoinerProof { proof: b64(&p.0) },
    };
    // A tag and strings only: serde_json cannot fail on it.
    serde_json::to_vec(&wire).unwrap_or_default()
}

pub fn decode(bytes: &[u8]) -> Result<Step, WireError> {
    if bytes.len() > MAX_BYTES {
        return Err(WireError::TooLarge);
    }
    let wire: Wire = serde_json::from_slice(bytes).map_err(|_| WireError::Malformed)?;
    Ok(match wire {
        Wire::Commit { commit } => Step::Commit(Commit(fixed::<48>(&commit)?)),
        Wire::Offer { public: p, nonce } => Step::Offer(Offer {
            public: public(&p)?,
            nonce: fixed::<NONCE_LEN>(&nonce)?,
        }),
        Wire::Reveal { public: p, nonce } => Step::Reveal(Reveal {
            public: public(&p)?,
            nonce: fixed::<NONCE_LEN>(&nonce)?,
        }),
        Wire::HostProof { proof } => Step::HostProof(Proof(fixed::<PROOF_LEN>(&proof)?)),
        Wire::JoinerProof { proof } => Step::JoinerProof(Proof(fixed::<PROOF_LEN>(&proof)?)),
    })
}

/// The connection's exporter value under [`EXPORTER_LABEL`]: the same at
/// both ends of one TLS connection, different on any other.
pub fn channel<D>(conn: &ConnectionCommon<D>) -> Result<[u8; CHANNEL_LEN], WireError> {
    conn.export_keying_material([0u8; CHANNEL_LEN], EXPORTER_LABEL, None)
        .map_err(|_| WireError::Exporter)
}

/// Accepts the new node's certificate whatever it is (the join exchange
/// authenticates instead), but still checks the handshake signature, so the
/// server holds the key of the certificate it sent. TLS 1.3 only.
#[derive(Debug)]
struct AnyJoinerCertificate(Arc<CryptoProvider>);

impl ServerCertVerifier for AnyJoinerCertificate {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General(
            "the node join uses TLS 1.3 only".to_owned(),
        ))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// The host's TLS client for reaching a new node: TLS 1.3 only, any
/// certificate (see the module comment).
pub fn host_client_config() -> Arc<ClientConfig> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let verifier = Arc::new(AnyJoinerCertificate(provider.clone()));
    let config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map(|b| {
            b.dangerous()
                .with_custom_certificate_verifier(verifier)
                .with_no_client_auth()
        });
    match config {
        Ok(mut config) => {
            config.alpn_protocols = vec![JOIN_ALPN.to_vec()];
            Arc::new(config)
        }
        // ring's provider supports TLS 1.3; the tests build this on every run.
        Err(e) => unreachable!("ring's provider refused TLS 1.3: {e}"),
    }
}
