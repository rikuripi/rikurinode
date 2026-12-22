"""Tests for image/rootfs/usr/lib/greenboot/check/required.d/50-rikuri-control-plane.

greenboot runs the check at every boot as a required check. It passes when
the control plane answers `GET /api/setup` over HTTPS on loopback, verified
against the node's own CA, within a bounded wait. A failure counts toward the
rollback: an image can repair a control plane that an update broke.
Record: docs/build-records/2026-11-06-5c1-control-plane-on-node.md
"""
from __future__ import annotations

import importlib.machinery
import importlib.util
import io
import json
import os
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
CHECK = os.path.join(HERE, os.pardir, "rootfs", "usr", "lib", "greenboot", "check", "required.d",
                     "50-rikuri-control-plane")


def load():
    loader = importlib.machinery.SourceFileLoader("greenboot_control_plane", CHECK)
    spec = importlib.util.spec_from_loader(loader.name, loader)
    module = importlib.util.module_from_spec(spec)
    loader.exec_module(module)
    return module


m = load()

SETUP = json.dumps({"claimed": False, "claim": "armed", "ca_fingerprint_sha256": "AA:BB",
                    "names": ["localhost"]}).encode()


def response(status=200, body=SETUP, reason="OK"):
    return (b"HTTP/1.1 %d %s\r\ncontent-type: application/json\r\ncontent-length: %d\r\n\r\n"
            % (status, reason.encode(), len(body))) + body


class Shipped(unittest.TestCase):
    def test_it_is_executable_python_in_isolated_mode(self):
        self.assertTrue(os.stat(CHECK).st_mode & 0o111)
        with open(CHECK, encoding="ascii") as f:
            self.assertEqual(f.readline(), "#!/usr/bin/python3 -I\n")

    def test_it_asks_the_node_itself_with_the_nodes_own_ca(self):
        self.assertEqual(m.ADDRESS, ("127.0.0.1", 443))
        self.assertEqual(m.SERVER_NAME, "localhost")
        self.assertEqual(m.CA, "/var/lib/rikuri/control-plane/ca.crt.der")
        self.assertEqual(m.REQUEST, b"GET /api/setup HTTP/1.1\r\nHost: localhost\r\n"
                                    b"Connection: close\r\n\r\n")

    def test_the_wait_is_bounded(self):
        self.assertGreater(m.WAIT_S, 0)
        self.assertLessEqual(m.WAIT_S, 180)


class Verdict(unittest.TestCase):
    def test_a_setup_report_passes(self):
        self.assertEqual(m.verdict(response()), (True, None))
        claimed = json.dumps({"claimed": True, "claim": "done"}).encode()
        self.assertEqual(m.verdict(response(body=claimed)), (True, None))

    def test_anything_else_fails_with_what_was_seen(self):
        for why, raw in (("a refusal", response(421, b'{"error":"x"}', "Misdirected Request")),
                         ("a server error", response(500, b"", "Internal Server Error")),
                         ("a report, but refused", response(421, SETUP, "Misdirected Request")),
                         ("a report, but redirected", response(302, SETUP, "Found")),
                         ("a report, but not found", response(404, SETUP, "Not Found")),
                         ("not JSON", response(body=b"<html>")),
                         ("JSON without claimed", response(body=b'{"claim":"armed"}')),
                         ("claimed not a boolean", response(body=b'{"claimed":"no"}')),
                         ("a list", response(body=b"[]")),
                         ("not HTTP", b"SSH-2.0-OpenSSH\r\n"),
                         ("nothing", b"")):
            with self.subTest(why=why):
                ok, reason = m.verdict(raw)
                self.assertFalse(ok)
                self.assertIn("journalctl -b -u rikuri-control-plane", reason)

    def test_the_reason_names_the_status(self):
        ok, reason = m.verdict(response(500, b"", "Internal Server Error"))
        self.assertIn("500", reason)


