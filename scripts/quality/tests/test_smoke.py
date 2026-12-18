"""Tests for scripts/quality/smoke.py, the control plane's smoke run (B0.3).

Each check passes on the answer the daemon gives and fails on each way that
answer can be wrong (status, type, marker, policy, fingerprint, process); the
summary fails on any failure and on no check at all; a daemon that never
listens, or stops badly, fails; a plain listener serving no CA ends the run.
The run against the real daemon is gate step 9 itself.
Record: docs/build-records/2026-12-08-b0-3-smoke.md
Run: python3 -m unittest discover -s scripts/quality/tests -p 'test_*.py'
"""
import base64
import contextlib
import importlib.util
import io
import json
import os
import shutil
import subprocess
import tempfile
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

HERE = os.path.dirname(os.path.abspath(__file__))
_spec = importlib.util.spec_from_file_location("smoke", os.path.join(os.path.dirname(HERE), "smoke.py"))
smoke = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(smoke)

DER = bytes(range(64))
PEM = "-----BEGIN CERTIFICATE-----\n" + base64.encodebytes(DER).decode() + "-----END CERTIFICATE-----\n"
FP = smoke.fingerprint(DER)
CSP = "default-src 'none'; script-src 'self'"


def resp(status=200, headers=None, body=b""):
    return smoke.Response(status, list((headers or {}).items()), body)


def page(kind="secure", **over):
    headers = {"Content-Type": "text/html; charset=utf-8", "Content-Security-Policy": CSP,
               "X-Frame-Options": "DENY"}
    headers.update(over)
    body = (f'<meta name="rikuri-page" content="{kind}">'
            '<script type="module" src="/assets/index-a1.js"></script>'
            '<link rel="stylesheet" href="/assets/index-b2.css">').encode()
    return resp(200, {k: v for k, v in headers.items() if v is not None}, body)


def status_body(pid=7, version="0.1.0", components=("os", "bitcoind", "lnd", "tor"), overall="unknown"):
    return json.dumps({"overall": overall, "control_plane": {"version": version, "pid": pid},
                       "components": {c: {"state": "unknown"} for c in components}}).encode()


def setup_body(fp=FP, names=("localhost", "n.local"), claimed=False, claim="armed"):
    return json.dumps({"claimed": claimed, "claim": claim, "ca_fingerprint_sha256": fp,
                       "names": list(names)}).encode()


