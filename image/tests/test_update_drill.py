"""Tests for image/rootfs/usr/libexec/rikuri/update-drill.

The N150's update drill, run from the node's own screen (owner directive 4,
2026-12-11, option A). These tests pin the program's logic: the release
name's check, the fixed case list, the menu's words (any other input does
nothing), the first-boot hold that never fails greenboot's unit, the action
runner that stops and shows the first failure, and the report after a boot.
Record: docs/build-records/2026-12-18-n150-update-drill-menu.md
"""
from __future__ import annotations

import importlib.machinery
import importlib.util
import json
import os
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPT = os.path.join(HERE, os.pardir, "rootfs", "usr", "libexec", "rikuri", "update-drill")


def load():
    loader = importlib.machinery.SourceFileLoader("update_drill", SCRIPT)
    spec = importlib.util.spec_from_loader("update_drill", loader)
    module = importlib.util.module_from_spec(spec)
    loader.exec_module(module)
    return module


m = load()
REF = "ghcr.io/rikuripi/rikurinode:"


def walk(lines):
    """Feed the menu each line from the start; the last step's result."""
    state = m.START
    out = None
    for line in lines:
        out = m.step(state, line)
        state = out.state
    return out


class ImageRef(unittest.TestCase):
    def test_a_plain_tag_names_the_projects_image(self):
        self.assertEqual(m.image_ref("2026-12-18.1"), REF + "2026-12-18.1")
        self.assertEqual(m.image_ref("  stage1-b  "), REF + "stage1-b")
        self.assertEqual(m.image_ref("_x"), REF + "_x")

    def test_anything_that_could_leave_the_repository_is_refused(self):
        for typed in ("", " ", "a/b", "a:b", "a@sha256:00", "ghcr.io/evil/x:1", "a b", ".a", "-a",
                      "a\tb", "a\nb", "x" * 129, "é", "a;reboot", "../a", "a*"):
            self.assertIsNone(m.image_ref(typed), typed)

    def test_the_longest_tag_is_128_characters(self):
        self.assertEqual(m.image_ref("x" * 128), REF + "x" * 128)
        self.assertIsNone(m.image_ref("x" * 129))


