#!/usr/bin/env python3
"""The smoke run (B0.3; BUILD-PROCEDURE Phase 0): one command that probes
every port, page and API answer the control plane claims to provide, each by
a content marker of its own (never only "the port answers"), and echoes the
configuration the running process reports.

    smoke.py --start BINARY
        Starts BINARY (the daemon) with a scratch state folder and both
        listeners on loopback port 0, reads the ports it bound from its log,
        probes it, stops it with SIGTERM and expects a clean exit. The full
        gate runs this inside the test-safety layer (step 9).
    smoke.py --https HOST:PORT --http HOST:PORT [--state-dir DIR]
        Probes a daemon that is already running, from the same machine: the
        status report answers without a session on loopback only.

Trust: the HTTPS probes trust only the CA the plain listener serves, and
check that the API reports that CA's fingerprint. With a state folder (always
in --start mode) that CA must also be the one on disk, so a daemon serving
some other certificate fails.

What it does not see (blind spots): mDNS, the claim screen on tty2, the
systemd units and greenboot checks of the OS image (the image's VM drills
cover those), a claimed node's signed-in pages, and the degraded answer of a
node whose identity is lost.

Output: one PASS or FAIL line per check, the configuration lines, then
`smoke: RESULT PASS n/n checks` (exit 0) or `smoke: RESULT FAIL ...` (exit 1).
Record: docs/build-records/2026-12-08-b0-3-smoke.md; port 0:
docs/build-records/2026-12-08-smoke-port-zero.md
"""
import argparse
import base64
import hashlib
import http.client
import json
import os
import re
import signal
import socket
import ssl
import subprocess
import sys
import tempfile
import time

# What to probe, shared with the node's own run (`rikuri-control-plane smoke`,
# smoke.rs), whose tests hold it to the code it describes (B1, record
# docs/build-records/2026-12-08-node-smoke.md).
DEFINITION_FILE = os.path.join(
    os.path.dirname(os.path.abspath(__file__)), "..", "..",
    "control-plane", "crates", "rikuri-control", "src", "smoke.json",
)
with open(DEFINITION_FILE, encoding="utf-8") as _f:
    DEFINITION = json.load(_f)
CA_CERT = DEFINITION["ca_cert_file"]  # tls.rs CA_CERT
ASSET_TYPES = DEFINITION["asset_types"]  # build.rs content_type
COMPONENTS = DEFINITION["components"]  # status.rs Component::ALL
CSP_START = DEFINITION["csp_start"]  # ui.rs CSP
HOST = DEFINITION["host"]  # always one of the node's names (config.rs)
SECURE_ROUTES = DEFINITION["secure_routes"]  # ui.rs secure_routes, besides "/"
FIXED_FILES = DEFINITION["fixed_files"]  # ui.rs shared routes
START_SECONDS = 60
# The lines main.rs logs at info once a listener is bound, and the field that
# holds the address the system gave it.
BOUND = re.compile(r"\b(HTTPS listener|plain listener): .*?\bbound=(\S+)")


class Response:
    def __init__(self, status, headers, body):
        self.status = status
        self.headers = {k.lower(): v for k, v in headers}
        self.body = body

    def text(self):
        return self.body.decode("utf-8", "replace")

    def json(self):
        try:
            return json.loads(self.body)
        except ValueError:
            return None


def fingerprint(der):
    """The node's fingerprint form (random.rs): SHA-256, uppercase, colons."""
    return ":".join(f"{b:02X}" for b in hashlib.sha256(der).digest())


def pem_to_der(pem):
    m = re.fullmatch(
        r"-----BEGIN CERTIFICATE-----\n([A-Za-z0-9+/=\n]+)-----END CERTIFICATE-----\n?", pem
    )
    if not m:
        return None
    try:
        return base64.b64decode(m.group(1).replace("\n", ""), validate=True)
    except ValueError:
        return None


# ---- checks: each takes what was fetched and returns None or the problem --


def check_ca(resp):
    if resp.status != 200:
        return f"status {resp.status}, want 200"
    if resp.headers.get("content-type") != "application/x-x509-ca-cert":
        return f"content-type {resp.headers.get('content-type')!r}"
    if pem_to_der(resp.text()) is None:
        return "body is not one PEM certificate"
    return None