class Checks(unittest.TestCase):
    def test_fingerprint_is_the_nodes_form(self):
        self.assertEqual(len(FP), 95)
        self.assertEqual(FP, FP.upper())
        self.assertEqual(FP.count(":"), 31)

    def test_ca(self):
        ok = resp(200, {"Content-Type": "application/x-x509-ca-cert"}, PEM.encode())
        self.assertIsNone(smoke.check_ca(ok))
        self.assertEqual(smoke.pem_to_der(PEM), DER)
        self.assertIn("status", smoke.check_ca(resp(404, {"Content-Type": "application/x-x509-ca-cert"}, PEM.encode())))
        self.assertIn("content-type", smoke.check_ca(resp(200, {"Content-Type": "text/plain"}, PEM.encode())))
        self.assertIn("PEM", smoke.check_ca(resp(200, {"Content-Type": "application/x-x509-ca-cert"}, b"<html>")))
        self.assertIsNone(smoke.pem_to_der(PEM + PEM))

    def test_page(self):
        self.assertIsNone(smoke.check_page(page("secure"), "secure"))
        self.assertIsNone(smoke.check_page(page("certificate"), "certificate"))
        self.assertIn("marker", smoke.check_page(page("certificate"), "secure"))
        self.assertIn("status", smoke.check_page(resp(404), "secure"))
        self.assertIn("content-type", smoke.check_page(page(**{"Content-Type": "application/json"}), "secure"))
        self.assertIn("content-security-policy", smoke.check_page(page(**{"Content-Security-Policy": None}), "secure"))
        self.assertIn("content-security-policy",
                      smoke.check_page(page(**{"Content-Security-Policy": "default-src *"}), "secure"))
        self.assertIn("x-frame-options", smoke.check_page(page(**{"X-Frame-Options": None}), "secure"))

    def test_assets(self):
        assets = smoke.page_assets(page())
        self.assertEqual(assets, ["/assets/index-a1.js", "/assets/index-b2.css"])
        self.assertIsNone(smoke.check_loads_script(assets))
        self.assertIn("no built script", smoke.check_loads_script(["/assets/index-b2.css"]))
        self.assertIn("no built script", smoke.check_loads_script([]))
        js = {"Content-Type": "text/javascript; charset=utf-8"}
        self.assertIsNone(smoke.check_asset(resp(200, js, b"x"), "/assets/a.js"))
        self.assertIn("status", smoke.check_asset(resp(404, js, b"x"), "/assets/a.js"))
        self.assertIn("empty", smoke.check_asset(resp(200, js), "/assets/a.js"))

    def test_asset_type_matches_its_name(self):
        # Verifier I1 (PR #202 r1): an HTML fallback where a script or style
        # sheet belongs passed. Each file must come with its own type (the
        # daemon's build.rs content_type) and never be a page.
        ok = {"/assets/a.js": ("text/javascript; charset=utf-8", b"export{}"),
              "/assets/a.css": ("text/css; charset=utf-8", b"a{}"),
              "/assets/f.woff2": ("font/woff2", b"wOF2"),
              "/favicon.svg": ("image/svg+xml", b'<svg xmlns="http://www.w3.org/2000/svg"></svg>'),
              "/licenses.txt": ("text/plain; charset=utf-8", b"MIT")}
        for path, (ctype, body) in ok.items():
            self.assertIsNone(smoke.check_asset(resp(200, {"Content-Type": ctype}, body), path), path)
        html = b'<!doctype html><meta name="rikuri-page" content="secure">'
        for path in ok:
            fallback = resp(200, {"Content-Type": "text/html; charset=utf-8"}, html)
            self.assertIn("content-type", smoke.check_asset(fallback, path), path)
        # The right type over a page's body is still a page.
        for path in ("/assets/a.js", "/assets/a.css", "/licenses.txt"):
            ctype = ok[path][0]
            self.assertIn("HTML", smoke.check_asset(resp(200, {"Content-Type": ctype}, b"  <HTML><body>"), path), path)
        self.assertIn("HTML", smoke.check_asset(resp(200, {"Content-Type": "text/javascript; charset=utf-8"},
                                                      b"\n<!DOCTYPE html>"), "/assets/a.js"))
        self.assertIn("content-type", smoke.check_asset(resp(200, {"Content-Type": "text/css; charset=utf-8"}, b"x"),
                                                        "/assets/a.js"))
        self.assertIn("content-type", smoke.check_asset(resp(200, {}, b"x"), "/assets/a.js"))
        self.assertIn("svg", smoke.check_asset(resp(200, {"Content-Type": "image/svg+xml"}, b"x"), "/favicon.svg"))
        self.assertIn("no known type",
                      smoke.check_asset(resp(200, {"Content-Type": "text/html"}, b"x"), "/assets/a.map"))

    def test_redirect(self):
        self.assertIsNone(smoke.check_redirect(resp(308, {"Location": "https://localhost:8443/api/status"}), 8443))
        self.assertIn("redirect", smoke.check_redirect(resp(200), 8443))
        self.assertIn("https", smoke.check_redirect(resp(308, {"Location": "http://localhost/api/status"}), 8443))

    def test_redirect_names_the_bound_https_port(self):
        # A daemon told to bind port 0 once redirected to ":0" (port-zero record).
        loc = {"Location": "https://localhost:0/api/status"}
        self.assertIn("want 'https://localhost:42147/api/status'", smoke.check_redirect(resp(308, loc), 42147))
        for wrong in ("https://localhost:8443/api/status", "https://localhost/api/status",
                      "https://localhost:42147/", "https://evil.example:42147/api/status",
                      "https://localhost:421470/api/status", "https://localhost:42147/api/status/x"):
            with self.subTest(location=wrong):
                self.assertIsNotNone(smoke.check_redirect(resp(308, {"Location": wrong}), 42147))
        # 443 is named by no port, as a browser writes it.
        self.assertIsNone(smoke.check_redirect(resp(308, {"Location": "https://localhost/api/status"}), 443))
        self.assertIsNotNone(smoke.check_redirect(resp(308, {"Location": "https://localhost:443/api/status"}), 443))

    def test_setup(self):
        self.assertIsNone(smoke.check_setup(resp(200, body=setup_body()), FP))
        self.assertIn("reports CA", smoke.check_setup(resp(200, body=setup_body(fp="AA")), FP))
        self.assertIn("lack", smoke.check_setup(resp(200, body=setup_body(names=["n.local"])), FP))
        self.assertIn("claimed", smoke.check_setup(resp(200, body=setup_body(claimed="no")), FP))
        self.assertIn("status", smoke.check_setup(resp(500, body=setup_body()), FP))
        self.assertIn("JSON", smoke.check_setup(resp(200, body=b"[]"), FP))

    def test_setup_names_is_a_list_of_names(self):
        # Verifier I1 (PR #202 r1): "names": "localhost" passed by substring.
        for names in ("localhost", "localhost n.local", {"localhost": 1}, ["localhost", 3], [], None):
            body = json.dumps({"claimed": False, "claim": "armed", "ca_fingerprint_sha256": FP,
                               "names": names}).encode()
            self.assertIn("names", smoke.check_setup(resp(200, body=body), FP), repr(names))
        body = json.dumps({"claimed": False, "claim": "armed", "ca_fingerprint_sha256": FP}).encode()
        self.assertIn("names", smoke.check_setup(resp(200, body=body), FP))

    def test_status(self):
        self.assertIsNone(smoke.check_status(resp(200, body=status_body()), 7))
        self.assertIsNone(smoke.check_status(resp(200, body=status_body()), None))
        self.assertIn("pid", smoke.check_status(resp(200, body=status_body(pid=8)), 7))
        self.assertIn("version", smoke.check_status(resp(200, body=status_body(version="")), 7))
        self.assertIn("components", smoke.check_status(resp(200, body=status_body(components=("os",))), 7))
        self.assertIn("overall", smoke.check_status(resp(200, body=status_body(overall="fine")), 7))
        self.assertIn("status", smoke.check_status(resp(401, body=status_body()), 7))
        self.assertIn("JSON", smoke.check_status(resp(200, body=b"nope"), 7))

    def test_refused(self):
        self.assertIsNone(smoke.check_refused(resp(401, body=b'{"error":"sign in"}'), 401))
        self.assertIn("status", smoke.check_refused(resp(200, body=b'{"error":"x"}'), 401))
        self.assertIn("error body", smoke.check_refused(resp(401, body=b"{}"), 401))