class Cases(unittest.TestCase):
    def test_the_case_list_is_fixed(self):
        self.assertEqual(sorted(m.CASES), ["BROKEN", "CUT-APPLY", "CUT-BOOT", "FAIL-APPLY"])

    def test_cut_apply_holds_finalize_in_run_with_the_cue_then_reboots(self):
        acts = m.plan("CUT-APPLY", REF + "t1")
        self.assertEqual(acts, [
            ("run", ("bootc", "switch", REF + "t1")),
            ("write", m.FINALIZE_DROPIN, m.FINALIZE_HOLDS),
            ("run", ("systemctl", "daemon-reload")),
            ("run", ("systemctl", "reboot")),
        ])
        self.assertTrue(m.FINALIZE_DROPIN.startswith("/run/systemd/system/ostree-finalize-staged.service.d/"))
        self.assertIn("ExecStop=\n", m.FINALIZE_HOLDS)
        self.assertIn("ExecStop=/usr/libexec/rikuri/update-drill cue-cut\n", m.FINALIZE_HOLDS)
        self.assertIn("ExecStop=/usr/bin/sleep 240\n", m.FINALIZE_HOLDS)
        self.assertTrue(m.FINALIZE_HOLDS.endswith("ExecStop=/usr/bin/ostree admin finalize-staged\n"))

    def test_cut_boot_arms_the_first_boot_hold_then_reboots(self):
        acts = m.plan("CUT-BOOT", REF + "t1")
        self.assertEqual(acts, [
            ("run", ("bootc", "switch", REF + "t1")),
            ("write", m.HOLD_FLAG, ""),
            ("write", m.HOLD_DROPIN, m.GREENBOOT_HOLDS),
            ("run", ("systemctl", "daemon-reload")),
            ("run", ("systemctl", "reboot")),
        ])
        self.assertEqual(m.HOLD_FLAG, "/var/lib/rikuri-drill/hold-first-boot")
        self.assertEqual(m.HOLD_DROPIN,
                         "/etc/systemd/system/greenboot-healthcheck.service.d/10-rikuri-drill-hold.conf")
        self.assertEqual(m.GREENBOOT_HOLDS, "[Service]\nExecStartPre=/usr/libexec/rikuri/update-drill hold\n")

    def test_fail_apply_makes_finalize_fail_then_reboots(self):
        acts = m.plan("FAIL-APPLY", REF + "t1")
        self.assertEqual(acts, [
            ("run", ("bootc", "switch", REF + "t1")),
            ("write", m.FINALIZE_DROPIN, m.FINALIZE_FAILS),
            ("run", ("systemctl", "daemon-reload")),
            ("run", ("systemctl", "reboot")),
        ])
        self.assertEqual(m.FINALIZE_FAILS, "[Service]\nExecStop=\nExecStop=/usr/bin/false\n")

    def test_broken_only_switches_and_reboots(self):
        self.assertEqual(m.plan("BROKEN", REF + "drill-broken-1"), [
            ("run", ("bootc", "switch", REF + "drill-broken-1")),
            ("run", ("systemctl", "reboot")),
        ])

    def test_broken_takes_only_a_drill_broken_image_and_the_others_never_do(self):
        self.assertEqual(m.plan("BROKEN", REF + "t1"), [])
        for case in ("CUT-APPLY", "CUT-BOOT", "FAIL-APPLY"):
            self.assertEqual(m.plan(case, REF + "drill-broken-1"), [], case)

    def test_off_the_list_nothing(self):
        for case in ("", "cut-apply", "REBOOT", "SHELL", "BROKEN "):
            self.assertEqual(m.plan(case, REF + "t1"), [], case)
        self.assertEqual(m.plan("CUT-APPLY", "quay.io/x/y:1"), [])
        self.assertEqual(m.plan("CUT-APPLY", REF + "a/b"), [])
        # Another repository whose name starts with the project's, or another separator.
        for ref in ("ghcr.io/rikuripi/rikurinodeX:t1", "ghcr.io/rikuripi/rikurinode-x:t1",
                    "ghcr.io/rikuripi/rikurinode@t1", "ghcr.io/rikuripi/rikurinodet1"):
            self.assertEqual(m.plan("CUT-APPLY", ref), [], ref)
            ran = []
            self.assertIn("not on the drill's list",
                          m.execute([("run", ("bootc", "switch", ref))], lambda argv: ran.append(argv) or (0, "")))
            self.assertEqual(ran, [])


class Menu(unittest.TestCase):
    def test_the_whole_path_ends_in_the_cases_actions(self):
        out = walk(["CUT-BOOT", "t1", "START"])
        self.assertEqual(out.actions, m.plan("CUT-BOOT", REF + "t1"))
        self.assertEqual(out.state, m.DONE)

    def test_each_step_asks_for_its_own_word(self):
        out = walk(["FAIL-APPLY"])
        self.assertEqual(out.state, ("name", "FAIL-APPLY"))
        self.assertIsNone(out.actions)
        out = walk(["FAIL-APPLY", "t2"])
        self.assertEqual(out.state, ("confirm", "FAIL-APPLY", REF + "t2"))
        self.assertIn(REF + "t2", out.screen)
        self.assertIn("START", out.screen)
        self.assertIsNone(out.actions)

    def test_enter_alone_and_any_other_word_do_nothing(self):
        for state in (m.START, ("name", "CUT-APPLY"), ("confirm", "CUT-APPLY", REF + "t1")):
            for line in ("", "\n", "y", "yes", "start", "Start", "START START", "DRILL", "1", "exit", "Exit"):
                if state == ("name", "CUT-APPLY") and m.image_ref(line):
                    continue
                out = m.step(state, line)
                self.assertEqual(out.state, state, (state, line))
                self.assertIsNone(out.actions, (state, line))

    def test_a_refused_name_says_so_and_stays(self):
        out = walk(["CUT-APPLY", "a/b"])
        self.assertEqual(out.state, ("name", "CUT-APPLY"))
        self.assertIn("not a release name", out.screen)

    def test_broken_with_an_ordinary_name_is_refused_at_the_name(self):
        out = walk(["BROKEN", "t1"])
        self.assertEqual(out.state, ("name", "BROKEN"))
        self.assertIn("drill-broken-", out.screen)
        out = walk(["CUT-APPLY", "drill-broken-1"])
        self.assertEqual(out.state, ("name", "CUT-APPLY"))

    def test_exit_leaves_from_every_step_with_nothing_done(self):
        for lines in (["EXIT"], ["CUT-APPLY", "EXIT"], ["CUT-APPLY", "t1", "EXIT"]):
            out = walk(lines)
            self.assertEqual(out.state, m.LEFT, lines)
            self.assertIsNone(out.actions, lines)

    def test_surrounding_spaces_and_the_newline_are_ignored(self):
        out = walk([" CUT-APPLY\n", "t1\n", "START\n"])
        self.assertEqual(out.actions, m.plan("CUT-APPLY", REF + "t1"))

    def test_after_done_or_left_nothing_more_happens(self):
        for state in (m.DONE, m.LEFT):
            for line in ("START", "EXIT", "CUT-APPLY"):
                out = m.step(state, line)
                self.assertEqual(out, m.Step(state, "", None))


