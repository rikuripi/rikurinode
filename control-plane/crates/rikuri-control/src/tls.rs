//! The node's own certificate authority and the server certificate it signs
//! (D10): made at first start, kept as DER under the state folder. The CA is
//! never re-issued by itself, so a browser that installed it keeps trusting
//! the node: once the node has started, a CA gone (half or whole) is a lost
//! identity, and only the owner makes a new one, at the node's screen
//! (`recreate_ca`; #186 H8);
//! the server certificate is re-issued when the node's names or its LAN
//! address change, or it expires within 30 days, and served to new
//! connections without a restart (stage 1 change 5c.2). HTTPS is rustls with
//! the `ring` provider, TLS 1.3 and 1.2, HTTP/1.1 only.
//!
//! Keys are ECDSA P-384 since D28 (2026-12-08); a CA made before then is
//! P-256, still read and used, and its server certificates get P-384 keys.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::{Arc, RwLock};

use base64ct::{Base64, Encoding};
use rcgen::{
    BasicConstraints, CertificateParams, CidrSubnet, DistinguishedName, DnType,
    ExtendedKeyUsagePurpose, GeneralSubtree, IsCa, Issuer, KeyPair, KeyUsagePurpose,
    NameConstraints, PKCS_ECDSA_P256_SHA256, PKCS_ECDSA_P384_SHA384, SignatureAlgorithm,
};
use rustls::ServerConfig;
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use rustls_pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use serde::{Deserialize, Serialize};
use time::{Duration, OffsetDateTime};

use crate::names::Names;
use crate::random;
use crate::state::{StateDir, StateError};

pub const CA_KEY: &str = "ca.key.der";
pub const CA_CERT: &str = "ca.crt.der";
pub const SERVER_KEY: &str = "server.key.der";
pub const SERVER_CERT: &str = "server.crt.der";
pub const SERVER_META: &str = "server.json";
pub const CA_DAYS: i64 = 3650;
/// Under Apple's limit for certificates from private roots (825 days) with
/// room to spare, and re-issued 30 days before the end.
pub const SERVER_DAYS: i64 = 397;
pub const RENEW_WITHIN_DAYS: i64 = 30;
const CA_NAME: &str = "Rikuri Node CA";
const SERVER_NAME: &str = "Rikuri Node";
/// Every key the node makes from now on: ECDSA P-384 (D28, owner 2026-12-08).
const NEW_KEYS: &SignatureAlgorithm = &PKCS_ECDSA_P384_SHA384;
/// The CA keys the node reads: P-384, and P-256 for a CA made before D28,
/// which the owner's devices already trust and which is never re-made by
/// itself (#186 H8). Each tries only its own curve: ring refuses a key whose
/// curve is not the algorithm's.
const CA_KEYS: [&SignatureAlgorithm; 2] = [&PKCS_ECDSA_P384_SHA384, &PKCS_ECDSA_P256_SHA256];

/// The CA key in `der`, read with the first algorithm of [`CA_KEYS`] whose
/// curve it is, or `None`.
fn read_ca_key(der: &[u8]) -> Option<KeyPair> {
    CA_KEYS.iter().find_map(|alg| {
        KeyPair::from_pkcs8_der_and_sign_algo(&PrivatePkcs8KeyDer::from(der.to_vec()), alg).ok()
    })
}

/// What the server certificate was issued for, kept beside it so the names and
/// the dates can be compared without parsing X.509.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerMeta {
    pub names: Vec<String>,
    pub not_before_unix: i64,
    pub not_after_unix: i64,
}

/// The server certificate new connections get. One per daemon, shared by its
/// TLS config; `refresh` replaces what it holds, and connections already open
/// keep the certificate they began with. It remembers the CA (DER) it was
/// issued under, the one the daemon serves at `/ca.crt`: `refresh` issues only
/// under that CA, never a new one.
pub struct CurrentCert {
    key: RwLock<Arc<CertifiedKey>>,
    ca: Vec<u8>,
}

impl CurrentCert {
    fn new(key: Arc<CertifiedKey>, ca: Vec<u8>) -> Self {
        CurrentCert {
            key: RwLock::new(key),
            ca,
        }
    }

    /// The certificate (DER) a new connection would get now.
    pub fn der(&self) -> Vec<u8> {
        self.get()
            .cert
            .first()
            .map(|c| c.to_vec())
            .unwrap_or_default()
    }

    fn get(&self) -> Arc<CertifiedKey> {
        // A poisoned lock still holds a whole Arc: a writer only ever swaps it.
        self.key.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set(&self, key: Arc<CertifiedKey>) {
        *self.key.write().unwrap_or_else(|e| e.into_inner()) = key;
    }
}

impl fmt::Debug for CurrentCert {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CurrentCert")
    }
}

impl ResolvesServerCert for CurrentCert {
    fn resolve(&self, _hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(self.get())
    }
}

pub struct Identity {
    pub ca_der: Vec<u8>,
    pub ca_pem: String,
    pub ca_fingerprint: String,
    pub server_der: Vec<u8>,
    pub server_meta: ServerMeta,
    pub config: Arc<ServerConfig>,
    /// What `config` serves; `refresh` swaps it.
    pub current: Arc<CurrentCert>,
    pub ca_created: bool,
    pub server_issued: bool,
}

impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Identity")
            .field("ca_fingerprint", &self.ca_fingerprint)
            .field("server_meta", &self.server_meta)
            .field("ca_created", &self.ca_created)
            .field("server_issued", &self.server_issued)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub enum TlsError {
    State(StateError),
    Certificate(rcgen::Error),
    Rustls(rustls::Error),
    /// The CA in the state folder is missing or not the one being served:
    /// `refresh` re-issues nothing rather than make or use another CA.
    CaChanged,
    /// The CA of a node that has started before is gone, half or whole
    /// (#186 H8): it is never re-issued by itself; the owner makes a new one
    /// at the node's screen (`recreate_ca`). Says which files are missing.
    IdentityLost(String),
    /// `recreate_ca` on a CA that is whole: it replaces nothing.
    CaWhole,
}

impl fmt::Display for TlsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TlsError::State(e) => write!(f, "TLS identity: {e}"),
            TlsError::Certificate(e) => write!(f, "TLS identity: certificate: {e}"),
            TlsError::Rustls(e) => write!(f, "TLS identity: {e}"),
            TlsError::CaChanged => f.write_str(
                "TLS identity: the CA in the state folder is missing or is not the one being served",
            ),
            TlsError::IdentityLost(missing) => write!(
                f,
                "TLS identity lost: {missing}; the node makes no new CA by itself, the owner does at its screen"
            ),
            TlsError::CaWhole => f.write_str("TLS identity: the CA is whole; nothing to replace"),
        }
    }
}

impl std::error::Error for TlsError {}

impl From<StateError> for TlsError {
    fn from(e: StateError) -> Self {
        TlsError::State(e)
    }
}

impl From<rcgen::Error> for TlsError {
    fn from(e: rcgen::Error) -> Self {
        TlsError::Certificate(e)
    }
}

impl From<rustls::Error> for TlsError {
    fn from(e: rustls::Error) -> Self {
        TlsError::Rustls(e)
    }
}