class SharedDefinition(unittest.TestCase):
    """B1: what to probe comes from the file the node's run embeds."""

    def test_the_probe_lists_are_the_shared_files(self):
        with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..",
                               "control-plane", "crates", "rikuri-control", "src", "smoke.json"),
                  encoding="utf-8") as f:
            shared = json.load(f)
        self.assertEqual(smoke.COMPONENTS, shared["components"])
        self.assertEqual(smoke.SECURE_ROUTES, shared["secure_routes"])
        self.assertEqual(smoke.FIXED_FILES, shared["fixed_files"])
        self.assertEqual(smoke.ASSET_TYPES, shared["asset_types"])
        self.assertEqual(smoke.CSP_START, shared["csp_start"])
        self.assertEqual(smoke.HOST, shared["host"])
        self.assertEqual(smoke.CA_CERT, shared["ca_cert_file"])

    def test_the_shared_file_still_says_what_ci_probed_before(self):
        # The values the script held before B1, so moving them changed nothing.
        self.assertEqual(smoke.COMPONENTS, ["bitcoind", "lnd", "os", "tor"])
        # W1/W2 (2026-12-18): /add-node and /household are refused as not offered, no longer probed.
        self.assertEqual(smoke.SECURE_ROUTES, ["/setup", "/claim", "/signin", "/home", "/name"])
        self.assertEqual(smoke.FIXED_FILES, ["/favicon.svg", "/licenses.txt"])
        self.assertEqual(smoke.CSP_START, "default-src 'none';")
        self.assertEqual(smoke.HOST, "localhost")
        self.assertEqual(smoke.CA_CERT, "ca.crt.der")
        self.assertEqual(sorted(smoke.ASSET_TYPES), ["css", "js", "svg", "txt", "woff2"])


