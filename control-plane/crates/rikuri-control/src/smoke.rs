//! The smoke run (B1, BUILD-PROCEDURE's weekly smoke run): probes every port,
//! page and API answer the running control plane claims to provide, each by a
//! content marker of its own, and echoes the configuration the process
//! reports. `rikuri-control-plane smoke` runs it on the node against the
//! daemon's own addresses; CI's `scripts/quality/smoke.py` makes the same
//! checks, and both read what to probe from `smoke.json`, which this module's
//! tests hold to the code it describes.
//!
//! Trust: the HTTPS probes trust only the CA the plain listener serves, ask
//! for the certificate of `localhost` (always one of the node's names), and
//! require that CA to be the one in the state folder and the one `/api/setup`
//! reports, so a daemon serving some other certificate fails.
//!
//! Blind spots: mDNS, the claim screen on tty1, the units and greenboot
//! checks themselves, a claimed node's signed-in pages.
//! Record: docs/build-records/2026-12-08-node-smoke.md

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use base64ct::{Base64, Encoding};
use rustls::{ClientConfig, RootCertStore};
use rustls_pki_types::{CertificateDer, ServerName};
use serde::Deserialize;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use crate::random::fingerprint;

/// Each request's limit: a daemon that hangs fails the check, never the run.
const REQUEST_SECONDS: u64 = 10;
/// The most a probe reads of one answer.
const MAX_ANSWER: usize = 8 * 1024 * 1024;

/// What both smoke runs probe (`smoke.json`).
#[derive(Debug, Deserialize)]
pub struct Definition {
    pub host: String,
    pub ca_cert_file: String,
    pub csp_start: String,
    pub components: Vec<String>,
    pub secure_routes: Vec<String>,
    pub fixed_files: Vec<String>,
    pub asset_types: BTreeMap<String, String>,
}

/// What a run uses if `smoke.json` did not load: the run then fails on its
/// first check ("the smoke definition loads"), whatever else passes.
static UNLOADED: Definition = Definition {
    host: String::new(),
    ca_cert_file: String::new(),
    csp_start: String::new(),
    components: Vec::new(),
    secure_routes: Vec::new(),
    fixed_files: Vec::new(),
    asset_types: BTreeMap::new(),
};

/// The shared definition, embedded at build time, or why it does not load.
pub fn load() -> Result<&'static Definition, &'static str> {
    static DEF: OnceLock<Result<Definition, String>> = OnceLock::new();
    DEF.get_or_init(|| serde_json::from_str(include_str!("smoke.json")).map_err(|e| e.to_string()))
        .as_ref()
        .map_err(String::as_str)
}

/// The shared definition (this module's tests hold it to its form).
pub fn definition() -> &'static Definition {
    load().unwrap_or(&UNLOADED)
}

/// One answer, as the probe read it.
#[derive(Debug, Clone)]
pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Answer {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    fn json(&self) -> Option<serde_json::Value> {
        serde_json::from_slice(&self.body).ok()
    }
}

/// Reads an HTTP/1.1 answer to a `Connection: close` request: the head, then
/// the body by `Content-Length`, chunks, or to the end.
pub fn parse_answer(raw: &[u8]) -> Result<Answer, String> {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("no end of the answer's head")?;
    let head = std::str::from_utf8(&raw[..split]).map_err(|_| "the head is not text")?;
    let rest = &raw[split + 4..];
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or("");
    let mut parts = status_line.splitn(3, ' ');
    if !parts.next().is_some_and(|v| v.starts_with("HTTP/1.")) {
        return Err(format!("not an HTTP/1 answer: {status_line:?}"));
    }
    let status = parts
        .next()
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| format!("no status in {status_line:?}"))?;
    let mut headers = Vec::new();
    for line in lines {
        let (k, v) = line
            .split_once(':')
            .ok_or_else(|| format!("a header line without a colon: {line:?}"))?;
        headers.push((k.trim().to_owned(), v.trim().to_owned()));
    }
    let mut answer = Answer {
        status,
        headers,
        body: Vec::new(),
    };
    let chunked = answer
        .header("transfer-encoding")
        .is_some_and(|v| v.eq_ignore_ascii_case("chunked"));
    answer.body = if chunked {
        dechunk(rest)?
    } else if let Some(len) = answer.header("content-length") {
        let len: usize = len.parse().map_err(|_| "a bad Content-Length")?;
        if rest.len() < len {
            return Err(format!("the body ended at {} of {len} bytes", rest.len()));
        }
        rest[..len].to_vec()
    } else {
        rest.to_vec()
    };
    Ok(answer)
}

fn dechunk(mut rest: &[u8]) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    loop {
        let end = rest
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or("a chunk without its size line")?;
        let size_text = std::str::from_utf8(&rest[..end]).map_err(|_| "a bad chunk size")?;
        let size_text = size_text.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_text, 16).map_err(|_| "a bad chunk size")?;
        rest = &rest[end + 2..];
        if size == 0 {
            return Ok(body);
        }
        // The data and its line end; a size that cannot even be counted is a
        // bad size line, never an overflow (issue #231).
        let whole = size.checked_add(2).ok_or("a bad chunk size")?;
        if rest.len() < whole {
            return Err("the body ended inside a chunk".to_owned());
        }
        body.extend_from_slice(&rest[..size]);
        rest = &rest[size + 2..];
    }
}