def check_page(resp, page):
    """A page: 200, HTML, the node's CSP, its own marker, framing refused."""
    if resp.status != 200:
        return f"status {resp.status}, want 200"
    if not resp.headers.get("content-type", "").startswith("text/html"):
        return f"content-type {resp.headers.get('content-type')!r}"
    if not resp.headers.get("content-security-policy", "").startswith(CSP_START):
        return "no content-security-policy starting " + repr(CSP_START)
    if resp.headers.get("x-frame-options") != "DENY":
        return "x-frame-options is not DENY"
    marker = f'<meta name="rikuri-page" content="{page}">'
    if marker not in resp.text():
        return f"marker {marker} missing"
    return None


def page_assets(resp):
    """The built files a page loads (its script and style sheets)."""
    return sorted(set(re.findall(r'(?:src|href)="(/assets/[^"]+)"', resp.text())))


def check_loads_script(assets):
    """A page with no built script renders nothing: its assets are missing."""
    if not any(a.endswith(".js") for a in assets):
        return f"the page loads no built script (assets {assets!r})"
    return None


def check_asset(resp, path):
    """A built file: 200, the type its name calls for, and not a page (an
    HTML fallback where a script belongs leaves the page blank)."""
    if resp.status != 200:
        return f"status {resp.status}, want 200"
    want = ASSET_TYPES.get(path.rsplit(".", 1)[-1])
    if want is None:
        return f"{path} has no known type"
    if resp.headers.get("content-type") != want:
        return f"content-type {resp.headers.get('content-type')!r}, want {want!r}"
    if not resp.body:
        return "empty body"
    head = resp.body.lstrip()[:15].lower()
    if head.startswith((b"<!doctype html", b"<html")):
        return "body is an HTML page"
    if want == "image/svg+xml" and b"<svg" not in resp.body:
        return "body has no <svg"
    return None


def check_redirect(resp, https_port):
    """The plain listener has no API: anything else redirects to HTTPS, on
    the port the HTTPS listener is bound to (none named for 443)."""
    if resp.status not in (301, 302, 307, 308):
        return f"status {resp.status}, want a redirect"
    location = resp.headers.get("location", "")
    port = "" if https_port == 443 else f":{https_port}"
    want = f"https://{HOST}{port}/api/status"
    if location != want:
        return f"location {location!r}, want {want!r}"
    return None


def check_setup(resp, ca_fp):
    if resp.status != 200:
        return f"status {resp.status}, want 200"
    data = resp.json()
    if not isinstance(data, dict):
        return "body is not a JSON object"
    if data.get("ca_fingerprint_sha256") != ca_fp:
        return f"reports CA {data.get('ca_fingerprint_sha256')!r}, served {ca_fp!r}"
    if not isinstance(data.get("claimed"), bool) or not isinstance(data.get("claim"), str):
        return "claimed/claim missing"
    names = data.get("names")
    if not isinstance(names, list) or not all(isinstance(n, str) for n in names):
        return f"names {names!r} is not a list of names"
    if HOST not in names:
        return f"names {names!r} lack {HOST}"
    return None


def check_status(resp, pid=None):
    """Runtime truth: the version and process come from the process itself."""
    if resp.status != 200:
        return f"status {resp.status}, want 200"
    data = resp.json()
    if not isinstance(data, dict):
        return "body is not a JSON object"
    cp = data.get("control_plane") or {}
    if not isinstance(cp.get("version"), str) or not cp["version"]:
        return "no control_plane.version"
    if pid is not None and cp.get("pid") != pid:
        return f"pid {cp.get('pid')!r}, the started process is {pid}"
    if sorted((data.get("components") or {}).keys()) != COMPONENTS:
        return f"components {sorted((data.get('components') or {}).keys())!r}"
    if data.get("overall") not in ("healthy", "degraded", "down", "unknown"):
        return f"overall {data.get('overall')!r}"
    return None


def check_refused(resp, want):
    if resp.status != want:
        return f"status {resp.status}, want {want}"
    if not isinstance(resp.json(), dict) or "error" not in resp.json():
        return "no error body"
    return None


# ---- fetching -------------------------------------------------------------


def fetch(conn_factory, method, path, host, headers=None, body=None):
    conn = conn_factory()
    try:
        h = {"Host": host}
        h.update(headers or {})
        conn.request(method, path, body=body, headers=h)
        r = conn.getresponse()
        return Response(r.status, r.getheaders(), r.read())
    finally:
        conn.close()


def split(addr):
    host, _, port = addr.rpartition(":")
    return host, int(port)


def bound_addresses(log_text):
    """The (https, plain) addresses the daemon's log says it bound; either is
    None until its line is there. The first line of each counts."""
    found = {}
    for line in log_text.splitlines():
        m = BOUND.search(line)
        if m:
            found.setdefault(m.group(1), m.group(2))
    return found.get("HTTPS listener"), found.get("plain listener")