/// The CA's parameters, the same at creation and whenever it signs: the
/// issuer's name and key usages come from here, not from parsing its
/// certificate.
fn ca_params() -> CertificateParams {
    let mut params = CertificateParams::default();
    let mut dn = DistinguishedName::new();
    dn.push(DnType::CommonName, CA_NAME);
    params.distinguished_name = dn;
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.name_constraints = Some(household_constraints());
    params.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::CrlSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    params
}

/// The DNS names a household CA may vouch for (D29, P1): `.local` and the
/// names under it, and `localhost`, which every certificate names and which
/// no other machine can answer for.
const HOUSEHOLD_DNS: [&str; 2] = ["local", "localhost"];

/// The addresses a household CA may vouch for (D29, P1): loopback and the
/// private and link-local ranges a household's network uses. One table feeds
/// both the CA's constraints and [`in_household`], so they cannot drift.
const HOUSEHOLD_RANGES: [(IpAddr, u8); 8] = [
    (IpAddr::V4(Ipv4Addr::new(127, 0, 0, 0)), 8),
    (IpAddr::V4(Ipv4Addr::new(10, 0, 0, 0)), 8),
    (IpAddr::V4(Ipv4Addr::new(172, 16, 0, 0)), 12),
    (IpAddr::V4(Ipv4Addr::new(192, 168, 0, 0)), 16),
    (IpAddr::V4(Ipv4Addr::new(169, 254, 0, 0)), 16),
    (IpAddr::V6(Ipv6Addr::LOCALHOST), 128),
    (IpAddr::V6(Ipv6Addr::new(0xfc00, 0, 0, 0, 0, 0, 0, 0)), 7),
    (IpAddr::V6(Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 0)), 10),
];

/// The household CA's name constraints (RFC 5280 §4.2.1.10; rcgen marks them
/// critical): a client that enforces them refuses a certificate it signs for
/// any other name, so a stolen node's CA key cannot pose as a public site.
fn household_constraints() -> NameConstraints {
    let dns = HOUSEHOLD_DNS
        .iter()
        .map(|name| GeneralSubtree::DnsName((*name).to_owned()));
    let ips = HOUSEHOLD_RANGES
        .iter()
        .map(|(ip, prefix)| GeneralSubtree::IpAddress(CidrSubnet::from_addr_prefix(*ip, *prefix)));
    NameConstraints {
        permitted_subtrees: dns.chain(ips).collect(),
        excluded_subtrees: Vec::new(),
    }
}

/// Whether `ip` lies inside one of the household CA's permitted ranges.
pub fn in_household(ip: IpAddr) -> bool {
    HOUSEHOLD_RANGES
        .iter()
        .any(|(net, prefix)| match (net, ip) {
            (IpAddr::V4(net), IpAddr::V4(ip)) => {
                let mask = u32::MAX.checked_shl(32 - u32::from(*prefix)).unwrap_or(0);
                u32::from(ip) & mask == u32::from(*net)
            }
            (IpAddr::V6(net), IpAddr::V6(ip)) => {
                let mask = u128::MAX.checked_shl(128 - u32::from(*prefix)).unwrap_or(0);
                u128::from(ip) & mask == u128::from(*net)
            }
            _ => false,
        })
}

/// The log line for a LAN address left out of the certificate: one outside
/// the CA's ranges would make a client that enforces them refuse the whole
/// certificate.
pub fn left_out_message(ip: IpAddr) -> String {
    format!(
        "TLS identity: the LAN address {ip} is outside the household's private ranges; \
         the certificate leaves it out, so open the node by its name"
    )
}

/// Whether the household CA may vouch for `name`, a configured name or an
/// address written as one (PR #217 review, round 1): the same tables as the
/// CA's constraints, so they cannot drift. A DNS constraint covers the name
/// itself and every name under it (RFC 5280 §4.2.1.10).
pub fn name_in_household(name: &str) -> bool {
    if let Ok(ip) = name.parse::<IpAddr>() {
        return in_household(ip);
    }
    HOUSEHOLD_DNS.iter().any(|base| {
        name == *base
            || name
                .strip_suffix(base)
                .is_some_and(|rest| rest.ends_with('.'))
    })
}

/// The log line for a configured name left out of the certificate.
pub fn name_left_out_message(name: &str) -> String {
    format!(
        "TLS identity: the configured name {name} ({ENV}) is outside the household's \
         .local names and private ranges; the certificate leaves it out, so open the node by \
         its .local name",
        ENV = crate::names::ENV
    )
}

/// The names the server certificate carries: the node's names the household
/// CA may vouch for ([`name_in_household`]; any other would make a client
/// that enforces its constraints refuse the whole certificate), the
/// loopback addresses and, when it has one inside the household's ranges,
/// the node's LAN address (a browser reaches the node by it where `.local`
/// does not resolve), sorted, so the same set always compares equal. No
/// shared `rikuri.local` (household-https-plan.md §11 R9, W3): nothing
/// answers it in Stage 1, so it would only be a name a stolen key could pose
/// as; a certificate an earlier build issued with it is re-issued at boot,
/// since its names no longer compare equal.
pub fn san_names(names: &Names, lan: Option<IpAddr>) -> Vec<String> {
    let mut all: Vec<String> = names
        .iter()
        .filter(|name| name_in_household(name))
        .map(str::to_owned)
        .collect();
    all.push("127.0.0.1".to_owned());
    all.push("::1".to_owned());
    if let Some(ip) = lan.filter(|ip| in_household(*ip)) {
        all.push(ip.to_string());
    }
    all.sort();
    all.dedup();
    all
}

/// The name constraints extension's identifier (2.5.29.30), then
/// `critical: TRUE`, as every household CA made since 2026-12-11 carries it.
const CRITICAL_NAME_CONSTRAINTS_DER: &[u8] = &[0x06, 0x03, 0x55, 0x1D, 0x1E, 0x01, 0x01, 0xFF];

/// What keeps `key` and `cert` from being a household CA a node may take
/// at a join (household task 3, spec §0c item 5), or `None`: the key is not
/// a P-384 PKCS#8 key, it does not belong to the certificate (its public
/// point is not in it), or the certificate carries no critical name
/// constraints (a CA made before 2026-12-11, which T28 says cannot host or
/// join a household). The host sending them was authenticated by the join
/// code, so this guards against its mistakes, not a forger.
pub fn household_ca_problem(key: &[u8], cert: &[u8]) -> Option<String> {
    let Ok(key) =
        KeyPair::from_pkcs8_der_and_sign_algo(&PrivatePkcs8KeyDer::from(key.to_vec()), NEW_KEYS)
    else {
        return Some("the household CA key is not a P-384 key".to_owned());
    };
    let public = key.public_key_raw();
    if !cert.windows(public.len()).any(|w| w == public) {
        return Some("the household CA key and certificate do not match".to_owned());
    }
    if !cert
        .windows(CRITICAL_NAME_CONSTRAINTS_DER.len())
        .any(|w| w == CRITICAL_NAME_CONSTRAINTS_DER)
    {
        return Some(
            "the household CA has no name constraints (it was made before 2026-12-11)".to_owned(),
        );
    }
    None
}