class Main(unittest.TestCase):
    def run_main(self, attempts):
        """main() with a clock that advances by each sleep, and attempts given in order."""
        now = [0.0]
        tries = []

        def attempt():
            tries.append(now[0])
            item = attempts[min(len(tries), len(attempts)) - 1]
            if isinstance(item, Exception):
                raise item
            return item

        def no_plain_port():
            raise ConnectionRefusedError(111, "refused")

        # Repair 1 (#186 H8): the check may now ask the plain port; these
        # cases never reach the host's.
        out = io.StringIO()
        code = m.main(attempt=attempt, sleep=lambda s: now.__setitem__(0, now[0] + s),
                      clock=lambda: now[0], out=out, ask_lost=no_plain_port, ca_incomplete=lambda: True)
        return code, out.getvalue(), tries

    def test_an_answer_passes_quietly(self):
        code, out, tries = self.run_main([response()])
        self.assertEqual((code, out, len(tries)), (0, "", 1))

    def test_it_waits_for_a_control_plane_still_starting(self):
        code, out, tries = self.run_main([ConnectionRefusedError(111, "refused"),
                                          FileNotFoundError(2, "no CA yet"), response()])
        self.assertEqual((code, out, len(tries)), (0, "", 3))

    def test_it_gives_up_after_the_wait_and_says_why(self):
        code, out, tries = self.run_main([ConnectionRefusedError(111, "refused")])
        self.assertEqual(code, 1)
        self.assertGreaterEqual(tries[-1], m.WAIT_S - m.INTERVAL_S)
        self.assertLessEqual(tries[-1], m.WAIT_S)
        self.assertIn("refused", out)
        self.assertIn("journalctl -b -u rikuri-control-plane", out)

    def test_a_wrong_answer_is_retried_then_reported(self):
        code, out, _ = self.run_main([response(500, b"", "Internal Server Error")])
        self.assertEqual(code, 1)
        self.assertIn("500", out)

    def test_a_certificate_the_ca_did_not_sign_fails(self):
        import ssl
        code, out, _ = self.run_main([ssl.SSLCertVerificationError(1, "certificate verify failed")])
        self.assertEqual(code, 1)
        self.assertIn("certificate verify failed", out)


def lost(status=503, header=b"x-rikuri-identity: lost\r\n"):
    body = b"This node's certificate was lost."
    return (b"HTTP/1.1 %d Service Unavailable\r\n%scontent-length: %d\r\n\r\n"
            % (status, header, len(body))) + body