/// The DER of a body that is exactly one PEM certificate.
pub fn pem_to_der(pem: &str) -> Option<Vec<u8>> {
    let inner = pem
        .strip_prefix("-----BEGIN CERTIFICATE-----\n")?
        .trim_end_matches('\n')
        .strip_suffix("-----END CERTIFICATE-----")?;
    if inner.is_empty()
        || !inner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+/=\n".contains(&b))
    {
        return None;
    }
    Base64::decode_vec(&inner.replace('\n', "")).ok()
}

// ---- checks: each takes what was fetched and returns the problem, if any --

pub fn check_ca(a: &Answer) -> Option<String> {
    if a.status != 200 {
        return Some(format!("status {}, want 200", a.status));
    }
    if a.header("content-type") != Some("application/x-x509-ca-cert") {
        return Some(format!("content-type {:?}", a.header("content-type")));
    }
    if pem_to_der(&a.text()).is_none() {
        return Some("body is not one PEM certificate".to_owned());
    }
    None
}

/// A page: 200, HTML, the node's CSP, its own marker, framing refused.
pub fn check_page(a: &Answer, page: &str) -> Option<String> {
    if a.status != 200 {
        return Some(format!("status {}, want 200", a.status));
    }
    if !a
        .header("content-type")
        .is_some_and(|t| t.starts_with("text/html"))
    {
        return Some(format!("content-type {:?}", a.header("content-type")));
    }
    let csp = &definition().csp_start;
    if !a
        .header("content-security-policy")
        .is_some_and(|v| v.starts_with(csp.as_str()))
    {
        return Some(format!("no content-security-policy starting {csp:?}"));
    }
    if a.header("x-frame-options") != Some("DENY") {
        return Some("x-frame-options is not DENY".to_owned());
    }
    let marker = format!("<meta name=\"rikuri-page\" content=\"{page}\">");
    if !a.text().contains(&marker) {
        return Some(format!("marker {marker} missing"));
    }
    None
}

/// The built files a page loads (its script and style sheets), sorted.
pub fn page_assets(a: &Answer) -> Vec<String> {
    let text = a.text();
    let mut found = Vec::new();
    for attr in ["src=\"", "href=\""] {
        let mut rest = text.as_str();
        while let Some(at) = rest.find(attr) {
            rest = &rest[at + attr.len()..];
            if let Some(end) = rest.find('"') {
                let value = &rest[..end];
                if let Some(name) = value.strip_prefix("/assets/")
                    && !name.is_empty()
                {
                    found.push(value.to_owned());
                }
            }
        }
    }
    found.sort();
    found.dedup();
    found
}

/// A page with no built script renders nothing: its assets are missing.
pub fn check_loads_script(assets: &[String]) -> Option<String> {
    if assets.iter().any(|a| a.ends_with(".js")) {
        None
    } else {
        Some(format!(
            "the page loads no built script (assets {assets:?})"
        ))
    }
}

/// A built file: 200, the type its name calls for, and not a page (an HTML
/// fallback where a script belongs leaves the page blank).
pub fn check_asset(a: &Answer, path: &str) -> Option<String> {
    if a.status != 200 {
        return Some(format!("status {}, want 200", a.status));
    }
    let ext = path.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    let Some(want) = definition().asset_types.get(ext) else {
        return Some(format!("{path} has no known type"));
    };
    if a.header("content-type") != Some(want.as_str()) {
        return Some(format!(
            "content-type {:?}, want {want:?}",
            a.header("content-type")
        ));
    }
    if a.body.is_empty() {
        return Some("empty body".to_owned());
    }
    let start = a
        .body
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(a.body.len());
    let head: Vec<u8> = a.body[start..]
        .iter()
        .take(15)
        .map(u8::to_ascii_lowercase)
        .collect();
    if head.starts_with(b"<!doctype html") || head.starts_with(b"<html") {
        return Some("body is an HTML page".to_owned());
    }
    if want == "image/svg+xml" && !a.body.windows(4).any(|w| w == b"<svg") {
        return Some("body has no <svg".to_owned());
    }
    None
}

/// The plain listener has no API: anything else redirects to HTTPS, to
/// `/api/status` on `host` at the port the HTTPS listener is bound to (none
/// named for 443), exactly as `smoke.py` requires.
pub fn check_redirect(a: &Answer, host: &str, https_port: u16) -> Option<String> {
    if ![301, 302, 307, 308].contains(&a.status) {
        return Some(format!("status {}, want a redirect", a.status));
    }
    let location = a.header("location").unwrap_or("");
    let port = if https_port == 443 {
        String::new()
    } else {
        format!(":{https_port}")
    };
    let want = format!("https://{host}{port}/api/status");
    if location != want {
        return Some(format!("location {location:?}, want {want:?}"));
    }
    None
}

pub fn check_setup(a: &Answer, ca_fp: &str) -> Option<String> {
    if a.status != 200 {
        return Some(format!("status {}, want 200", a.status));
    }
    let Some(serde_json::Value::Object(data)) = a.json() else {
        return Some("body is not a JSON object".to_owned());
    };
    let reported = data.get("ca_fingerprint_sha256").and_then(|v| v.as_str());
    if reported != Some(ca_fp) {
        return Some(format!("reports CA {reported:?}, served {ca_fp:?}"));
    }
    if !data.get("claimed").is_some_and(|v| v.is_boolean())
        || !data.get("claim").is_some_and(|v| v.is_string())
    {
        return Some("claimed/claim missing".to_owned());
    }
    let names = data.get("names");
    let list: Option<Vec<&str>> = names
        .and_then(|v| v.as_array())
        .and_then(|a| a.iter().map(|n| n.as_str()).collect());
    let Some(list) = list else {
        return Some(format!("names {names:?} is not a list of names"));
    };
    let host = definition().host.as_str();
    if !list.contains(&host) {
        return Some(format!("names {list:?} lack {host}"));
    }
    None
}