class Runner(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="update-drill-")

    def test_runs_in_order_and_writes_files(self):
        path = os.path.join(self.dir, "a", "b.conf")
        ran = []
        err = m.execute([("run", ("bootc", "switch", REF + "t1")), ("write", path, "x\n"),
                         ("run", ("systemctl", "reboot"))], lambda argv: ran.append(argv) or (0, ""),
                        writes={path: ("x\n",)})
        self.assertIsNone(err)
        self.assertEqual(ran, [("bootc", "switch", REF + "t1"), ("systemctl", "reboot")])
        with open(path, encoding="utf-8") as f:
            self.assertEqual(f.read(), "x\n")

    def test_stops_at_the_first_failure_and_names_it(self):
        ran = []

        def runner(argv):
            ran.append(argv)
            return (1, "Error: no signature exists") if argv[0] == "bootc" else (0, "")
        err = m.execute(m.plan("CUT-APPLY", REF + "t1"), runner)
        self.assertEqual(ran, [("bootc", "switch", REF + "t1")])
        self.assertIn("bootc switch", err)
        self.assertIn("no signature exists", err)

    def test_a_write_that_fails_stops_before_the_reboot(self):
        blocker = os.path.join(self.dir, "file")
        with open(blocker, "w", encoding="utf-8"):
            pass
        ran = []
        target = os.path.join(blocker, "x.conf")
        err = m.execute([("write", target, "x"), ("run", ("systemctl", "reboot"))],
                        lambda argv: ran.append(argv) or (0, ""), writes={target: ("x",)})
        self.assertEqual(ran, [])
        self.assertIn("x.conf", err)

    def test_an_action_off_the_list_is_refused(self):
        ran = []
        err = m.execute([("run", ("sh", "-c", "true"))], lambda argv: ran.append(argv) or (0, ""))
        self.assertEqual(ran, [])
        self.assertIn("not on the drill's list", err)
        err = m.execute([("delete", "/etc/x")], lambda argv: ran.append(argv) or (0, ""))
        self.assertIn("not on the drill's list", err)
        err = m.execute([("write", "/etc/passwd", "x")], lambda argv: ran.append(argv) or (0, ""))
        self.assertIn("not on the drill's list", err)
        # A listed path with text off its list, and an off-list action after good ones: nothing runs.
        err = m.execute([("write", m.FINALIZE_DROPIN, "[Service]\nExecStop=/bin/sh\n")],
                        lambda argv: ran.append(argv) or (0, ""))
        self.assertIn("not on the drill's list", err)
        err = m.execute([("run", ("systemctl", "daemon-reload")), ("run", ("bootc", "switch", "quay.io/x/y:1"))],
                        lambda argv: ran.append(argv) or (0, ""))
        self.assertIn("not on the drill's list", err)
        self.assertEqual(ran, [])

    def test_the_default_list_is_exactly_the_three_files(self):
        self.assertEqual(m.WRITES, {m.FINALIZE_DROPIN: (m.FINALIZE_HOLDS, m.FINALIZE_FAILS),
                                    m.HOLD_FLAG: ("",), m.HOLD_DROPIN: (m.GREENBOOT_HOLDS,)})