/// What keeps the CA in the state folder from being whole, or `None`: a file
/// missing, a key that cannot be read, or a key and a certificate that do not
/// belong together (#186 H8).
pub fn ca_problem(dir: &StateDir) -> Result<Option<String>, TlsError> {
    let (key, cert) = (dir.read(CA_KEY)?, dir.read(CA_CERT)?);
    let (Some(key), Some(cert)) = (key.as_ref(), cert.as_ref()) else {
        let missing: Vec<&str> = [(CA_KEY, &key), (CA_CERT, &cert)]
            .into_iter()
            .filter(|(_, file)| file.is_none())
            .map(|(name, _)| name)
            .collect();
        return Ok(Some(format!(
            "missing from the state folder: {}",
            missing.join(", ")
        )));
    };
    let Some(key) = read_ca_key(key) else {
        return Ok(Some("the CA key cannot be read".to_owned()));
    };
    // The key's public point appears in the certificate it belongs to.
    let public = key.public_key_raw();
    if !cert.windows(public.len()).any(|w| w == public) {
        return Ok(Some("the CA key and certificate do not match".to_owned()));
    }
    Ok(None)
}

/// At a first start only (`boot`: no `node.json` yet, so no device can have
/// installed a CA from this folder): makes the CA where it is not whole,
/// replacing any half left, then loads as [`load`] does.
pub fn load_or_create(
    dir: &StateDir,
    names: &Names,
    lan: Option<IpAddr>,
    now: OffsetDateTime,
) -> Result<Identity, TlsError> {
    let created = ca_problem(dir)?.is_some();
    if created {
        make_ca(dir, now)?;
    }
    let mut identity = load(dir, names, lan, now)?;
    identity.ca_created = created;
    Ok(identity)
}

/// The owner's new CA, typed for at the node's screen (#186 H8): only where
/// the CA is not whole. The leftover half goes, and the server certificate
/// with it, which the new CA did not sign. Returns the new CA's fingerprint.
pub fn recreate_ca(dir: &StateDir, now: OffsetDateTime) -> Result<String, TlsError> {
    if ca_problem(dir)?.is_none() {
        return Err(TlsError::CaWhole);
    }
    let der = make_ca(dir, now)?;
    Ok(random::fingerprint(&der))
}

/// A new CA in the state folder. The server certificate the old one signed
/// goes first: it must never be served under the new one. Then the key, then
/// the certificate, each replacing the old file whole. Between the two the
/// folder may hold the new key beside the old certificate: `ca_problem` finds
/// they do not match, so nothing takes that for a CA, and a power cut there
/// leaves a lost identity the owner can remake (repair 1, verifier I3).
/// Returns its DER.
fn make_ca(dir: &StateDir, now: OffsetDateTime) -> Result<Vec<u8>, TlsError> {
    for file in [SERVER_META, SERVER_CERT, SERVER_KEY] {
        dir.remove(file)?;
    }
    let key = KeyPair::generate_for(NEW_KEYS)?;
    let mut params = ca_params();
    params.not_before = now - Duration::minutes(5);
    params.not_after = now + Duration::days(CA_DAYS);
    let cert = params.self_signed(&key)?;
    dir.write(CA_KEY, &key.serialize_der())?;
    dir.write(CA_CERT, cert.der().as_ref())?;
    Ok(cert.der().to_vec())
}

/// Loads the identity from the state folder. The CA must be whole: a missing
/// half or both is [`TlsError::IdentityLost`], and nothing is written. The
/// server certificate is issued whenever its names, the LAN address or its
/// dates no longer serve.
pub fn load(
    dir: &StateDir,
    names: &Names,
    lan: Option<IpAddr>,
    now: OffsetDateTime,
) -> Result<Identity, TlsError> {
    if let Some(problem) = ca_problem(dir)? {
        return Err(TlsError::IdentityLost(problem));
    }
    let (Some(key), Some(ca_der)) = (dir.read(CA_KEY)?, dir.read(CA_CERT)?) else {
        return Err(TlsError::IdentityLost(
            "a CA file went missing while read".to_owned(),
        ));
    };
    // ca_problem read it a moment ago; a key changed in between is a lost CA.
    let Some(ca_key) = read_ca_key(&key) else {
        return Err(TlsError::IdentityLost(
            "the CA key cannot be read".to_owned(),
        ));
    };

    let wanted = san_names(names, lan);
    let meta: Option<ServerMeta> = dir.read_json(SERVER_META)?;
    let renew_at = (now + Duration::days(RENEW_WITHIN_DAYS)).unix_timestamp();
    let reuse = meta.as_ref().is_some_and(|m| {
        m.names == wanted
            && m.not_after_unix > renew_at
            && m.not_before_unix <= now.unix_timestamp()
    }) && dir.exists(SERVER_KEY)
        && dir.exists(SERVER_CERT);
    let (server_key_der, server_der, server_meta, server_issued) = match (reuse, meta) {
        (true, Some(meta)) => (
            dir.read(SERVER_KEY)?.unwrap_or_default(),
            dir.read(SERVER_CERT)?.unwrap_or_default(),
            meta,
            false,
        ),
        _ => {
            if let Some(ip) = lan.filter(|ip| !in_household(*ip)) {
                tracing::warn!("{}", left_out_message(ip));
            }
            for name in names.iter().filter(|name| !name_in_household(name)) {
                tracing::warn!("{}", name_left_out_message(name));
            }
            let key = KeyPair::generate_for(NEW_KEYS)?;
            let mut params = CertificateParams::new(wanted.clone())?;
            let mut dn = DistinguishedName::new();
            dn.push(DnType::CommonName, SERVER_NAME);
            params.distinguished_name = dn;
            params.is_ca = IsCa::ExplicitNoCa;
            params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
            params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
            params.use_authority_key_identifier_extension = true;
            params.not_before = now - Duration::minutes(5);
            params.not_after = now + Duration::days(SERVER_DAYS);
            let issuer = Issuer::new(ca_params(), ca_key);
            let cert = params.signed_by(&key, &issuer)?;
            let meta = ServerMeta {
                names: wanted,
                not_before_unix: params.not_before.unix_timestamp(),
                not_after_unix: params.not_after.unix_timestamp(),
            };
            dir.write(SERVER_KEY, &key.serialize_der())?;
            dir.write(SERVER_CERT, cert.der().as_ref())?;
            dir.write_json(SERVER_META, &meta)?;
            (key.serialize_der(), cert.der().to_vec(), meta, true)
        }
    };

    let key = rustls::crypto::ring::sign::any_supported_type(&PrivateKeyDer::Pkcs8(
        PrivatePkcs8KeyDer::from(server_key_der),
    ))?;
    let certified = Arc::new(CertifiedKey::new(
        vec![CertificateDer::from(server_der.clone())],
        key,
    ));
    certified.keys_match()?;
    let current = Arc::new(CurrentCert::new(certified, ca_der.clone()));
    let mut config = ServerConfig::builder()
        .with_no_client_auth()
        .with_cert_resolver(current.clone());
    // HTTP/1.1 only (household-https-plan.md §11 R9, W1 and W2): a client
    // that offers only another protocol, such as the join's or the
    // heartbeats' that earlier builds spoke, is refused at the handshake.
    config.alpn_protocols = vec![b"http/1.1".to_vec()];

    Ok(Identity {
        ca_pem: pem(&ca_der),
        ca_fingerprint: random::fingerprint(&ca_der),
        ca_der,
        server_der,
        server_meta,
        config: Arc::new(config),
        current,
        ca_created: false,
        server_issued,
    })
}