class LostIdentity(unittest.TestCase):
    """#186 H8: a node whose CA is lost serves no HTTPS and says so on port 80.
    Rollback cannot bring the CA back, and an older image would make a new one
    silently, so the check passes and says why.
    Record: docs/build-records/2026-12-04-ca-never-silently.md"""

    def run_main(self, attempts, asked, incomplete=True):
        now = [0.0]
        tries, asks = [], []

        def attempt():
            tries.append(now[0])
            item = attempts[min(len(tries), len(attempts)) - 1]
            if isinstance(item, Exception):
                raise item
            return item

        def ask_lost():
            asks.append(now[0])
            item = asked[min(len(asks), len(asked)) - 1]
            if isinstance(item, Exception):
                raise item
            return item

        out = io.StringIO()
        code = m.main(attempt=attempt, sleep=lambda s: now.__setitem__(0, now[0] + s),
                      clock=lambda: now[0], out=out, ask_lost=ask_lost, ca_incomplete=lambda: incomplete)
        return code, out.getvalue(), tries, asks

    def test_it_asks_the_plain_port_on_loopback(self):
        self.assertEqual(m.PLAIN_ADDRESS, ("127.0.0.1", 80))
        self.assertEqual(m.LOST_HEADER, "x-rikuri-identity")
        self.assertEqual(m.CA_KEY, "/var/lib/rikuri/control-plane/ca.key.der")

    # Repair 1 (verifier I1): the key lost and the certificate kept, the case
    # H8 names: HTTPS is refused, not the CA file.
    def test_a_lost_key_with_the_certificate_kept_passes(self):
        code, out, _, asks = self.run_main([ConnectionRefusedError(111, "refused")], [lost()])
        self.assertEqual((code, len(asks)), (0, 1))
        self.assertIn("identity", out)

    def test_the_lost_answer_with_the_whole_ca_on_disk_fails(self):
        code, out, _, asks = self.run_main([ConnectionRefusedError(111, "refused")], [lost()],
                                           incomplete=False)
        self.assertEqual((code, asks), (1, []))
        self.assertIn("journalctl -b -u rikuri-control-plane", out)

    def test_ca_incomplete_reads_both_files(self):
        import tempfile
        with tempfile.TemporaryDirectory() as d:
            cert, key = os.path.join(d, "ca.crt.der"), os.path.join(d, "ca.key.der")
            saved = (m.CA, m.CA_KEY)
            try:
                m.CA, m.CA_KEY = cert, key
                self.assertTrue(m.ca_incomplete())
                open(cert, "wb").close()
                self.assertTrue(m.ca_incomplete(), "the key missing")
                open(key, "wb").close()
                self.assertFalse(m.ca_incomplete())
                os.remove(cert)
                self.assertTrue(m.ca_incomplete(), "the certificate missing")
            finally:
                m.CA, m.CA_KEY = saved

    # Repair 1 (verifier I4, nit 3): only an HTTP status line counts.
    def test_only_an_http_answer_is_the_lost_answer(self):
        self.assertTrue(m.lost_verdict(lost()))
        self.assertFalse(m.lost_verdict(lost().replace(b"HTTP/1.1", b"XTTP/1.1", 1)))
        self.assertFalse(m.lost_verdict(b"503\r\nx-rikuri-identity: lost\r\n\r\n"))
        self.assertFalse(m.lost_verdict(b"HTTP/1.1\r\nx-rikuri-identity: lost\r\n\r\n"))
        self.assertFalse(m.lost_verdict(b""))

    def test_a_lost_identity_passes_and_says_where_the_owner_acts(self):
        code, out, _, asks = self.run_main([FileNotFoundError(2, "no CA")], [lost()])
        self.assertEqual((code, len(asks)), (0, 1))
        self.assertIn("identity", out)
        self.assertIn("the node's screen", out)
        self.assertNotIn("Ctrl+Alt", out)   # owner directive 11: the monitor shows it by itself

    def test_the_header_is_read_in_any_case(self):
        code, _, _, _ = self.run_main([FileNotFoundError(2, "no CA")],
                                      [lost(header=b"X-Rikuri-Identity: lost\r\n")])
        self.assertEqual(code, 0)

    def test_a_503_without_the_mark_is_not_a_lost_identity(self):
        for answer in [lost(header=b""), lost(status=200), lost(header=b"x-rikuri-identity: fine\r\n"),
                       response(308, b"", "Permanent Redirect")]:
            code, out, _, _ = self.run_main([FileNotFoundError(2, "no CA")], [answer])
            self.assertEqual(code, 1, answer)
            self.assertIn("journalctl -b -u rikuri-control-plane", out)

    def test_no_answer_on_the_plain_port_keeps_waiting_then_fails(self):
        code, _, tries, _ = self.run_main([FileNotFoundError(2, "no CA")],
                                          [ConnectionRefusedError(111, "refused")])
        self.assertEqual(code, 1)
        self.assertGreater(len(tries), 1)

    def test_a_ca_made_meanwhile_is_checked_as_usual(self):
        code, out, tries, _ = self.run_main([FileNotFoundError(2, "no CA yet"), response()],
                                            [response(308, b"", "Permanent Redirect")])
        self.assertEqual((code, out, len(tries)), (0, "", 2))

    def test_a_wrong_answer_on_https_never_asks_the_plain_port(self):
        _, _, _, asks = self.run_main([response(500, b"", "Internal Server Error")], [lost()])
        self.assertEqual(asks, [])