class Summary(unittest.TestCase):
    def run_summary(self, results):
        out = io.StringIO()
        return smoke.summary(results, out), out.getvalue()

    def test_all_pass(self):
        code, text = self.run_summary([("a", None), ("b", None)])
        self.assertEqual(code, 0)
        self.assertIn("smoke: RESULT PASS 2/2 checks", text)

    def test_one_fail(self):
        code, text = self.run_summary([("a", None), ("b", "broken")])
        self.assertEqual(code, 1)
        self.assertIn("smoke: RESULT FAIL 1/2 checks failed: b", text)

    def test_nothing_ran(self):
        code, text = self.run_summary([])
        self.assertEqual(code, 1)
        self.assertIn("RESULT FAIL no check ran", text)


# The daemon's own lines (main.rs, tracing's format), from a real run with both
# listeners on port 0 (docs/build-records/evidence/2026-12-08-smoke-port-zero).
LOG = """\
2026-12-08T19:49:24.591266Z  INFO rikuri_control_plane: claim code armed and not shown: press Enter
2026-12-08T19:49:24.591351Z  INFO rikuri_control_plane: HTTPS listener: the API bound=127.0.0.1:42147 version="0.1.0"
2026-12-08T19:49:24.591400Z  INFO rikuri_control_plane: plain listener: the CA certificate and a redirect, \
nothing else bound=127.0.0.1:39065
"""


class Bound(unittest.TestCase):
    def test_reads_both_bound_addresses_from_the_log(self):
        self.assertEqual(smoke.bound_addresses(LOG), ("127.0.0.1:42147", "127.0.0.1:39065"))

    def test_an_address_not_yet_logged_is_none(self):
        lines = LOG.splitlines()
        self.assertEqual(smoke.bound_addresses(lines[0]), (None, None))
        self.assertEqual(smoke.bound_addresses("\n".join(lines[:2])), ("127.0.0.1:42147", None))
        self.assertEqual(smoke.bound_addresses(lines[2]), (None, "127.0.0.1:39065"))
        # The configured address is no bound one.
        self.assertEqual(smoke.bound_addresses("RIKURI_LISTEN=127.0.0.1:0 bound later"), (None, None))

    def test_the_first_line_of_each_counts(self):
        again = LOG + LOG.replace("42147", "1").replace("39065", "2")
        self.assertEqual(smoke.bound_addresses(again), ("127.0.0.1:42147", "127.0.0.1:39065"))

    def script(self, body):
        d = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, d, True)
        path = os.path.join(d, "daemon")
        with open(path, "w") as f:
            f.write("#!/bin/sh\n" + body)
        os.chmod(path, 0o755)
        return d, path

    def test_a_daemon_that_never_says_where_it_listens_fails_in_time(self):
        d, path = self.script("exec sleep 30\n")
        log = os.path.join(d, "log")
        open(log, "w").close()
        proc = subprocess.Popen([path])
        self.addCleanup(proc.wait)
        self.addCleanup(proc.kill)
        with open(log, "w") as f:
            f.write(LOG.splitlines()[1] + "\n")
        https, plain, problem = smoke.wait_bound(log, proc, 0.5)
        self.assertEqual((https, plain), (None, None))
        self.assertIn("no bound plain address within 0.5 s", problem)

    def test_the_daemon_is_started_on_port_zero_at_info(self):
        d, path = self.script('echo "$RIKURI_LISTEN $RIKURI_HTTP_LISTEN $RUST_LOG" > "$SMOKE_TEST_ENV"\n')
        seen = os.path.join(d, "env")
        os.environ["SMOKE_TEST_ENV"] = seen
        self.addCleanup(os.environ.pop, "SMOKE_TEST_ENV")
        results = dict(smoke.run_started(path, io.StringIO()))
        self.assertIn("exited with 0", results["the daemon starts and listens"])
        with open(seen) as f:
            self.assertEqual(f.read(), "127.0.0.1:0 127.0.0.1:0 info\n")