/// Runtime truth: the version and process come from the process itself.
pub fn check_status(a: &Answer, pid: Option<u32>) -> Option<String> {
    if a.status != 200 {
        return Some(format!("status {}, want 200", a.status));
    }
    let Some(serde_json::Value::Object(data)) = a.json() else {
        return Some("body is not a JSON object".to_owned());
    };
    let cp = data.get("control_plane");
    if !cp
        .and_then(|c| c.get("version"))
        .and_then(|v| v.as_str())
        .is_some_and(|v| !v.is_empty())
    {
        return Some("no control_plane.version".to_owned());
    }
    if let Some(pid) = pid {
        let got = cp.and_then(|c| c.get("pid")).and_then(|p| p.as_u64());
        if got != Some(u64::from(pid)) {
            return Some(format!("pid {got:?}, the started process is {pid}"));
        }
    }
    let mut got: Vec<&str> = data
        .get("components")
        .and_then(|c| c.as_object())
        .map(|c| c.keys().map(String::as_str).collect())
        .unwrap_or_default();
    got.sort_unstable();
    if got != definition().components {
        return Some(format!("components {got:?}"));
    }
    let overall = data.get("overall").and_then(|v| v.as_str());
    if !matches!(overall, Some("healthy" | "degraded" | "down" | "unknown")) {
        return Some(format!("overall {overall:?}"));
    }
    None
}

pub fn check_refused(a: &Answer, want: u16) -> Option<String> {
    if a.status != want {
        return Some(format!("status {}, want {want}", a.status));
    }
    match a.json() {
        Some(serde_json::Value::Object(o)) if o.contains_key("error") => None,
        _ => Some("no error body".to_owned()),
    }
}

// ---- fetching ---------------------------------------------------------------

struct Request<'a> {
    method: &'a str,
    path: &'a str,
    host: String,
    headers: &'a [(&'a str, &'a str)],
    body: &'a [u8],
}

impl Request<'_> {
    fn bytes(&self) -> Vec<u8> {
        let mut out = format!(
            "{} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n",
            self.method, self.path, self.host
        );
        for (k, v) in self.headers {
            out.push_str(&format!("{k}: {v}\r\n"));
        }
        out.push_str(&format!("Content-Length: {}\r\n\r\n", self.body.len()));
        let mut bytes = out.into_bytes();
        bytes.extend_from_slice(self.body);
        bytes
    }
}

fn get(path: &str, host: String) -> Request<'_> {
    Request {
        method: "GET",
        path,
        host,
        headers: &[],
        body: &[],
    }
}

async fn exchange<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    req: &Request<'_>,
) -> Result<Answer, String> {
    stream
        .write_all(&req.bytes())
        .await
        .map_err(|e| format!("send: {e}"))?;
    let mut raw = Vec::new();
    match (&mut stream)
        .take(MAX_ANSWER as u64 + 1)
        .read_to_end(&mut raw)
        .await
    {
        Ok(_) => {}
        // A TLS peer that closes without close_notify after the whole answer.
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof && !raw.is_empty() => {}
        Err(e) => return Err(format!("read: {e}")),
    }
    if raw.len() > MAX_ANSWER {
        return Err(format!("an answer over {MAX_ANSWER} bytes"));
    }
    parse_answer(&raw)
}

async fn timed<T>(what: impl std::future::Future<Output = Result<T, String>>) -> Result<T, String> {
    tokio::time::timeout(Duration::from_secs(REQUEST_SECONDS), what)
        .await
        .unwrap_or_else(|_| Err(format!("no answer within {REQUEST_SECONDS} s")))
}

async fn plain(addr: SocketAddr, req: &Request<'_>) -> Result<Answer, String> {
    timed(async {
        let tcp = TcpStream::connect(addr)
            .await
            .map_err(|e| format!("connect {addr}: {e}"))?;
        exchange(tcp, req).await
    })
    .await
}

async fn secure(addr: SocketAddr, tls: &TlsConnector, req: &Request<'_>) -> Result<Answer, String> {
    timed(async {
        let tcp = TcpStream::connect(addr)
            .await
            .map_err(|e| format!("connect {addr}: {e}"))?;
        let name = ServerName::try_from(definition().host.clone())
            .map_err(|e| format!("the name to ask for: {e}"))?;
        let stream = tls
            .connect(name, tcp)
            .await
            .map_err(|e| format!("TLS refused: {e}"))?;
        exchange(stream, req).await
    })
    .await
}

// ---- the run ----------------------------------------------------------------

/// One check's name and its problem (`None`: it passed).
pub type Check = (String, Option<String>);

/// A run's checks, in order, and the configuration the process reported.
#[derive(Debug, Default)]
pub struct Report {
    pub checks: Vec<Check>,
    pub config: Vec<String>,
}

impl Report {
    fn record(&mut self, name: impl Into<String>, problem: Option<String>) {
        self.checks.push((name.into(), problem));
    }

    /// A fetch that failed is a failed check, never a pass.
    fn answer(&mut self, name: &str, got: Result<Answer, String>) -> Option<Answer> {
        match got {
            Ok(a) => Some(a),
            Err(e) => {
                self.record(name, Some(e));
                None
            }
        }
    }

    pub fn passed(&self) -> bool {
        !self.checks.is_empty() && self.checks.iter().all(|(_, p)| p.is_none())
    }