def key_lost(status=503, header=b"x-rikuri-node-key: lost\r\n"):
    body = b"This node's household key was lost or damaged."
    return (b"HTTP/1.1 %d Service Unavailable\r\n%scontent-length: %d\r\n\r\n"
            % (status, header, len(body))) + body


# A file shaped as ring writes a P-384 PKCS#8 key, with zero bytes where the
# private and public values go (no real key is ever committed).
SHAPED_KEY = (bytes.fromhex(m.NODE_KEY_HEAD) + bytes(48) + bytes.fromhex(m.NODE_KEY_MIDDLE)
              + bytes(96))


class LostNodeKey(unittest.TestCase):
    """Household task 3 (task 2's flagged concern 2): a node whose node key is
    lost (a registry exists) or damaged serves no HTTPS and says so on port 80
    with x-rikuri-node-key. No image can bring the key back, so the check
    passes and says why, but only when the state folder shows the problem.
    Record: docs/build-records/2026-12-11-household-t3-join.md"""

    def run_main(self, asked, wrong=True, incomplete=False):
        now = [0.0]
        asks = []

        def attempt():
            raise ConnectionRefusedError(111, "refused")

        def ask_lost():
            asks.append(now[0])
            item = asked[min(len(asks), len(asked)) - 1]
            if isinstance(item, Exception):
                raise item
            return item

        out = io.StringIO()
        code = m.main(attempt=attempt, sleep=lambda s: now.__setitem__(0, now[0] + s),
                      clock=lambda: now[0], out=out, ask_lost=ask_lost, ca_incomplete=lambda: incomplete,
                      node_key_wrong=lambda: wrong)
        return code, out.getvalue(), asks

    def test_it_reads_the_nodes_own_files(self):
        self.assertEqual(m.NODE_KEY, "/var/lib/rikuri/control-plane/node-key.der")
        self.assertEqual(m.REGISTRY, "/var/lib/rikuri/control-plane/household.json")
        self.assertEqual(m.KEY_LOST_HEADER, "x-rikuri-node-key")
        self.assertEqual(len(SHAPED_KEY), 185)

    def test_the_key_shape_is_the_daemons(self):
        # key_lost.rs's constants, which its tests pin to keys ring made.
        path = os.path.join(os.path.dirname(__file__), "..", "..", "control-plane", "crates",
                            "rikuri-control", "src", "key_lost.rs")
        with open(path) as f:
            source = f.read()
        self.assertIn('pub const KEY_HEAD: &str = "%s";' % m.NODE_KEY_HEAD, source)
        self.assertIn('pub const KEY_MIDDLE: &str = "%s";' % m.NODE_KEY_MIDDLE, source)
        self.assertIn("pub const KEY_LEN: usize = %d;" % len(SHAPED_KEY), source)

    def test_a_lost_node_key_passes_and_says_where_to_look(self):
        code, out, asks = self.run_main([key_lost()])
        self.assertEqual((code, len(asks)), (0, 1))
        self.assertIn("node key", out)
        self.assertIn("the node's screen", out)
        self.assertNotIn("Ctrl+Alt", out)   # owner directive 11: the monitor shows it by itself

    def test_the_answer_with_a_whole_key_on_disk_fails(self):
        code, out, asks = self.run_main([key_lost()], wrong=False)
        self.assertEqual((code, asks), (1, []))
        self.assertIn("journalctl -b -u rikuri-control-plane", out)

    def test_each_answer_counts_only_for_its_own_problem(self):
        # The identity's answer is no lost node key, and the node key's no lost identity.
        code, _, _ = self.run_main([lost()])
        self.assertEqual(code, 1)
        code, _, _ = self.run_main([key_lost()], wrong=False, incomplete=True)
        self.assertEqual(code, 1)

    def test_a_503_without_the_mark_is_not_a_lost_node_key(self):
        for answer in [key_lost(header=b""), key_lost(status=200),
                       key_lost(header=b"x-rikuri-node-key: fine\r\n"),
                       key_lost().replace(b"HTTP/1.1", b"XTTP/1.1", 1)]:
            code, out, _ = self.run_main([answer])
            self.assertEqual(code, 1, answer)
            self.assertIn("journalctl -b -u rikuri-control-plane", out)

    def test_the_header_is_read_in_any_case(self):
        code, _, _ = self.run_main([key_lost(header=b"X-Rikuri-Node-Key: lost\r\n")])
        self.assertEqual(code, 0)

    def test_node_key_wrong_reads_the_key_and_the_registry(self):
        import tempfile
        with tempfile.TemporaryDirectory() as d:
            key, registry = os.path.join(d, "node-key.der"), os.path.join(d, "household.json")
            saved = (m.NODE_KEY, m.REGISTRY)
            try:
                m.NODE_KEY, m.REGISTRY = key, registry

                def write(path, data):
                    with open(path, "wb") as f:
                        f.write(data)

                self.assertFalse(m.node_key_wrong(), "no key and no registry: the boot makes one")
                write(registry, b"{}")
                self.assertTrue(m.node_key_wrong(), "lost: a registry and no key")
                write(key, SHAPED_KEY)
                self.assertFalse(m.node_key_wrong(), "a key of the right shape")
                os.remove(registry)
                self.assertFalse(m.node_key_wrong())
                # The owner's answer 2a (2026-12-11, taken as recommended): with
                # no registry the daemon makes a new key for a damaged one, so a
                # damaged key is wrong only beside a registry. This loop asked
                # for wrong without one before.
                for damaged in [b"", b"not a key", SHAPED_KEY[:-1], SHAPED_KEY + b"\0",
                                b"\0" + SHAPED_KEY[1:], SHAPED_KEY[:83] + b"\0" + SHAPED_KEY[84:]]:
                    write(key, damaged)
                    self.assertFalse(m.node_key_wrong(), damaged)
                    write(registry, b"{}")
                    self.assertTrue(m.node_key_wrong(), damaged)
                    os.remove(registry)
            finally:
                m.NODE_KEY, m.REGISTRY = saved