class Runs(unittest.TestCase):
    def test_a_daemon_that_never_listens_fails(self):
        out = io.StringIO()
        results = smoke.run_started("/bin/false", out)
        self.assertEqual(smoke.summary(results, io.StringIO()), 1)
        names = dict(results)
        self.assertIn("exited with 1", names["the daemon starts and listens"])
        self.assertIn("exit 1", names["the daemon stops cleanly on SIGTERM"])
        self.assertIn("the daemon's log", out.getvalue())

    def serve(self, handler_body, content_type="text/html"):
        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                self.send_response(200)
                self.send_header("Content-Type", content_type)
                self.end_headers()
                self.wfile.write(handler_body)

            def log_message(self, *args):
                pass

        server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        return f"127.0.0.1:{server.server_address[1]}"

    def test_a_plain_listener_without_a_ca_ends_the_run(self):
        addr = self.serve(b"<html>not a node</html>")
        results = smoke.probe("127.0.0.1:1", addr, out=io.StringIO())
        self.assertEqual([n for n, p in results if p],
                         [f"plain {addr} /ca.crt serves one PEM CA certificate", "HTTPS probes"])

    def test_a_ca_not_the_state_folders_fails(self):
        addr = self.serve(PEM.encode(), "application/x-x509-ca-cert")
        with tempfile.TemporaryDirectory() as state:
            with open(os.path.join(state, smoke.CA_CERT), "wb") as f:
                f.write(b"another CA")
            results = dict(smoke.probe("127.0.0.1:1", addr, state_dir=state, out=io.StringIO()))
        self.assertIn("served " + FP, results["the served CA is the state folder's"])
        # DER is no certificate, so nothing goes on to trust it.
        self.assertIn("refused", results["the served CA loads as a trust anchor"])
        with tempfile.TemporaryDirectory() as state:
            with open(os.path.join(state, smoke.CA_CERT), "wb") as f:
                f.write(DER)
            results = dict(smoke.probe("127.0.0.1:1", addr, state_dir=state, out=io.StringIO()))
        self.assertIsNone(results["the served CA is the state folder's"])
        with tempfile.TemporaryDirectory() as state:
            results = dict(smoke.probe("127.0.0.1:1", addr, state_dir=state, out=io.StringIO()))
        self.assertIn("unreadable", results["the served CA is the state folder's"])

    def test_the_redirect_is_judged_against_the_https_port(self):
        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                if self.path == "/ca.crt":
                    self.send_response(200)
                    self.send_header("Content-Type", "application/x-x509-ca-cert")
                    self.end_headers()
                    self.wfile.write(PEM.encode())
                elif self.path == "/api/status":
                    self.send_response(308)
                    self.send_header("Location", "https://localhost:1/api/status")
                    self.end_headers()
                else:
                    self.send_response(404)
                    self.end_headers()

            def log_message(self, *args):
                pass

        server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        addr = f"127.0.0.1:{server.server_address[1]}"
        name = "plain /api/status is not served in the clear (redirect to HTTPS)"
        self.assertIsNone(dict(smoke.probe("127.0.0.1:1", addr, out=io.StringIO()))[name])
        self.assertIn("want 'https://localhost:2/api/status'",
                      dict(smoke.probe("127.0.0.1:2", addr, out=io.StringIO()))[name])

    def test_nothing_listening_is_a_failed_check(self):
        results = smoke.probe("127.0.0.1:1", "127.0.0.1:1", out=io.StringIO())
        self.assertEqual([n for n, p in results if p], ["the probes reach the daemon"])

    def test_arguments(self):
        for argv in (["--start", "x", "--https", "127.0.0.1:1"], ["--https", "127.0.0.1:1"], []):
            with self.subTest(argv=argv), contextlib.redirect_stderr(io.StringIO()):
                with self.assertRaises(SystemExit) as cm:
                    smoke.main(argv)
                self.assertEqual(cm.exception.code, 2)


if __name__ == "__main__":
    unittest.main()