    /// The run's exit status: 0 only when every check passed.
    pub fn exit_code(&self) -> u8 {
        if self.passed() { 0 } else { 1 }
    }

    /// The run's lines: one per check, the configuration, then the result.
    pub fn lines(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .checks
            .iter()
            .map(|(name, problem)| match problem {
                None => format!("PASS {name}"),
                Some(p) => format!("FAIL {name}: {p}"),
            })
            .collect();
        out.extend(self.config.iter().cloned());
        let failed: Vec<&str> = self
            .checks
            .iter()
            .filter(|(_, p)| p.is_some())
            .map(|(n, _)| n.as_str())
            .collect();
        let n = self.checks.len();
        out.push(if n == 0 {
            "smoke: RESULT FAIL no check ran".to_owned()
        } else if failed.is_empty() {
            format!("smoke: RESULT PASS {n}/{n} checks")
        } else {
            format!(
                "smoke: RESULT FAIL {}/{n} checks failed: {}",
                failed.len(),
                failed.join("; ")
            )
        });
        out
    }
}

/// Probes the daemon at `https` and `http`. With `state_dir`, the served CA
/// must be the one there; with `pid`, `/api/status` must come from it.
pub async fn probe(
    https: SocketAddr,
    http: SocketAddr,
    state_dir: Option<&Path>,
    pid: Option<u32>,
) -> Report {
    let mut r = Report::default();
    if let Err(e) = load() {
        r.record("the smoke definition loads", Some(e.to_owned()));
        return r;
    }
    let def = definition();
    let host_plain = format!("{}:{}", def.host, http.port());

    let name = format!("plain {http} /ca.crt serves one PEM CA certificate");
    let Some(ca) = r.answer(
        &name,
        plain(http, &get("/ca.crt", host_plain.clone())).await,
    ) else {
        return r;
    };
    r.record(name, check_ca(&ca));
    let Some(der) = (ca.status == 200).then(|| pem_to_der(&ca.text())).flatten() else {
        r.record("HTTPS probes", Some("skipped: no CA to trust".to_owned()));
        return r;
    };
    let ca_fp = fingerprint(&der);
    if let Some(dir) = state_dir {
        let on_disk = match std::fs::read(dir.join(&def.ca_cert_file)) {
            Ok(bytes) => fingerprint(&bytes),
            Err(e) => format!("unreadable ({e})"),
        };
        r.record(
            "the served CA is the state folder's",
            (on_disk != ca_fp).then(|| format!("disk {on_disk}, served {ca_fp}")),
        );
    }

    let name = format!("plain {http} / is the certificate page");
    if let Some(page) = r.answer(&name, plain(http, &get("/", host_plain.clone())).await) {
        r.record(name, check_page(&page, "certificate"));
        let assets = page_assets(&page);
        r.record("plain / loads a built script", check_loads_script(&assets));
        for a in &assets {
            let name = format!("plain {a}");
            if let Some(got) = r.answer(&name, plain(http, &get(a, host_plain.clone())).await) {
                r.record(name, check_asset(&got, a));
            }
        }
    }
    let name = "plain /api/status is not served in the clear (redirect to HTTPS)";
    if let Some(got) = r.answer(name, plain(http, &get("/api/status", host_plain)).await) {
        r.record(name, check_redirect(&got, &def.host, https.port()));
    }

    let mut roots = RootCertStore::empty();
    if let Err(e) = roots.add(CertificateDer::from(der)) {
        r.record(
            "the served CA loads as a trust anchor",
            Some(format!("refused: {e}")),
        );
        return r;
    }
    let tls = TlsConnector::from(Arc::new(
        ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    ));
    let host_tls = format!("{}:{}", def.host, https.port());
    let name = format!(
        "HTTPS {https} certificate for {} chains to the served CA",
        def.host
    );
    let Some(root) = r.answer(
        &name,
        secure(https, &tls, &get("/", host_tls.clone())).await,
    ) else {
        return r;
    };
    r.record(name, None);
    r.record(
        format!("HTTPS {https} / is the setup page"),
        check_page(&root, "secure"),
    );
    let assets = page_assets(&root);
    r.record("HTTPS / loads a built script", check_loads_script(&assets));
    for a in &assets {
        let name = format!("HTTPS {a}");
        if let Some(got) = r.answer(&name, secure(https, &tls, &get(a, host_tls.clone())).await) {
            r.record(name, check_asset(&got, a));
        }
    }
    for route in &def.secure_routes {
        let name = format!("HTTPS {route} is the setup page");
        if let Some(got) = r.answer(
            &name,
            secure(https, &tls, &get(route, host_tls.clone())).await,
        ) {
            r.record(name, check_page(&got, "secure"));
        }
    }
    for path in &def.fixed_files {
        let name = format!("HTTPS {path}");
        if let Some(got) = r.answer(
            &name,
            secure(https, &tls, &get(path, host_tls.clone())).await,
        ) {
            r.record(name, check_asset(&got, path));
        }
    }
    let name = "HTTPS /api/setup reports the served CA and the node's names";
    let setup = r.answer(
        name,
        secure(https, &tls, &get("/api/setup", host_tls.clone())).await,
    );
    if let Some(got) = &setup {
        r.record(name, check_setup(got, &ca_fp));
    }
    let name = "HTTPS /api/status comes from the running process";
    let status = r.answer(
        name,
        secure(https, &tls, &get("/api/status", host_tls.clone())).await,
    );
    if let Some(got) = &status {
        r.record(name, check_status(got, pid));
    }
    let name = "HTTPS /api/hub without a session is refused (401)";
    if let Some(got) = r.answer(
        name,
        secure(https, &tls, &get("/api/hub", host_tls.clone())).await,
    ) {
        r.record(name, check_refused(&got, 401));
    }
    let name = "HTTPS a host that is not the node is refused (421)";
    let evil = format!("evil.example:{}", https.port());
    if let Some(got) = r.answer(name, secure(https, &tls, &get("/api/setup", evil)).await) {
        r.record(name, check_refused(&got, 421));
    }
    let name = "HTTPS a sign-in from another origin is refused (403)";
    let sign_in = Request {
        method: "POST",
        path: "/api/session",
        host: host_tls,
        headers: &[
            ("Origin", "https://evil.example"),
            ("Content-Type", "application/json"),
        ],
        body: br#"{"password":"x"}"#,
    };
    if let Some(got) = r.answer(name, secure(https, &tls, &sign_in).await) {
        r.record(name, check_refused(&got, 403));
    }

    // The active configuration, as the running process reports it (strings
    // shown bare, as smoke.py shows them).
    let shown = |v: &serde_json::Value| v.as_str().map_or_else(|| v.to_string(), str::to_owned);
    let s = status.and_then(|a| a.json()).unwrap_or_default();
    let st = setup.and_then(|a| a.json()).unwrap_or_default();
    let cp = &s["control_plane"];
    r.config.push(format!(
        "config: version {} pid {} https {https} http {http} state {}",
        shown(&cp["version"]),
        shown(&cp["pid"]),
        state_dir.map_or("not read".to_owned(), |d| d.display().to_string())
    ));
    r.config.push(format!(
        "config: names {} claimed {} claim {} overall {}",
        st["names"],
        st["claimed"],
        shown(&st["claim"]),
        shown(&s["overall"])
    ));
    r.config.push(format!("config: CA fingerprint {ca_fp}"));
    r
}