def wait_bound(log_path, proc, seconds):
    """Waits for both bound addresses in the log at log_path; returns
    (https, plain, problem-or-None)."""
    deadline = time.monotonic() + seconds
    while True:
        with open(log_path, encoding="utf-8", errors="replace") as f:
            https, plain = bound_addresses(f.read())
        if https and plain:
            return https, plain, None
        if proc.poll() is not None:
            return None, None, f"the daemon exited with {proc.returncode} before it listened"
        if time.monotonic() >= deadline:
            missing = " and ".join(n for n, a in (("HTTPS", https), ("plain", plain)) if not a)
            return None, None, f"the daemon's log names no bound {missing} address within {seconds} s"
        time.sleep(0.1)


def wait_for(addr, proc, seconds):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if proc is not None and proc.poll() is not None:
            return f"the daemon exited with {proc.returncode} before it listened"
        try:
            socket.create_connection(split(addr), timeout=1).close()
            return None
        except OSError:
            time.sleep(0.2)
    return f"nothing listened on {addr} within {seconds} s"


def probe(https, http_addr, state_dir=None, pid=None, out=sys.stdout):
    """Every check, in order; returns the list of (name, problem-or-None).
    A connection that fails midway is a failed check, never a pass."""
    results = []

    def record(name, problem):
        results.append((name, problem))
        print(f"{'FAIL' if problem else 'PASS'} {name}" + (f": {problem}" if problem else ""), file=out)

    try:
        _probe(https, http_addr, state_dir, pid, out, record)
    except (OSError, http.client.HTTPException) as e:
        record("the probes reach the daemon", f"{type(e).__name__}: {e}")
    return results


def _probe(https, http_addr, state_dir, pid, out, record):

    hh, hp = split(http_addr)

    def plain():
        return http.client.HTTPConnection(hh, hp, timeout=10)

    host_plain = f"{HOST}:{hp}"

    ca = fetch(plain, "GET", "/ca.crt", host_plain)
    record(f"plain {http_addr} /ca.crt serves one PEM CA certificate", check_ca(ca))
    der = pem_to_der(ca.text()) if ca.status == 200 else None
    if der is None:
        record("HTTPS probes", "skipped: no CA to trust")
        return
    ca_fp = fingerprint(der)
    if state_dir is not None:
        try:
            with open(os.path.join(state_dir, CA_CERT), "rb") as f:
                on_disk = fingerprint(f.read())
        except OSError as e:
            on_disk = f"unreadable ({e})"
        record("the served CA is the state folder's", None if on_disk == ca_fp else f"disk {on_disk}, served {ca_fp}")

    page = fetch(plain, "GET", "/", host_plain)
    record(f"plain {http_addr} / is the certificate page", check_page(page, "certificate"))
    assets = page_assets(page)
    record("plain / loads a built script", check_loads_script(assets))
    for a in assets:
        record(f"plain {a}", check_asset(fetch(plain, "GET", a, host_plain), a))
    record("plain /api/status is not served in the clear (redirect to HTTPS)",
           check_redirect(fetch(plain, "GET", "/api/status", host_plain), split(https)[1]))

    # Trusts this CA only, and checks the certificate for the name a browser
    # uses, whatever address the probe connects to.
    sh, sp = split(https)
    try:
        context = ssl.create_default_context(cadata=der)
    except ssl.SSLError as e:
        record("the served CA loads as a trust anchor", f"refused: {e}")
        return

    class Named(http.client.HTTPSConnection):
        def connect(self):
            raw = socket.create_connection((sh, sp), timeout=10)
            self.sock = context.wrap_socket(raw, server_hostname=HOST)

    def secure():
        return Named(sh, sp, timeout=10, context=context)

    host_tls = f"{HOST}:{sp}"
    try:
        tls_ok = fetch(secure, "GET", "/", host_tls)
        problem = None
    except (ssl.SSLError, OSError) as e:
        tls_ok, problem = None, f"TLS refused: {e}"
    record(f"HTTPS {https} certificate for {HOST} chains to the served CA", problem)
    if tls_ok is None:
        return
    record(f"HTTPS {https} / is the setup page", check_page(tls_ok, "secure"))
    assets = page_assets(tls_ok)
    record("HTTPS / loads a built script", check_loads_script(assets))
    for a in assets:
        record(f"HTTPS {a}", check_asset(fetch(secure, "GET", a, host_tls), a))
    for route in SECURE_ROUTES:
        record(f"HTTPS {route} is the setup page",
               check_page(fetch(secure, "GET", route, host_tls), "secure"))
    for path in FIXED_FILES:
        record(f"HTTPS {path}", check_asset(fetch(secure, "GET", path, host_tls), path))
    setup = fetch(secure, "GET", "/api/setup", host_tls)
    record("HTTPS /api/setup reports the served CA and the node's names", check_setup(setup, ca_fp))
    status = fetch(secure, "GET", "/api/status", host_tls)
    record("HTTPS /api/status comes from the running process", check_status(status, pid))
    record("HTTPS /api/hub without a session is refused (401)",
           check_refused(fetch(secure, "GET", "/api/hub", host_tls), 401))
    record("HTTPS a host that is not the node is refused (421)",
           check_refused(fetch(secure, "GET", "/api/setup", f"evil.example:{sp}"), 421))
    record("HTTPS a sign-in from another origin is refused (403)",
           check_refused(fetch(secure, "POST", "/api/session", host_tls,
                               {"Origin": "https://evil.example", "Content-Type": "application/json"},
                               b'{"password":"x"}'), 403))

    # The active configuration, as the running process reports it.
    s = status.json() or {}
    cp = s.get("control_plane") or {}
    st = setup.json() or {}
    print(f"config: version {cp.get('version')} pid {cp.get('pid')} https {https} http {http_addr}"
          f" state {state_dir or 'not read'}", file=out)
    print(f"config: names {st.get('names')} claimed {st.get('claimed')} claim {st.get('claim')}"
          f" overall {s.get('overall')}", file=out)
    print(f"config: CA fingerprint {ca_fp}", file=out)