class Hold(unittest.TestCase):
    """The first-boot hold runs as greenboot's ExecStartPre: it must never fail."""

    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="update-drill-hold-")
        self.flag = os.path.join(self.dir, "hold-first-boot")
        self.dropin = os.path.join(self.dir, "10-rikuri-drill-hold.conf")
        self.cues = []

    def hold(self, boot, waits=None):
        clock = iter(waits if waits is not None else [0, 10_000])
        return m.hold(self.flag, self.dropin, boot, cue=self.cues.append, now=lambda: next(clock),
                      sleep=lambda s: None, wait_s=600)

    def touch(self, path, text=""):
        with open(path, "w", encoding="utf-8") as f:
            f.write(text)

    def test_no_flag_releases_at_once(self):
        self.assertEqual(self.hold("b1"), "no hold")
        self.assertEqual(self.cues, [])

    def test_the_held_boot_cues_records_itself_and_gives_up_after_the_wait(self):
        self.touch(self.flag)
        self.touch(self.dropin)
        self.assertEqual(self.hold("b1", waits=[0, 100, 599, 600]), "gave up")
        self.assertTrue(any("PULL THE POWER" in c for c in self.cues))
        self.assertTrue(any("did not happen" in c for c in self.cues))
        self.assertFalse(os.path.exists(self.flag))
        self.assertFalse(os.path.exists(self.dropin))

    def test_the_held_boot_stops_waiting_when_the_flag_goes(self):
        self.touch(self.flag)
        self.touch(self.dropin)
        clock = iter([0, 1, 2, 3])

        def sleep(_):
            if os.path.exists(self.flag):
                os.unlink(self.flag)
        out = m.hold(self.flag, self.dropin, "b1", cue=self.cues.append, now=lambda: next(clock),
                     sleep=sleep, wait_s=600)
        self.assertEqual(out, "released")
        self.assertFalse(os.path.exists(self.dropin))

    def test_the_boot_after_the_cut_releases_and_says_power_came_back(self):
        self.touch(self.flag, "b1\n")
        self.touch(self.dropin)
        self.assertEqual(self.hold("b2"), "power came back")
        self.assertFalse(os.path.exists(self.flag))
        self.assertFalse(os.path.exists(self.dropin))
        self.assertTrue(any("power came back" in c for c in self.cues))

    def test_the_held_boot_writes_its_id_into_the_flag_before_cueing(self):
        self.touch(self.flag)
        seen = []
        clock = iter([0, 10_000])

        def cue(_):
            if os.path.exists(self.flag):
                with open(self.flag, encoding="utf-8") as f:
                    seen.append(f.read())
        m.hold(self.flag, self.dropin, "b1", now=lambda: next(clock), sleep=lambda s: None, wait_s=600, cue=cue)
        self.assertEqual(seen[0], "b1\n")

    def test_main_hold_exits_0_whatever_goes_wrong(self):
        def boom(*a, **k):
            raise OSError("disk gone")
        self.assertEqual(m.hold_main(hold=boom, log=lambda s: None), 0)


class Report(unittest.TestCase):
    STATUS = {"status": {
        "booted": {"image": {"image": {"image": REF + "t1"}, "imageDigest": "sha256:" + "a" * 64}},
        "staged": None,
        "rollback": {"image": {"image": {"image": REF + "t0"}, "imageDigest": "sha256:" + "b" * 64}}}}

    def test_names_the_cause_and_the_three_images(self):
        lines = m.report(json.dumps({"cause": "power-cut", "last_alive": 1, "at": 2, "boot_id": "x"}),
                         json.dumps(self.STATUS))
        text = "\n".join(lines)
        self.assertIn("power-cut", text)
        self.assertIn("booted:   " + REF + "t1 (sha256:aaaaaaaaaaaa)", text)
        self.assertIn("staged:   none", text)
        self.assertIn("rollback: " + REF + "t0 (sha256:bbbbbbbbbbbb)", text)

    def test_says_when_it_cannot_tell(self):
        text = "\n".join(m.report(None, None))
        self.assertIn("could not tell why", text)
        self.assertIn("bootc status could not be read", text)
        text = "\n".join(m.report("{not json", "[]"))
        self.assertIn("could not tell why", text)
        self.assertIn("bootc status could not be read", text)


if __name__ == "__main__":
    unittest.main()