class NoNodeKeyCase(unittest.TestCase):
    """Rework task W3 (household-https-plan.md §11 R9; §11.11 question 17 (a),
    owner 2026-12-18): the daemon has no node key, so no image may pass a boot
    on the lost-key answer, whatever the state folder holds. With the CA whole
    the plain port is never asked, and the boot fails as on any wrong answer.
    Record: docs/build-records/2026-12-22-w3-node-key-out.md"""

    def test_the_node_keys_answer_no_longer_passes(self):
        import tempfile
        answer = (b"HTTP/1.1 503 Service Unavailable\r\nx-rikuri-node-key: lost\r\n"
                  b"content-length: 0\r\n\r\n")
        with tempfile.TemporaryDirectory() as d:
            # The files an earlier build's lost key showed: a registry, no key.
            registry = os.path.join(d, "household.json")
            with open(registry, "wb") as f:
                f.write(b"{}")
            saved = {name: getattr(m, name) for name in ("NODE_KEY", "REGISTRY") if hasattr(m, name)}
            try:
                m.NODE_KEY, m.REGISTRY = os.path.join(d, "node-key.der"), registry
                now, asks = [0.0], []

                def attempt():
                    raise ConnectionRefusedError(111, "refused")

                def ask_lost():
                    asks.append(now[0])
                    return answer

                out = io.StringIO()
                code = m.main(attempt=attempt, sleep=lambda s: now.__setitem__(0, now[0] + s),
                              clock=lambda: now[0], out=out, ask_lost=ask_lost, ca_incomplete=lambda: False)
            finally:
                for name in ("NODE_KEY", "REGISTRY"):
                    if name in saved:
                        setattr(m, name, saved[name])
                    else:
                        delattr(m, name)
        self.assertEqual((code, asks), (1, []))
        self.assertIn("journalctl -b -u rikuri-control-plane", out.getvalue())
        self.assertNotIn("node key", out.getvalue())


if __name__ == "__main__":
    unittest.main()