/// Re-checks the server certificate against the node's names, `lan` and the
/// date. If the node's CA in the state folder is missing or not the one
/// `current` was issued under, re-issues nothing (`CaChanged`). If the
/// certificate no longer serves, re-issues it from the node's CA, keeps it in
/// the state folder, makes `current` serve it to new connections, and returns
/// what it was issued for; otherwise changes nothing and returns `None`.
pub fn refresh(
    dir: &StateDir,
    names: &Names,
    lan: Option<IpAddr>,
    now: OffsetDateTime,
    current: &CurrentCert,
) -> Result<Option<ServerMeta>, TlsError> {
    // load signs with whatever whole CA is there: refresh issues only under
    // the CA this daemon serves at /ca.crt and the browser has installed.
    if !dir.exists(CA_KEY) || dir.read(CA_CERT)?.as_deref() != Some(current.ca.as_slice()) {
        return Err(TlsError::CaChanged);
    }
    let fresh = load(dir, names, lan, now)?;
    if !fresh.server_issued {
        return Ok(None);
    }
    current.set(fresh.current.get());
    Ok(Some(fresh.server_meta))
}

/// A certificate in PEM: the form a browser or a phone installs.
pub fn pem(der: &[u8]) -> String {
    let mut out = String::from("-----BEGIN CERTIFICATE-----\n");
    let b64 = Base64::encode_string(der);
    for line in b64.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(line).unwrap_or(""));
        out.push('\n');
    }
    out.push_str("-----END CERTIFICATE-----\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::testing::Scratch;

    fn names() -> Names {
        Names::new(["rikuri01.local"]).unwrap()
    }

    fn now() -> OffsetDateTime {
        OffsetDateTime::now_utc()
    }

    #[test]
    fn the_first_start_makes_a_ca_and_a_server_certificate_for_the_names() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let id = load_or_create(&dir, &names(), None, now()).unwrap();
        assert!(id.ca_created && id.server_issued);
        for file in [CA_KEY, CA_CERT, SERVER_KEY, SERVER_CERT, SERVER_META] {
            assert!(dir.exists(file), "{file}");
        }
        assert_eq!(
            id.server_meta.names,
            ["127.0.0.1", "::1", "localhost", "rikuri01.local"]
        );
        assert_eq!(
            id.server_meta.not_after_unix - id.server_meta.not_before_unix,
            (SERVER_DAYS * 86_400) + 300
        );
        assert_eq!(id.ca_fingerprint, random::fingerprint(&id.ca_der));
        assert_eq!(id.ca_fingerprint.len(), 95);
        assert!(
            id.ca_pem.starts_with("-----BEGIN CERTIFICATE-----\n"),
            "{}",
            id.ca_pem
        );
        assert!(
            id.ca_pem.ends_with("-----END CERTIFICATE-----\n"),
            "{}",
            id.ca_pem
        );
        assert!(id.ca_pem.lines().all(|l| l.len() <= 64), "{}", id.ca_pem);
        assert_ne!(id.ca_der, id.server_der);
        let debug = format!("{id:?}");
        assert!(debug.contains(&id.ca_fingerprint), "{debug}");
        assert!(debug.contains("server_meta"), "{debug}");
        assert!(
            !debug.contains("key"),
            "the debug form names no key material: {debug}"
        );
    }

    // #186 H8: `load` never makes a CA: with its key, its certificate or both
    // gone it refuses, says which, and writes nothing.
    #[test]
    fn load_refuses_a_half_or_absent_ca_and_writes_nothing() {
        for gone in [&[CA_KEY][..], &[CA_CERT], &[CA_KEY, CA_CERT]] {
            let scratch = Scratch::new();
            let dir = StateDir::open(&scratch.0).unwrap();
            load_or_create(&dir, &names(), None, now()).unwrap();
            for file in gone {
                assert!(dir.remove(file).unwrap());
            }
            let before: Vec<_> = [CA_KEY, CA_CERT, SERVER_KEY, SERVER_CERT, SERVER_META]
                .iter()
                .map(|f| dir.read(f).unwrap())
                .collect();
            match load(&dir, &names(), None, now()) {
                Err(TlsError::IdentityLost(missing)) => {
                    for file in gone {
                        assert!(missing.contains(file), "{gone:?}: {missing}");
                    }
                }
                other => panic!("{gone:?}: {:?}", other.map(|id| id.ca_created)),
            }
            let after: Vec<_> = [CA_KEY, CA_CERT, SERVER_KEY, SERVER_CERT, SERVER_META]
                .iter()
                .map(|f| dir.read(f).unwrap())
                .collect();
            assert_eq!(before, after, "{gone:?}: nothing written");
        }
    }

    #[test]
    fn load_uses_a_whole_ca() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let first = load_or_create(&dir, &names(), None, now()).unwrap();
        let second = load(&dir, &names(), None, now()).unwrap();
        assert!(!second.ca_created);
        assert_eq!(first.ca_der, second.ca_der);
    }

    // #186 H8: the owner's new CA replaces the leftover half and the server
    // certificate the old CA signed; a whole CA is never replaced.
    #[test]
    fn recreate_makes_a_new_ca_and_drops_the_leftover_and_the_server_certificate() {
        for gone in [&[CA_KEY][..], &[CA_CERT], &[CA_KEY, CA_CERT]] {
            let scratch = Scratch::new();
            let dir = StateDir::open(&scratch.0).unwrap();
            let old = load_or_create(&dir, &names(), None, now()).unwrap();
            for file in gone {
                assert!(dir.remove(file).unwrap());
            }
            let fingerprint = recreate_ca(&dir, now()).unwrap();
            assert_ne!(fingerprint, old.ca_fingerprint, "{gone:?}");
            for file in [SERVER_KEY, SERVER_CERT, SERVER_META] {
                assert!(!dir.exists(file), "{gone:?}: {file} left");
            }
            let new = load(&dir, &names(), None, now()).unwrap();
            assert_eq!(new.ca_fingerprint, fingerprint);
            assert_ne!(new.ca_der, old.ca_der);
            assert!(
                new.server_issued,
                "{gone:?}: a server certificate under the new CA"
            );
            assert!(
                verifies(&new.ca_der, &new.server_der, "rikuri01.local"),
                "{gone:?}"
            );
            assert!(
                !verifies(&old.ca_der, &new.server_der, "rikuri01.local"),
                "{gone:?}"
            );
        }
    }

    // Repair 1 (verifier I3): a key and a certificate that do not belong
    // together are not a whole CA: lost, replaced by the owner's new one, and
    // at a first start replaced too.
    #[test]
    fn a_key_and_a_certificate_that_do_not_match_are_no_ca() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let other = Scratch::new();
        let other_dir = StateDir::open(&other.0).unwrap();
        load_or_create(&dir, &names(), None, now()).unwrap();
        load_or_create(&other_dir, &names(), None, now()).unwrap();
        dir.write(CA_KEY, &other_dir.read(CA_KEY).unwrap().unwrap())
            .unwrap();
        assert_eq!(
            ca_problem(&dir).unwrap().as_deref(),
            Some("the CA key and certificate do not match")
        );
        assert!(matches!(
            load(&dir, &names(), None, now()),
            Err(TlsError::IdentityLost(_))
        ));
        let fingerprint = recreate_ca(&dir, now()).unwrap();
        assert_eq!(
            load(&dir, &names(), None, now()).unwrap().ca_fingerprint,
            fingerprint
        );

        dir.write(CA_KEY, b"not a key").unwrap();
        assert_eq!(
            ca_problem(&dir).unwrap().as_deref(),
            Some("the CA key cannot be read")
        );
        assert!(
            load_or_create(&dir, &names(), None, now())
                .unwrap()
                .ca_created
        );
        assert_eq!(ca_problem(&dir).unwrap(), None);
    }

    /// The validity of a certificate made here: its first two UTCTimes.
    fn validity(der: &[u8]) -> (OffsetDateTime, OffsetDateTime) {
        let times: Vec<OffsetDateTime> = der
            .windows(15)
            .filter(|w| w[0] == 0x17 && w[1] == 13 && w[14] == b'Z')
            .take(2)
            .map(|w| {
                let n = |i: usize| -> u8 {
                    std::str::from_utf8(&w[i..i + 2]).unwrap().parse().unwrap()
                };
                let date = time::Date::from_calendar_date(
                    2000 + i32::from(n(2)),
                    time::Month::try_from(n(4)).unwrap(),
                    n(6),
                )
                .unwrap();
                let at = time::Time::from_hms(n(8), n(10), n(12)).unwrap();
                time::PrimitiveDateTime::new(date, at).assume_utc()
            })
            .collect();
        (times[0], times[1])
    }

    // Repair 1 (CI's missed mutants of make_ca's dates): valid from five
    // minutes ago for CA_DAYS, at a first start and when the owner remakes it.
    #[test]
    fn a_new_ca_is_valid_from_now_for_ten_years() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let at = now();
        let first = load_or_create(&dir, &names(), None, at).unwrap();
        assert!(dir.remove(CA_KEY).unwrap());
        recreate_ca(&dir, at).unwrap();
        let remade = dir.read(CA_CERT).unwrap().unwrap();
        for der in [first.ca_der, remade] {
            let (from, until) = validity(&der);
            let start = (at - Duration::minutes(5)).replace_nanosecond(0).unwrap();
            assert_eq!(from, start);
            assert_eq!(
                until,
                (at + Duration::days(CA_DAYS))
                    .replace_nanosecond(0)
                    .unwrap()
            );
        }
    }

    #[test]
    fn recreate_refuses_a_whole_ca() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let old = load_or_create(&dir, &names(), None, now()).unwrap();
        assert!(matches!(recreate_ca(&dir, now()), Err(TlsError::CaWhole)));
        assert_eq!(dir.read(CA_CERT).unwrap().unwrap(), old.ca_der);
        assert!(dir.exists(SERVER_CERT));
    }

    #[test]
    fn a_first_start_with_half_a_ca_left_makes_a_whole_new_one() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let old = load_or_create(&dir, &names(), None, now()).unwrap();
        assert!(dir.remove(CA_KEY).unwrap());
        let new = load_or_create(&dir, &names(), None, now()).unwrap();
        assert!(new.ca_created && new.server_issued);
        assert_ne!(new.ca_der, old.ca_der);
        assert!(verifies(&new.ca_der, &new.server_der, "rikuri01.local"));
    }

    #[test]
    fn a_second_start_reuses_both_certificates() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let first = load_or_create(&dir, &names(), None, now()).unwrap();
        let second = load_or_create(&dir, &names(), None, now()).unwrap();
        assert!(!second.ca_created && !second.server_issued);
        assert_eq!(first.ca_der, second.ca_der);
        assert_eq!(first.server_der, second.server_der);
        assert_eq!(first.server_meta, second.server_meta);
    }

    #[test]
    fn changed_names_re_issue_the_server_certificate_and_keep_the_ca() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let first = load_or_create(&dir, &names(), None, now()).unwrap();
        let renamed = Names::new(["rikuri02.local"]).unwrap();
        let second = load_or_create(&dir, &renamed, None, now()).unwrap();
        assert!(!second.ca_created && second.server_issued);
        assert_eq!(first.ca_der, second.ca_der);
        assert_ne!(first.server_der, second.server_der);
        assert!(
            second
                .server_meta
                .names
                .contains(&"rikuri02.local".to_owned())
        );
    }

    #[test]
    fn a_server_certificate_near_its_end_is_re_issued() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let first = load_or_create(&dir, &names(), None, now()).unwrap();
        let later = now() + Duration::days(SERVER_DAYS - RENEW_WITHIN_DAYS + 1);
        let second = load_or_create(&dir, &names(), None, later).unwrap();
        assert!(
            second.server_issued,
            "re-issued within {RENEW_WITHIN_DAYS} days of its end"
        );
        assert_eq!(first.ca_der, second.ca_der);
        let third = load_or_create(&dir, &names(), None, later).unwrap();
        assert!(!third.server_issued);
    }

    #[test]
    fn a_missing_server_file_is_re_issued_even_with_matching_metadata() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        load_or_create(&dir, &names(), None, now()).unwrap();
        dir.remove(SERVER_KEY).unwrap();
        let again = load_or_create(&dir, &names(), None, now()).unwrap();
        assert!(again.server_issued);
        assert!(dir.exists(SERVER_KEY));
    }

    const LAN: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(192, 168, 1, 20));
    const LAN2: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(192, 168, 1, 21));

    /// Whether a client that trusts only the node's CA accepts `der` as `name`
    /// (a DNS name or an IP address), as a browser would.
    fn verifies(ca: &[u8], der: &[u8], name: &str) -> bool {
        use rustls::client::WebPkiServerVerifier;
        use rustls::client::danger::ServerCertVerifier;
        let mut roots = rustls::RootCertStore::empty();
        roots.add(CertificateDer::from(ca.to_vec())).unwrap();
        let verifier = WebPkiServerVerifier::builder_with_provider(
            Arc::new(roots),
            Arc::new(rustls::crypto::ring::default_provider()),
        )
        .build()
        .unwrap();
        let name = rustls_pki_types::ServerName::try_from(name.to_owned()).unwrap();
        verifier
            .verify_server_cert(
                &CertificateDer::from(der.to_vec()),
                &[],
                &name,
                &[],
                rustls_pki_types::UnixTime::now(),
            )
            .is_ok()
    }

    // DER encodings of the object identifiers the tests look for (D28).
    const OID_P384: &[u8] = &[0x06, 0x05, 0x2B, 0x81, 0x04, 0x00, 0x22];
    const OID_P256: &[u8] = &[0x06, 0x08, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x03, 0x01, 0x07];
    const OID_ECDSA_SHA384: &[u8] = &[0x06, 0x08, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x04, 0x03, 0x03];
    const OID_ECDSA_SHA256: &[u8] = &[0x06, 0x08, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x04, 0x03, 0x02];

    fn holds(der: &[u8], oid: &[u8]) -> bool {
        der.windows(oid.len()).any(|w| w == oid)
    }

    #[test]
    fn a_new_ca_is_p384_signed_with_sha384() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let identity = load_or_create(&dir, &names(), None, now()).unwrap();
        assert!(identity.ca_created);
        let key = dir.read(CA_KEY).unwrap().unwrap();
        assert!(holds(&key, OID_P384), "the CA key is P-384");
        assert!(!holds(&key, OID_P256), "the CA key is not P-256");
        assert!(
            holds(&identity.ca_der, OID_P384),
            "the CA certificate's key is P-384"
        );
        assert!(
            holds(&identity.ca_der, OID_ECDSA_SHA384),
            "self-signed with SHA-384"
        );
        assert!(!holds(&identity.ca_der, OID_P256));
        assert!(!holds(&identity.ca_der, OID_ECDSA_SHA256));
    }

    #[test]
    fn a_new_server_certificate_is_p384_and_verifies_under_a_p384_ca() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let identity = load_or_create(&dir, &names(), None, now()).unwrap();
        assert!(identity.server_issued);
        let key = dir.read(SERVER_KEY).unwrap().unwrap();
        assert!(holds(&key, OID_P384), "the server key is P-384");
        assert!(!holds(&key, OID_P256));
        assert!(holds(&identity.server_der, OID_P384));
        assert!(
            holds(&identity.server_der, OID_ECDSA_SHA384),
            "signed by the P-384 CA"
        );
        assert!(!holds(&identity.server_der, OID_ECDSA_SHA256));
        assert!(verifies(
            &identity.ca_der,
            &identity.server_der,
            "rikuri01.local"
        ));
    }

    #[test]
    fn the_owners_new_ca_is_p384() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        load_or_create(&dir, &names(), None, now()).unwrap();
        assert!(dir.remove(CA_KEY).unwrap());
        recreate_ca(&dir, now()).unwrap();
        let key = dir.read(CA_KEY).unwrap().unwrap();
        let cert = dir.read(CA_CERT).unwrap().unwrap();
        assert!(holds(&key, OID_P384) && !holds(&key, OID_P256));
        assert!(holds(&cert, OID_ECDSA_SHA384));
        assert_eq!(ca_problem(&dir).unwrap(), None);
    }

    /// A node set up before D28 has a P-256 CA that its owner's devices
    /// trust. It stays whole, is used and is never re-made by itself; the
    /// server certificates it signs from now on have P-384 keys.
    fn write_p256_ca(dir: &StateDir) -> Vec<u8> {
        let key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
        let mut params = ca_params();
        params.not_before = now() - Duration::minutes(5);
        params.not_after = now() + Duration::days(CA_DAYS);
        let cert = params.self_signed(&key).unwrap();
        dir.write(CA_KEY, &key.serialize_der()).unwrap();
        dir.write(CA_CERT, cert.der().as_ref()).unwrap();
        cert.der().to_vec()
    }

    #[test]
    fn a_p256_ca_from_before_stays_whole_and_signs_p384_server_certificates() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let old = write_p256_ca(&dir);
        assert_eq!(ca_problem(&dir).unwrap(), None, "a P-256 CA is whole");
        assert_eq!(
            recreate_ca(&dir, now()).unwrap_err().to_string(),
            TlsError::CaWhole.to_string()
        );
        let identity = load_or_create(&dir, &names(), None, now()).unwrap();
        assert!(!identity.ca_created, "the P-256 CA is not re-made");
        assert_eq!(identity.ca_der, old);
        assert_eq!(dir.read(CA_CERT).unwrap().unwrap(), old);
        let key = dir.read(SERVER_KEY).unwrap().unwrap();
        assert!(
            holds(&key, OID_P384) && !holds(&key, OID_P256),
            "the server key is P-384"
        );
        assert!(
            holds(&identity.server_der, OID_ECDSA_SHA256),
            "signed with the CA's own algorithm"
        );
        assert!(verifies(&old, &identity.server_der, "rikuri01.local"));
        // load (a later start) uses it too.
        let again = load(&dir, &names(), None, now()).unwrap();
        assert_eq!(again.ca_der, old);
    }

    /// `read_ca_key`'s order does not matter because ring refuses a key read
    /// with another curve's algorithm; this pins that assumption (hand
    /// mutant M4, the order swapped, is equivalent while it holds).
    #[test]
    fn a_key_reads_only_as_its_own_curve() {
        let p256 = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).unwrap();
        let p384 = KeyPair::generate_for(&PKCS_ECDSA_P384_SHA384).unwrap();
        let read = |key: &KeyPair, alg| {
            KeyPair::from_pkcs8_der_and_sign_algo(
                &PrivatePkcs8KeyDer::from(key.serialize_der()),
                alg,
            )
            .is_ok()
        };
        assert!(read(&p256, &PKCS_ECDSA_P256_SHA256));
        assert!(!read(&p256, &PKCS_ECDSA_P384_SHA384));
        assert!(read(&p384, &PKCS_ECDSA_P384_SHA384));
        assert!(!read(&p384, &PKCS_ECDSA_P256_SHA256));
    }

    #[test]
    fn a_ca_key_of_another_kind_cannot_be_read() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        load_or_create(&dir, &names(), None, now()).unwrap();
        let other = KeyPair::generate_for(&rcgen::PKCS_ED25519).unwrap();
        dir.write(CA_KEY, &other.serialize_der()).unwrap();
        assert_eq!(
            ca_problem(&dir).unwrap().as_deref(),
            Some("the CA key cannot be read")
        );
    }

    #[test]
    fn the_lan_address_is_a_name_a_browser_accepts() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let id = load_or_create(&dir, &names(), Some(LAN), now()).unwrap();
        assert_eq!(
            id.server_meta.names,
            [
                "127.0.0.1",
                "192.168.1.20",
                "::1",
                "localhost",
                "rikuri01.local"
            ]
        );
        assert_eq!(id.current.der(), id.server_der);
        for name in ["192.168.1.20", "rikuri01.local", "localhost", "127.0.0.1"] {
            assert!(verifies(&id.ca_der, &id.server_der, name), "{name}");
        }
        for name in ["192.168.1.21", "rikuri02.local", "10.0.2.15"] {
            assert!(!verifies(&id.ca_der, &id.server_der, name), "{name}");
        }
    }

    #[test]
    fn without_an_address_the_certificate_names_none() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let id = load_or_create(&dir, &names(), None, now()).unwrap();
        assert!(!verifies(&id.ca_der, &id.server_der, "192.168.1.20"));
        assert!(verifies(&id.ca_der, &id.server_der, "rikuri01.local"));
    }

    #[test]
    fn the_served_certificate_prints_no_key() {
        // It holds the server's private key: Debug names the type and nothing else.
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let id = load_or_create(&dir, &names(), None, now()).unwrap();
        assert_eq!(format!("{:?}", id.current), "CurrentCert");
        assert_eq!(format!("{:#?}", id.current), "CurrentCert");
    }

    #[test]
    fn a_refused_refresh_says_why_in_the_log() {
        // The follow loop logs only this text when refresh refuses.
        assert_eq!(
            TlsError::CaChanged.to_string(),
            "TLS identity: the CA in the state folder is missing or is not the one being served"
        );
    }

    #[test]
    fn refresh_never_makes_or_uses_another_ca() {
        // A CA file gone, or another CA in its place, while the daemon runs:
        // refresh issues nothing, keeps the files as they are, and serves on.
        for case in [
            "the CA certificate missing",
            "the CA key missing",
            "another CA",
        ] {
            let scratch = Scratch::new();
            let dir = StateDir::open(&scratch.0).unwrap();
            let id = load_or_create(&dir, &names(), Some(LAN), now()).unwrap();
            let served = id.current.der();
            match case {
                "the CA certificate missing" => assert!(dir.remove(CA_CERT).unwrap()),
                "the CA key missing" => assert!(dir.remove(CA_KEY).unwrap()),
                _ => {
                    let other = Scratch::new();
                    let other_dir = StateDir::open(&other.0).unwrap();
                    load_or_create(&other_dir, &names(), None, now()).unwrap();
                    for file in [CA_KEY, CA_CERT] {
                        dir.write(file, &other_dir.read(file).unwrap().unwrap())
                            .unwrap();
                    }
                }
            }
            let before: Vec<_> = [CA_KEY, CA_CERT, SERVER_KEY, SERVER_CERT, SERVER_META]
                .iter()
                .map(|f| dir.read(f).unwrap())
                .collect();
            let result = refresh(&dir, &names(), Some(LAN2), now(), &id.current);
            assert!(
                matches!(result, Err(TlsError::CaChanged)),
                "{case}: {result:?}"
            );
            let after: Vec<_> = [CA_KEY, CA_CERT, SERVER_KEY, SERVER_CERT, SERVER_META]
                .iter()
                .map(|f| dir.read(f).unwrap())
                .collect();
            assert_eq!(before, after, "{case}: the state folder is left as it was");
            assert_eq!(
                id.current.der(),
                served,
                "{case}: the certificate in use stays"
            );
            assert!(verifies(&id.ca_der, &served, "rikuri01.local"), "{case}");
        }
    }

    #[test]
    fn refresh_follows_the_address_and_keeps_the_ca() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let id = load_or_create(&dir, &names(), Some(LAN), now()).unwrap();
        let first = id.current.der();

        assert_eq!(
            refresh(&dir, &names(), Some(LAN), now(), &id.current).unwrap(),
            None
        );
        assert_eq!(id.current.der(), first, "the same address changes nothing");

        let meta = refresh(&dir, &names(), Some(LAN2), now(), &id.current)
            .unwrap()
            .expect("a new address re-issues");
        assert!(meta.names.contains(&"192.168.1.21".to_owned()), "{meta:?}");
        assert!(!meta.names.contains(&"192.168.1.20".to_owned()), "{meta:?}");
        let second = id.current.der();
        assert_ne!(second, first);
        assert!(verifies(&id.ca_der, &second, "192.168.1.21"));
        assert!(!verifies(&id.ca_der, &second, "192.168.1.20"));
        assert_eq!(
            dir.read(SERVER_CERT).unwrap().unwrap(),
            second,
            "kept for the next start"
        );
        assert_eq!(
            dir.read_json::<ServerMeta>(SERVER_META).unwrap().unwrap(),
            meta
        );
        assert_eq!(
            dir.read(CA_CERT).unwrap().unwrap(),
            id.ca_der,
            "the CA is never re-issued"
        );

        assert!(
            refresh(&dir, &names(), None, now(), &id.current)
                .unwrap()
                .is_some()
        );
        assert!(
            !verifies(&id.ca_der, &id.current.der(), "192.168.1.21"),
            "a lost address leaves"
        );
        assert_eq!(
            refresh(&dir, &names(), None, now(), &id.current).unwrap(),
            None
        );
    }

    #[test]
    fn refresh_renews_a_certificate_near_its_end() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let id = load_or_create(&dir, &names(), None, now()).unwrap();
        let later = now() + Duration::days(SERVER_DAYS - RENEW_WITHIN_DAYS + 1);
        assert!(
            refresh(&dir, &names(), None, later, &id.current)
                .unwrap()
                .is_some()
        );
        assert_ne!(id.current.der(), id.server_der);
    }

    #[test]
    fn pem_wraps_at_64_columns() {
        let text = pem(&[0u8; 100]);
        let body: Vec<&str> = text.lines().filter(|l| !l.starts_with("-----")).collect();
        assert_eq!(body.len(), 3, "{text}");
        assert_eq!(body[0].len(), 64);
        assert_eq!(body[2].len(), 136 - 128);
    }

    // D29 household task 1 (P1, P2): the household CA's name constraints.
    // `rikuri.local` left every server certificate with W3 (§11 R9).

    /// A server certificate for exactly `sans`, signed by the CA in `dir`,
    /// as a thief holding the CA key could make one.
    fn signed_for(dir: &StateDir, sans: &[&str]) -> Vec<u8> {
        let ca_key = read_ca_key(&dir.read(CA_KEY).unwrap().unwrap()).unwrap();
        let key = KeyPair::generate_for(NEW_KEYS).unwrap();
        let mut params =
            CertificateParams::new(sans.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>())
                .unwrap();
        params.is_ca = IsCa::ExplicitNoCa;
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.use_authority_key_identifier_extension = true;
        params.not_before = now() - Duration::minutes(5);
        params.not_after = now() + Duration::days(30);
        params
            .signed_by(&key, &Issuer::new(ca_params(), ca_key))
            .unwrap()
            .der()
            .to_vec()
    }

    /// The name constraints extension's identifier (2.5.29.30), then
    /// `critical: TRUE`.
    const CRITICAL_NAME_CONSTRAINTS: &[u8] = &[0x06, 0x03, 0x55, 0x1D, 0x1E, 0x01, 0x01, 0xFF];

    #[test]
    fn a_new_ca_carries_critical_name_constraints() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let id = load_or_create(&dir, &names(), None, now()).unwrap();
        assert!(holds(&id.ca_der, CRITICAL_NAME_CONSTRAINTS));
        // The owner's new CA (#186 H8) is a household CA too.
        assert!(dir.remove(CA_KEY).unwrap());
        recreate_ca(&dir, now()).unwrap();
        let remade = dir.read(CA_CERT).unwrap().unwrap();
        assert!(holds(&remade, CRITICAL_NAME_CONSTRAINTS));
        // The server certificate is no CA and carries none.
        let again = load(&dir, &names(), None, now()).unwrap();
        assert!(!holds(&again.server_der, CRITICAL_NAME_CONSTRAINTS));
    }

    /// Names a client trusting only the household CA accepts in a certificate
    /// it signs, one name per certificate: `.local`, `localhost`, loopback
    /// and the private ranges, edges included.
    const INSIDE: [&str; 18] = [
        "rikuri.local",
        "rikuri01.local",
        "anything.local",
        "localhost",
        "127.0.0.1",
        "127.255.255.254",
        "10.0.0.1",
        "10.255.255.254",
        "172.16.0.1",
        "172.31.255.254",
        "192.168.0.1",
        "192.168.255.254",
        "169.254.0.1",
        "::1",
        "fc00::1",
        "fdff:ffff::1",
        "fe80::1",
        "febf::1",
    ];

    /// Names it refuses: public names, look-alikes, and every address just
    /// outside a permitted range.
    const OUTSIDE: [&str; 16] = [
        "example.com",
        "bank.com",
        "rikuri.local.example.com",
        "evillocal",
        "localhost.example.com",
        "8.8.8.8",
        "11.0.0.1",
        "9.255.255.255",
        "172.15.255.255",
        "172.32.0.1",
        "192.169.0.1",
        "169.255.0.1",
        "100.64.0.1",
        "2001:db8::1",
        "fe00::1",
        "fec0::1",
    ];

    #[test]
    fn the_household_ca_signs_only_household_names() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let id = load_or_create(&dir, &names(), None, now()).unwrap();
        for name in INSIDE {
            let der = signed_for(&dir, &[name]);
            assert!(verifies(&id.ca_der, &der, name), "inside: {name}");
        }
        for name in OUTSIDE {
            let der = signed_for(&dir, &[name]);
            assert!(!verifies(&id.ca_der, &der, name), "outside: {name}");
        }
        // One outside name spoils the whole certificate, its inside names too:
        // why the server certificate never carries one.
        let mixed = signed_for(&dir, &["rikuri01.local", "8.8.8.8"]);
        assert!(!verifies(&id.ca_der, &mixed, "rikuri01.local"));
    }

    #[test]
    fn in_household_matches_the_constraints() {
        for name in INSIDE.iter().chain(OUTSIDE.iter()) {
            if let Ok(ip) = name.parse::<IpAddr>() {
                assert_eq!(
                    in_household(ip),
                    INSIDE.contains(name),
                    "{name}: in_household and the CA's constraints disagree"
                );
            }
        }
    }

    // W3 (household-https-plan.md §11 R9): it was
    // `every_server_certificate_names_rikuri_local`; the name left the
    // certificate, so the test now asserts its absence, at the first issue
    // and after a re-issue.
    #[test]
    fn no_server_certificate_names_rikuri_local() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let id = load_or_create(&dir, &names(), Some(LAN), now()).unwrap();
        assert!(
            !id.server_meta.names.contains(&"rikuri.local".to_owned()),
            "{:?}",
            id.server_meta
        );
        assert!(!verifies(&id.ca_der, &id.server_der, "rikuri.local"));
        assert!(verifies(&id.ca_der, &id.server_der, "rikuri01.local"));
        // And after a re-issue for a new address.
        let meta = refresh(&dir, &names(), Some(LAN2), now(), &id.current)
            .unwrap()
            .expect("a new address re-issues");
        assert!(!meta.names.contains(&"rikuri.local".to_owned()), "{meta:?}");
        assert!(!verifies(&id.ca_der, &id.current.der(), "rikuri.local"));
        assert!(verifies(&id.ca_der, &id.current.der(), "rikuri01.local"));
        assert!(!names().host_allowed("rikuri.local"));
    }

    #[test]
    fn an_address_outside_the_household_is_left_out_and_the_rest_serves() {
        for outside in ["100.64.0.5", "203.0.113.7"] {
            let ip: IpAddr = outside.parse().unwrap();
            let scratch = Scratch::new();
            let dir = StateDir::open(&scratch.0).unwrap();
            let mut made = None;
            let log = crate::names::tests::logged(|| {
                made = Some(load_or_create(&dir, &names(), Some(ip), now()).unwrap());
            });
            let id = made.unwrap();
            assert_eq!(log.lines().count(), 1, "{log}");
            assert!(log.trim_start().starts_with("WARN"), "{log}");
            assert!(log.contains(&left_out_message(ip)), "{log}");
            assert!(
                !id.server_meta.names.contains(&outside.to_owned()),
                "{:?}",
                id.server_meta
            );
            assert!(verifies(&id.ca_der, &id.server_der, "rikuri01.local"));
            assert!(verifies(&id.ca_der, &id.server_der, "localhost"));
            assert!(!verifies(&id.ca_der, &id.server_der, outside));
        }
        // An address inside the ranges is named, and logs nothing.
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let log = crate::names::tests::logged(|| {
            load_or_create(&dir, &names(), Some(LAN), now()).unwrap();
        });
        assert_eq!(log, "");
        assert_eq!(
            left_out_message("203.0.113.7".parse().unwrap()),
            "TLS identity: the LAN address 203.0.113.7 is outside the household's private \
             ranges; the certificate leaves it out, so open the node by its name"
        );
    }

    #[test]
    fn name_in_household_matches_the_constraints() {
        for name in INSIDE.iter().chain(OUTSIDE.iter()) {
            assert_eq!(
                name_in_household(name),
                INSIDE.contains(name),
                "{name}: name_in_household and the CA's constraints disagree"
            );
        }
        // Names under `localhost` are inside its subtree, a bare `local` too.
        for name in ["local", "a.localhost"] {
            assert!(name_in_household(name), "{name}");
            let scratch = Scratch::new();
            let dir = StateDir::open(&scratch.0).unwrap();
            let id = load_or_create(&dir, &names(), None, now()).unwrap();
            assert!(verifies(&id.ca_der, &signed_for(&dir, &[name]), name));
        }
        for name in ["xlocal", "notlocalhost", "local.com"] {
            assert!(!name_in_household(name), "{name}");
        }
    }

    /// The review's reproduction (PR #217, round 1): a configured name the
    /// household CA cannot vouch for spoiled the whole certificate,
    /// `localhost` with it (and `rikuri.local`, before W3). It is left out,
    /// logged, and the rest verifies; the node still answers to it as a `Host`.
    #[test]
    fn a_configured_name_outside_the_household_is_left_out_and_the_rest_serves() {
        let configured =
            Names::new(["rikuri01.local", "example.com", "8.8.8.8", "a.localhost"]).unwrap();
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let mut made = None;
        let log = crate::names::tests::logged(|| {
            made = Some(load_or_create(&dir, &configured, Some(LAN), now()).unwrap());
        });
        let id = made.unwrap();
        assert_eq!(log.lines().count(), 2, "{log}");
        for outside in ["example.com", "8.8.8.8"] {
            assert!(log.contains(&name_left_out_message(outside)), "{log}");
            assert!(
                !id.server_meta.names.contains(&outside.to_owned()),
                "{:?}",
                id.server_meta
            );
            assert!(!verifies(&id.ca_der, &id.server_der, outside));
            assert!(configured.host_allowed(outside));
        }
        assert!(
            log.lines().all(|l| l.trim_start().starts_with("WARN")),
            "{log}"
        );
        for inside in [
            "localhost",
            "rikuri01.local",
            "a.localhost",
            "127.0.0.1",
            "192.168.1.20",
        ] {
            assert!(verifies(&id.ca_der, &id.server_der, inside), "{inside}");
        }
        // The same names next time: reused, nothing logged again.
        let log = crate::names::tests::logged(|| {
            let again = load(&dir, &configured, Some(LAN), now()).unwrap();
            assert_eq!(again.server_der, id.server_der);
        });
        assert_eq!(log, "");
        assert_eq!(
            name_left_out_message("example.com"),
            "TLS identity: the configured name example.com (RIKURI_NAMES) is outside the \
             household's .local names and private ranges; the certificate leaves it out, so \
             open the node by its .local name"
        );
    }

    /// A CA made before D29 has no constraints. It stays whole and is used;
    /// its server certificates name the node's own names, as every one does.
    #[test]
    fn a_ca_from_before_without_constraints_stays_and_is_used() {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let key = KeyPair::generate_for(NEW_KEYS).unwrap();
        let mut params = ca_params();
        params.name_constraints = None;
        params.not_before = now() - Duration::minutes(5);
        params.not_after = now() + Duration::days(CA_DAYS);
        let old = params.self_signed(&key).unwrap().der().to_vec();
        assert!(!holds(&old, CRITICAL_NAME_CONSTRAINTS));
        dir.write(CA_KEY, &key.serialize_der()).unwrap();
        dir.write(CA_CERT, &old).unwrap();
        assert_eq!(ca_problem(&dir).unwrap(), None);
        let id = load_or_create(&dir, &names(), Some(LAN), now()).unwrap();
        assert!(!id.ca_created);
        assert_eq!(id.ca_der, old);
        assert!(verifies(&old, &id.server_der, "rikuri01.local"));
        assert!(verifies(&old, &id.server_der, "192.168.1.20"));
    }
}