def run_started(binary, out=sys.stdout):
    with tempfile.TemporaryDirectory(prefix="rikuri-smoke-") as tmp:
        state = os.path.join(tmp, "state")
        # Port 0: the system picks free ports and the daemon says which, so
        # no port is chosen here and lost before the daemon binds it.
        env = dict(os.environ, RIKURI_LISTEN="127.0.0.1:0", RIKURI_HTTP_LISTEN="127.0.0.1:0",
                   RIKURI_STATE_DIR=state, RUST_LOG="info")
        log_path = os.path.join(tmp, "daemon.log")
        with open(log_path, "wb") as log:
            proc = subprocess.Popen([binary], env=env, stdout=log, stderr=subprocess.STDOUT)
        results = []
        try:
            https, plain, problem = wait_bound(log_path, proc, START_SECONDS)
            if not problem:
                problem = wait_for(https, proc, START_SECONDS) or wait_for(plain, proc, START_SECONDS)
            if problem:
                results.append(("the daemon starts and listens", problem))
                print(f"FAIL the daemon starts and listens: {problem}", file=out)
            else:
                results += probe(https, plain, state_dir=state, pid=proc.pid, out=out)
        finally:
            if proc.poll() is None:
                proc.send_signal(signal.SIGTERM)
                try:
                    proc.wait(timeout=15)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()
            code = proc.returncode
            stop = None if code == 0 else f"exit {code}, want 0"
            results.append(("the daemon stops cleanly on SIGTERM", stop))
            print(f"{'FAIL' if stop else 'PASS'} the daemon stops cleanly on SIGTERM" + (f": {stop}" if stop else ""), file=out)
            if any(p for _, p in results):
                with open(log_path, encoding="utf-8", errors="replace") as f:
                    print("smoke: the daemon's log:\n" + f.read()[-4000:], file=out)
        return results


def summary(results, out=sys.stdout):
    failed = [n for n, p in results if p]
    if not results:
        print("smoke: RESULT FAIL no check ran", file=out)
        return 1
    if failed:
        print(f"smoke: RESULT FAIL {len(failed)}/{len(results)} checks failed: {'; '.join(failed)}", file=out)
        return 1
    print(f"smoke: RESULT PASS {len(results)}/{len(results)} checks", file=out)
    return 0


def main(argv=None):
    ap = argparse.ArgumentParser(description="The control plane smoke run (B0.3).")
    ap.add_argument("--start", metavar="BINARY")
    ap.add_argument("--https", metavar="HOST:PORT")
    ap.add_argument("--http", metavar="HOST:PORT")
    ap.add_argument("--state-dir")
    a = ap.parse_args(argv)
    if a.start and (a.https or a.http or a.state_dir):
        ap.error("--start takes no address or state folder: it picks its own")
    if a.start:
        return summary(run_started(a.start))
    if not (a.https and a.http):
        ap.error("give --start BINARY, or both --https and --http")
    return summary(probe(a.https, a.http, state_dir=a.state_dir))


if __name__ == "__main__":
    sys.exit(main())