/// Where a probe on this machine reaches a listener bound to `bound`: the
/// same port on loopback when it listens on every address.
pub fn local(bound: SocketAddr) -> SocketAddr {
    let ip = match bound.ip() {
        std::net::IpAddr::V4(v4) if v4.is_unspecified() => {
            std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)
        }
        std::net::IpAddr::V6(v6) if v6.is_unspecified() => {
            std::net::IpAddr::V6(std::net::Ipv6Addr::LOCALHOST)
        }
        other => other,
    };
    SocketAddr::new(ip, bound.port())
}

// Property tests (THREAT_MODEL.md §6). Record:
// docs/build-records/2026-12-19-smoke-dechunk-overflow.md
#[cfg(test)]
#[path = "properties/smoke.rs"]
mod properties;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::Component;

    fn answer(status: u16, headers: &[(&str, &str)], body: &[u8]) -> Answer {
        Answer {
            status,
            headers: headers
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            body: body.to_vec(),
        }
    }

    // ---- the shared definition is the code's --------------------------------

    #[test]
    fn the_definition_loads() {
        assert!(load().is_ok(), "{:?}", load().err());
        assert!(!std::ptr::eq(definition(), &UNLOADED));
    }

    #[test]
    fn the_definition_names_the_components_the_status_reports() {
        let mut want: Vec<String> = Component::ALL
            .iter()
            .map(|c| {
                serde_json::to_value(c)
                    .unwrap()
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect();
        want.sort();
        assert_eq!(definition().components, want);
    }

    #[test]
    fn the_definition_holds_the_csp_start_and_the_ca_file() {
        assert!(crate::ui::CSP.starts_with(&definition().csp_start));
        assert!(definition().csp_start.ends_with(';'), "a whole directive");
        assert_eq!(definition().ca_cert_file, crate::tls::CA_CERT);
        assert_eq!(definition().host, "localhost", "always one of the names");
    }

    #[test]
    fn the_definition_holds_the_built_files_types() {
        let build = include_str!("../build.rs");
        assert!(!definition().asset_types.is_empty());
        for (ext, ty) in &definition().asset_types {
            let line = format!("\"{ext}\" => \"{ty}\",");
            assert!(build.contains(&line), "build.rs lacks {line}");
        }
    }

    /// Both directions (B1 repair 1, verifier finding I1): every page and
    /// file the router serves is in the definition, and only those.
    #[test]
    fn the_definition_lists_exactly_the_routers_pages_and_files() {
        assert_eq!(definition().secure_routes, crate::ui::SECURE_PAGE_ROUTES);
        assert_eq!(definition().fixed_files, crate::ui::FIXED_FILES);
    }

    #[tokio::test]
    async fn each_listed_route_and_file_is_served_and_others_are_not() {
        use tower::ServiceExt;
        let router: axum::Router = crate::ui::secure_routes();
        let ask = |path: String| {
            let router = router.clone();
            async move {
                let req = axum::http::Request::get(path)
                    .body(axum::body::Body::empty())
                    .unwrap();
                router.oneshot(req).await.unwrap().status().as_u16()
            }
        };
        for route in definition()
            .secure_routes
            .iter()
            .chain(&definition().fixed_files)
        {
            assert_eq!(ask(route.clone()).await, 200, "{route}");
        }
        assert_ne!(ask("/not-a-route".to_owned()).await, 200);
    }

    // ---- parsing --------------------------------------------------------------

    #[test]
    fn answers_parse_by_length_chunks_or_end() {
        let a = parse_answer(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhiXX").unwrap();
        assert_eq!((a.status, a.body.as_slice()), (200, &b"hi"[..]));
        let a = parse_answer(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nhi\r\n3;x\r\n yo\r\n0\r\n\r\n",
        )
        .unwrap();
        assert_eq!(a.body, b"hi yo");
        let a = parse_answer(b"HTTP/1.1 404 Not Found\r\nX: y\r\n\r\nrest").unwrap();
        assert_eq!((a.status, a.body.as_slice()), (404, &b"rest"[..]));
        assert_eq!(a.header("x"), Some("y"));
        for bad in [
            &b""[..],
            b"HTTP/1.1 200 OK\r\n",
            b"SSH-2.0 x\r\n\r\n",
            b"HTTP/1.1 x OK\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nshort",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nab",
            b"HTTP/1.1 200 OK\r\nno colon\r\n\r\n",
        ] {
            assert!(parse_answer(bad).is_err(), "{bad:?}");
        }
    }

    /// Repair 2 (verifier round 2, findings 1-3): a chunk must be followed by
    /// its whole data and CRLF; one byte short is refused, never sliced past
    /// (a wrong bound panics instead of refusing).
    #[test]
    fn a_chunk_needs_its_whole_data_and_line_end() {
        let chunked = |rest: &[u8]| {
            let mut raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
            raw.extend_from_slice(rest);
            parse_answer(&raw)
        };
        assert_eq!(
            chunked(b"5\r\nabcde\r\n1\r\nf\r\n0\r\n\r\n").unwrap().body,
            b"abcdef"
        );
        for short in [&b"5\r\nabcde"[..], b"5\r\nabcde\r", b"1\r\na\r", b"1\r\na"] {
            assert_eq!(
                chunked(short).unwrap_err(),
                "the body ended inside a chunk",
                "{short:?}"
            );
        }
        // A whole chunk, then nothing: the next size line is what is missing.
        assert_eq!(
            chunked(b"2\r\nhi\r\n").unwrap_err(),
            "a chunk without its size line"
        );
    }

    /// A stream that yields `data` in pieces, then ends as `end` says
    /// (`None`: a clean end), and accepts every write.
    struct Peer {
        data: Vec<u8>,
        at: usize,
        end: Option<std::io::ErrorKind>,
    }

    impl Peer {
        fn new(data: Vec<u8>, end: Option<std::io::ErrorKind>) -> Self {
            Self { data, at: 0, end }
        }
    }

    impl AsyncRead for Peer {
        fn poll_read(
            mut self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
            buf: &mut tokio::io::ReadBuf<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            let left = self.data.len() - self.at;
            if left > 0 {
                let n = left.min(buf.remaining()).min(64 * 1024);
                let at = self.at;
                buf.put_slice(&self.data[at..at + n]);
                self.at += n;
                return std::task::Poll::Ready(Ok(()));
            }
            std::task::Poll::Ready(match self.end {
                None => Ok(()),
                Some(kind) => Err(std::io::Error::new(kind, "peer")),
            })
        }
    }

    impl AsyncWrite for Peer {
        fn poll_write(
            self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
            buf: &[u8],
        ) -> std::task::Poll<std::io::Result<usize>> {
            std::task::Poll::Ready(Ok(buf.len()))
        }
        fn poll_flush(
            self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }
        fn poll_shutdown(
            self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }
    }

    const OK_HEAD: &[u8] = b"HTTP/1.1 200 OK\r\n\r\n";

    async fn over(data: Vec<u8>, end: Option<std::io::ErrorKind>) -> Result<Answer, String> {
        exchange(Peer::new(data, end), &get("/", "localhost".to_owned())).await
    }

    /// An answer of exactly `len` bytes, its body read to the end.
    fn answer_of(len: usize) -> Vec<u8> {
        let mut raw = OK_HEAD.to_vec();
        raw.resize(len, b'x');
        raw
    }

    /// Repair 2 (findings 6, 7, 11, 12 and the MAX_ANSWER nit): the limit is
    /// 8 MiB, an answer of exactly that much is read whole, one byte more is
    /// refused.
    #[tokio::test]
    async fn an_answer_is_read_whole_up_to_the_limit_and_refused_past_it() {
        assert_eq!(MAX_ANSWER, 8_388_608);
        let a = over(answer_of(MAX_ANSWER), None).await.unwrap();
        assert_eq!(a.body.len(), MAX_ANSWER - OK_HEAD.len());
        assert_eq!(
            over(answer_of(MAX_ANSWER + 1), None).await.unwrap_err(),
            "an answer over 8388608 bytes"
        );
        assert_eq!(
            over(answer_of(MAX_ANSWER + 4096), None).await.unwrap_err(),
            "an answer over 8388608 bytes"
        );
    }

    /// Repair 2 (findings 4, 5, 8, 9, 10): only a TLS peer's missing
    /// close_notify after an answer is forgiven; any other read error, or that
    /// one before any byte, fails the fetch.
    #[tokio::test]
    async fn only_an_unclean_end_after_the_answer_is_forgiven() {
        use std::io::ErrorKind::{ConnectionReset, UnexpectedEof};
        let whole = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi".to_vec();
        let a = over(whole.clone(), Some(UnexpectedEof)).await.unwrap();
        assert_eq!((a.status, a.body.as_slice()), (200, &b"hi"[..]));
        let a = over(whole.clone(), None).await.unwrap();
        assert_eq!(a.body, b"hi");
        assert_eq!(
            over(whole, Some(ConnectionReset)).await.unwrap_err(),
            "read: peer"
        );
        assert_eq!(
            over(Vec::new(), Some(UnexpectedEof)).await.unwrap_err(),
            "read: peer"
        );
        assert_eq!(
            over(Vec::new(), Some(ConnectionReset)).await.unwrap_err(),
            "read: peer"
        );
    }

    #[test]
    fn a_pem_body_is_exactly_one_certificate() {
        let pem = "-----BEGIN CERTIFICATE-----\nAAEC\n-----END CERTIFICATE-----\n";
        assert_eq!(pem_to_der(pem), Some(vec![0, 1, 2]));
        for bad in [
            "",
            "AAEC",
            "-----BEGIN CERTIFICATE-----\n-----END CERTIFICATE-----\n",
            "-----BEGIN CERTIFICATE-----\nAA!C\n-----END CERTIFICATE-----\n",
            "x-----BEGIN CERTIFICATE-----\nAAEC\n-----END CERTIFICATE-----\n",
            "-----BEGIN CERTIFICATE-----\nAAEC\n-----END CERTIFICATE-----\nmore",
        ] {
            assert_eq!(pem_to_der(bad), None, "{bad:?}");
        }
    }

    // ---- checks ---------------------------------------------------------------

    const CA_TYPE: (&str, &str) = ("Content-Type", "application/x-x509-ca-cert");
    const PEM: &[u8] = b"-----BEGIN CERTIFICATE-----\nAAEC\n-----END CERTIFICATE-----\n";

    #[test]
    fn the_ca_check() {
        assert_eq!(check_ca(&answer(200, &[CA_TYPE], PEM)), None);
        assert!(check_ca(&answer(404, &[CA_TYPE], PEM)).is_some());
        assert!(check_ca(&answer(200, &[("Content-Type", "text/plain")], PEM)).is_some());
        assert!(check_ca(&answer(200, &[CA_TYPE], b"x")).is_some());
    }

    fn page(marker: &str) -> Vec<u8> {
        format!(
            "<html><meta name=\"rikuri-page\" content=\"{marker}\"><script src=\"/assets/a.js\"></script><link href=\"/assets/b.css\"><a href=\"/other\">"
        )
        .into_bytes()
    }

    const PAGE_HEADERS: [(&str, &str); 3] = [
        ("Content-Type", "text/html; charset=utf-8"),
        (
            "Content-Security-Policy",
            "default-src 'none'; script-src 'self'",
        ),
        ("X-Frame-Options", "DENY"),
    ];

    #[test]
    fn the_page_check() {
        assert_eq!(
            check_page(&answer(200, &PAGE_HEADERS, &page("secure")), "secure"),
            None
        );
        assert!(check_page(&answer(200, &PAGE_HEADERS, &page("certificate")), "secure").is_some());
        assert!(check_page(&answer(500, &PAGE_HEADERS, &page("secure")), "secure").is_some());
        for drop in 0..PAGE_HEADERS.len() {
            let mut h = PAGE_HEADERS.to_vec();
            h.remove(drop);
            assert!(
                check_page(&answer(200, &h, &page("secure")), "secure").is_some(),
                "{drop}"
            );
        }
        let mut h = PAGE_HEADERS.to_vec();
        h[1] = ("Content-Security-Policy", "default-src *;");
        assert!(check_page(&answer(200, &h, &page("secure")), "secure").is_some());
        h = PAGE_HEADERS.to_vec();
        h[2] = ("X-Frame-Options", "SAMEORIGIN");
        assert!(check_page(&answer(200, &h, &page("secure")), "secure").is_some());
    }

    #[test]
    fn the_assets_of_a_page_and_its_script() {
        let a = answer(200, &PAGE_HEADERS, &page("secure"));
        assert_eq!(page_assets(&a), ["/assets/a.js", "/assets/b.css"]);
        assert_eq!(check_loads_script(&page_assets(&a)), None);
        assert!(check_loads_script(&["/assets/b.css".to_owned()]).is_some());
        assert!(check_loads_script(&[]).is_some());
    }

    #[test]
    fn the_asset_check() {
        let js = ("Content-Type", "text/javascript; charset=utf-8");
        assert_eq!(
            check_asset(&answer(200, &[js], b"let a"), "/assets/a.js"),
            None
        );
        assert!(check_asset(&answer(404, &[js], b"let a"), "/assets/a.js").is_some());
        assert!(check_asset(&answer(200, &[js], b""), "/assets/a.js").is_some());
        assert!(check_asset(&answer(200, &[js], b"let a"), "/assets/a.css").is_some());
        assert!(check_asset(&answer(200, &[js], b"let a"), "/assets/a.exe").is_some());
        assert!(check_asset(&answer(200, &[js], b" \n<!DOCTYPE html>"), "/assets/a.js").is_some());
        assert!(check_asset(&answer(200, &[js], b"<HTML>"), "/assets/a.js").is_some());
        let svg = ("Content-Type", "image/svg+xml");
        assert_eq!(
            check_asset(&answer(200, &[svg], b"<svg/>"), "/favicon.svg"),
            None
        );
        assert!(check_asset(&answer(200, &[svg], b"<g/>"), "/favicon.svg").is_some());
    }

    #[test]
    fn the_redirect_check() {
        let at = |s: u16, loc: &str, port: u16| {
            check_redirect(&answer(s, &[("Location", loc)], b""), "localhost", port)
        };
        let want = "https://localhost:8443/api/status";
        for s in [301, 302, 307, 308] {
            assert_eq!(at(s, want, 8443), None);
        }
        assert_eq!(at(308, "https://localhost/api/status", 443), None);
        assert!(at(200, want, 8443).is_some());
        assert!(check_redirect(&answer(308, &[], b""), "localhost", 8443).is_some());
        // Verifier finding I1 (PR #208, extra pass 1): only the node's own
        // HTTPS status URL passes, as in smoke.py.
        for wrong in [
            "http://localhost:8443/api/status",
            "https://evil.example/",
            "https://evil.example:8443/api/status",
            "https://localhost:8444/api/status",
            "https://localhost:443/api/status",
            "https://localhost/api/status",
            "https://localhost:8443/",
            "https://localhost:8443/api/status/x",
            "https://localhost:8443/api/status?x",
            "https://localhost:8443/api/statu",
            "https://localhost.evil.example:8443/api/status",
            " https://localhost:8443/api/status",
        ] {
            assert!(at(308, wrong, 8443).is_some(), "{wrong} passed");
        }
        assert!(at(308, "https://localhost:443/api/status", 443).is_some());
        assert!(at(308, "https://localhost:8443/api/status", 443).is_some());
        let named_host = |loc: &str| {
            check_redirect(
                &answer(308, &[("Location", loc)], b""),
                "rikuri01.local",
                8443,
            )
        };
        assert_eq!(named_host("https://rikuri01.local:8443/api/status"), None);
        assert!(named_host("https://localhost:8443/api/status").is_some());
        let named = at(308, "https://evil.example/", 8443).unwrap_or_default();
        assert!(named.contains(want), "{named}");
    }

    #[test]
    fn the_setup_check() {
        let ok = br#"{"ca_fingerprint_sha256":"AB","claimed":false,"claim":"open","names":["localhost","x.local"]}"#;
        assert_eq!(check_setup(&answer(200, &[], ok), "AB"), None);
        assert!(check_setup(&answer(200, &[], ok), "CD").is_some());
        assert!(check_setup(&answer(500, &[], ok), "AB").is_some());
        for names in [
            r#""localhost""#,
            r#""localhost x.local""#,
            r#"{"localhost":1}"#,
            r#"["localhost",1]"#,
            "[]",
            "null",
        ] {
            let body = format!(
                r#"{{"ca_fingerprint_sha256":"AB","claimed":false,"claim":"open","names":{names}}}"#
            );
            assert!(
                check_setup(&answer(200, &[], body.as_bytes()), "AB").is_some(),
                "{names}"
            );
        }
        let no_claim = br#"{"ca_fingerprint_sha256":"AB","claimed":"no","claim":"open","names":["localhost"]}"#;
        assert!(check_setup(&answer(200, &[], no_claim), "AB").is_some());
        assert!(check_setup(&answer(200, &[], b"[]"), "AB").is_some());
    }

    #[test]
    fn the_status_check() {
        let ok = br#"{"control_plane":{"version":"0.1.0","pid":7},"components":{"os":{},"lnd":{},"tor":{},"bitcoind":{}},"overall":"unknown"}"#;
        assert_eq!(check_status(&answer(200, &[], ok), Some(7)), None);
        assert_eq!(check_status(&answer(200, &[], ok), None), None);
        assert!(check_status(&answer(200, &[], ok), Some(8)).is_some());
        assert!(check_status(&answer(503, &[], ok), None).is_some());
        for bad in [
            br#"{"control_plane":{"version":""},"components":{"os":{},"lnd":{},"tor":{},"bitcoind":{}},"overall":"unknown"}"#.as_slice(),
            br#"{"control_plane":{"version":"1"},"components":{"os":{},"lnd":{},"tor":{}},"overall":"unknown"}"#,
            br#"{"control_plane":{"version":"1"},"components":{"os":{},"lnd":{},"tor":{},"bitcoind":{}},"overall":"fine"}"#,
            b"{}",
        ] {
            assert!(check_status(&answer(200, &[], bad), None).is_some());
        }
    }

    #[test]
    fn the_refusal_check() {
        assert_eq!(
            check_refused(&answer(401, &[], br#"{"error":"x"}"#), 401),
            None
        );
        assert!(check_refused(&answer(200, &[], br#"{"error":"x"}"#), 401).is_some());
        assert!(check_refused(&answer(401, &[], b"{}"), 401).is_some());
        assert!(check_refused(&answer(401, &[], b"no"), 401).is_some());
    }

    #[test]
    fn the_result_line() {
        let mut r = Report::default();
        assert!(!r.passed());
        assert_eq!(r.exit_code(), 1);
        assert_eq!(r.lines().last().unwrap(), "smoke: RESULT FAIL no check ran");
        r.record("a", None);
        assert!(r.passed());
        assert_eq!(r.exit_code(), 0);
        assert_eq!(r.lines().last().unwrap(), "smoke: RESULT PASS 1/1 checks");
        r.record("b", Some("why".to_owned()));
        assert!(!r.passed());
        assert_eq!(r.exit_code(), 1);
        assert_eq!(r.lines()[1], "FAIL b: why");
        assert_eq!(
            r.lines().last().unwrap(),
            "smoke: RESULT FAIL 1/2 checks failed: b"
        );
    }

    #[test]
    fn every_address_is_reached_on_loopback() {
        let any: SocketAddr = "0.0.0.0:443".parse().unwrap();
        assert_eq!(local(any), "127.0.0.1:443".parse().unwrap());
        let any6: SocketAddr = "[::]:80".parse().unwrap();
        assert_eq!(local(any6), "[::1]:80".parse().unwrap());
        let one: SocketAddr = "192.168.1.5:443".parse().unwrap();
        assert_eq!(local(one), one);
        // Repair 2 (round-2 nit): only the unspecified IPv6 address moves.
        let one6: SocketAddr = "[2001:db8::5]:443".parse().unwrap();
        assert_eq!(local(one6), one6);
    }
}
