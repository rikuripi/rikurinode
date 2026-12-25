"""Tests for image/drill/install_test.py, CI's install test of the USB installer.

Only its pure parts run here: the VM it starts (the stick as a removable USB
disk, read-only; no network; UEFI with the run's own firmware settings; the
console on a socket the test types into), the console's reader (it drains the
socket all the time and writes the log itself), when a disk counts as
unchanged, and what it reads from the serial log and the installed disk
(greenboot passed, the firmware started the node's own entry, the origin, the
manifest digest), and the checks each case makes. The VM runs only in CI (.github/workflows/image.yml, job
install). No VM, disk or network here.
Record: docs/build-records/2026-10-29-install-media.md
"""
from __future__ import annotations

import argparse
import json
import os
import shutil
import socket
import sys
import tempfile
import time
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, os.pardir, "drill"))
import install_test as it  # noqa: E402

DIGEST = "sha256:" + "c" * 64
TARGET = "ghcr.io/rikuripi/rikurinode:install-test-1"
SB = "[    0.000000] Secure boot enabled\n"   # the stick kernel's own line
KEY = it.ri.recovery_key(bytes(range(32)))   # a recovery passphrase as the installer shows it


class RecoveryOnTheScreen(unittest.TestCase):
    """S5 step 3: the install test reads the passphrase the installer shows, mistypes it once, and
    opens the installed disk with it, using the node image's own cryptsetup."""

    def test_the_one_passphrase_shown_is_read(self):
        self.assertEqual(it.shown_key(it.ri.RECOVERY + "\n  " + KEY + "\n"), KEY)
        self.assertEqual(it.shown_key("\r\n  " + KEY + "\r\n"), KEY)

    def test_none_unless_exactly_one(self):
        other = it.ri.recovery_key(bytes([7] * 32))
        for text in ("", it.ri.RECOVERY, "  " + KEY + "\n  " + other + "\n", "  " + KEY[:-1] + "\n",
                     "  " + KEY + "c\n", "  c-" + KEY + "\n", "  " + KEY.replace("-", "") + "\n",
                     "  " + KEY.upper() + "\n", "  " + KEY.replace("c", "a") + "\n"):
            with self.subTest(text=text[:30]):
                self.assertIsNone(it.shown_key(text))

    def test_the_mistake_differs_in_one_letter_and_stays_a_key(self):
        for key in (KEY, it.ri.recovery_key(bytes(32)), it.ri.recovery_key(bytes([255] * 32))):
            wrong = it.wrong_key(key)
            self.assertNotEqual(wrong, key)
            self.assertEqual(wrong[:-1], key[:-1])
            self.assertEqual(it.shown_key("  " + wrong + "\n"), wrong)

    def test_cryptsetup_runs_in_the_node_image_with_the_hosts_ipc(self):
        argv = it.in_image("localhost/rikuri-os:ci", ["cryptsetup", "close", "x"])
        i = argv.index("localhost/rikuri-os:ci")
        self.assertEqual(argv[:3], ["podman", "run", "--rm"])
        self.assertIn("--privileged", argv[:i])
        for flag in ("--network=none", "--ipc=host", "-i"):
            self.assertIn(flag, argv[:i])
        self.assertIn("/dev:/dev", argv[:i])
        self.assertEqual(argv[i + 1:], ["cryptsetup", "close", "x"])

    def test_the_passphrases_are_tried_on_the_root_partition_through_standard_input(self):
        seen, dumped = [], []
        # a seal with PCR 7, so the result shows the header was read (verifier-style mutant: "seals"
        # as a constant [[]] survived a header that said exactly that)
        header = json.dumps({"keyslots": {}, "tokens": {"0": {"type": "systemd-tpm2", "keyslots": ["1"],
                                                              "tpm2-pcrs": [7]}}})

        def run(argv, input=None, **kw):
            if "luksDump" in argv:
                dumped.append(argv)
                return it.subprocess.CompletedProcess(argv, 0, header, "")
            seen.append((argv, input))
            opens = argv[-2:] == ["-", "/dev/loop0p4"] and input == KEY
            return it.subprocess.CompletedProcess(argv, 0 if opens else 2, "", "")
        t = it.Test.__new__(it.Test)
        t.a = argparse.Namespace(image="localhost/rikuri-os:ci")
        orig = it.subprocess.run
        it.subprocess.run = run
        try:
            got = t.luks("/dev/loop0p4", KEY)
        finally:
            it.subprocess.run = orig
        self.assertEqual(got, {"recovery": True, "wrong": False, "empty": False, "seals": [[7]]})
        self.assertEqual([i for _, i in seen], [KEY, it.wrong_key(KEY), ""])
        self.assertEqual(seen[2][0][-2:], ["/dev/null", "/dev/loop0p4"])   # the empty passphrase, tried
        for argv, _ in seen:
            self.assertEqual(argv[argv.index("localhost/rikuri-os:ci") + 1:][:3], ["cryptsetup", "open", "--test-passphrase"])
            self.assertEqual(argv[-1], "/dev/loop0p4")
            self.assertFalse(any(KEY in a for a in argv))
        # the seals are read from the root partition's header by the node image's cryptsetup
        self.assertEqual(len(dumped), 1)
        self.assertEqual(dumped[0][dumped[0].index("localhost/rikuri-os:ci") + 1:],
                         ["cryptsetup", "luksDump", "--dump-json-metadata", "/dev/loop0p4"])

    def test_the_seals_come_from_the_header_read(self):
        # whatever the header says, read back as it says it (a constant would pass only one of these)
        for pcrs in ([], [7], [0, 7]):
            header = json.dumps({"tokens": {"0": {"type": "systemd-tpm2", "keyslots": ["1"], "tpm2-pcrs": pcrs}}})

            def run(argv, input=None, **kw):
                return it.subprocess.CompletedProcess(argv, 0, header if "luksDump" in argv else "", "")
            t = it.Test.__new__(it.Test)
            t.a = argparse.Namespace(image="localhost/rikuri-os:ci")
            orig = it.subprocess.run
            it.subprocess.run = run
            try:
                got = t.luks("/dev/loop0p4", KEY)
            finally:
                it.subprocess.run = orig
            self.assertEqual(got["seals"], [pcrs])

    def test_the_volume_is_read_without_replaying_its_journal(self):
        # CI run 47777643583: the disk alone is killed after greenboot, so the root's ext4 journal
        # needs replaying; the volume is opened read-only, so a plain `ro` mount fails and nothing is
        # read. `noload` reads it as it is, writing nothing; the other partitions keep plain `ro`.
        self.assertEqual(it.mount_argv("/dev/mapper/x", "/w/root", volume=True),
                         ["mount", "-o", "ro,noload", "/dev/mapper/x", "/w/root"])
        self.assertEqual(it.mount_argv("/dev/loop0p2", "/w/root", volume=False),
                         ["mount", "-o", "ro", "/dev/loop0p2", "/w/root"])

    def test_read_disk_mounts_the_opened_volume_with_noload(self):
        # read_disk through stand-ins: the volume opens, and each partition is mounted as mount_argv says
        work = tempfile.mkdtemp(prefix="read-disk-")
        self.addCleanup(shutil.rmtree, work)
        mounts = []

        def run(argv, input=None, **kw):
            if argv[:2] == ["losetup", "-fP"]:
                return it.subprocess.CompletedProcess(argv, 0, "/dev/loop0\n", "")
            if argv[0] == "mount":
                mounts.append(argv)
            return it.subprocess.CompletedProcess(argv, 0, "", "")
        t = it.Test.__new__(it.Test)
        t.a = argparse.Namespace(image="localhost/rikuri-os:ci", workdir=work, artifacts=work, target=TARGET,
                                 digest=DIGEST)
        t.luks = lambda part, key: {}
        saved = it.subprocess.run, it.subprocess.call, it.glob.glob
        it.subprocess.run, it.subprocess.call = run, lambda *a, **kw: 0
        it.glob.glob = lambda pattern: ["/dev/loop0p%d" % n for n in (1, 2, 3, 4)] if pattern == "/dev/loop0p*" else []
        try:
            with self.assertRaises(it.Failed):   # nothing is on the stand-in disk
                t.read_disk("/w/b.raw", KEY)
        finally:
            it.subprocess.run, it.subprocess.call, it.glob.glob = saved
        mnt = os.path.join(work, "root")
        self.assertEqual(mounts, [it.mount_argv("/dev/loop0p1", mnt, False), it.mount_argv("/dev/loop0p2", mnt, False),
                                  it.mount_argv("/dev/loop0p3", mnt, False),
                                  ["mount", "-o", "ro,noload", "/dev/mapper/rikuri-install-test", mnt]])

    def test_the_seals_read_from_a_header(self):
        def header(*tokens):
            return json.dumps({"keyslots": {"0": {}}, "tokens": {str(i): t for i, t in enumerate(tokens)}})
        tpm = {"type": "systemd-tpm2", "keyslots": ["1"], "tpm2-pcrs": []}
        self.assertEqual(it.tpm2_seals(header(tpm)), [[]])
        self.assertEqual(it.tpm2_seals(header(dict(tpm, **{"tpm2-pcrs": [7]}))), [[7]])
        self.assertEqual(it.tpm2_seals(header(tpm, tpm)), [[], []])
        self.assertEqual(it.tpm2_seals(header({"type": "systemd-recovery", "keyslots": ["2"]})), [])
        self.assertEqual(it.tpm2_seals(header()), [])
        for bad in ("", "not json", "[]", "{}", json.dumps({"tokens": []}), json.dumps({"tokens": {"0": "x"}})):
            with self.subTest(bad=bad):
                self.assertIsNone(it.tpm2_seals(bad))


class StickArgv(unittest.TestCase):
    def setUp(self):
        self.argv = it.stick_argv("/w/node.iso", ["/w/a.raw", "/w/b.raw"], "/w/vars.fd", "/w/con.sock")

    def test_kvm_uefi_and_no_network(self):
        a = self.argv
        self.assertIn("-enable-kvm", a)
        self.assertEqual(a[a.index("-nic") + 1], "none")
        self.assertNotIn("-no-reboot", a)   # only a power-off ends it; a restart boots the stick again
        drives = [a[i + 1] for i, x in enumerate(a) if x == "-drive"]
        self.assertTrue(any(it.OVMF_CODE in x and "readonly=on" in x for x in drives))
        self.assertTrue(any("file=/w/vars.fd" in x and "readonly" not in x for x in drives))

    def test_the_disk_alone_still_ends_at_a_restart(self):
        self.assertIn("-no-reboot", it.disk_argv("/w/b.raw", "/w/vars.fd", "/w/b.log"))

    def test_the_stick_is_a_removable_read_only_usb_disk(self):
        a = self.argv
        drives = [a[i + 1] for i, x in enumerate(a) if x == "-drive"]
        stick = [x for x in drives if "/w/node.iso" in x]
        self.assertEqual(len(stick), 1)
        self.assertIn("readonly=on", stick[0])
        devices = [a[i + 1] for i, x in enumerate(a) if x == "-device"]
        self.assertIn("qemu-xhci", devices)
        self.assertTrue(any(d.startswith("usb-storage,") and "removable=on" in d for d in devices))

    def test_each_target_disk_is_a_virtio_disk(self):
        drives = [self.argv[i + 1] for i, x in enumerate(self.argv) if x == "-drive"]
        for path in ("/w/a.raw", "/w/b.raw"):
            self.assertIn("if=virtio,format=raw,file=" + path, drives)

    def test_the_console_is_a_socket_the_test_types_into_and_a_log(self):
        a = self.argv
        chardev = a[a.index("-chardev") + 1].split(",")
        self.assertEqual(chardev[0], "socket")
        self.assertIn("path=/w/con.sock", chardev)
        self.assertIn("server=on", chardev)
        self.assertIn("wait=off", chardev)
        # The test writes the log from what it reads; QEMU's own log of a stalled socket
        # repeats characters (CI run 83: "interrnal").
        self.assertFalse([x for x in chardev if x.startswith("logfile=")])
        self.assertEqual(a[a.index("-serial") + 1], "chardev:" + chardev[1].split("=")[1])


class _Running:
    def poll(self):
        return None


class TheConsole(unittest.TestCase):
    """CI run 83: read only while waiting for words, the socket filled while the test waited
    for the VM to end, and the guest stalled on its console writes."""

    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="con")
        self.sock = os.path.join(self.dir, "s")
        self.log = os.path.join(self.dir, "con.log")
        self.server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.server.bind(self.sock)
        self.server.listen(1)
        self.con = it.Console(self.sock, self.log, _Running())
        self.guest, _ = self.server.accept()
        self.guest.settimeout(10)
        self.data = b"".join(b"[ %6d ] Stopped target remote-veritysetup.target\r\n" % i for i in range(100000))

    def tearDown(self):
        self.con.close()
        self.guest.close()
        self.server.close()
        shutil.rmtree(self.dir)

    def test_it_reads_all_the_time_and_keeps_each_character_once(self):
        self.guest.sendall(self.data)   # about 5 MB, while nothing asks for text: times out if unread
        self.guest.shutdown(socket.SHUT_WR)
        want = it.clean(self.data.decode())
        deadline = time.time() + 10
        while self.con.text() != want and time.time() < deadline:
            time.sleep(0.1)
        self.assertEqual(self.con.text(), want)

    def test_it_writes_the_log_itself(self):
        self.guest.sendall(self.data[:4096])
        self.guest.shutdown(socket.SHUT_WR)
        deadline = time.time() + 10
        got = b""
        while got != self.data[:4096] and time.time() < deadline:
            time.sleep(0.1)
            with open(self.log, "rb") as f:
                got = f.read()
        self.assertEqual(got, self.data[:4096])

    def test_it_types_a_line_with_a_carriage_return(self):
        self.con.send("ERASE")
        self.assertEqual(self.guest.recv(16), b"ERASE\r")

    def test_first_of_answers_the_earliest_line_after_the_offset(self):
        self.guest.sendall(("x\r\n" + it.ri.FAILED + "\r\n" + it.ri.INSTALLED + "\r\n").encode())
        line, end = self.con.first_of([it.ri.INSTALLED, it.ri.FAILED], 10)
        self.assertEqual(line, it.ri.FAILED)
        self.assertEqual(self.con.text()[end - it.MARK:end], it.ri.FAILED[:it.MARK])
        line, _ = self.con.first_of([it.ri.INSTALLED, it.ri.FAILED], 10, end)
        self.assertEqual(line, it.ri.INSTALLED)
        with self.assertRaisesRegex(it.Failed, "within 1 s"):
            self.con.first_of([it.ri.POWER_OFF], 1)


class DiskArgv(unittest.TestCase):
    def test_the_disk_alone_no_stick_same_firmware_settings(self):
        a = it.disk_argv("/w/a.raw", "/w/vars.fd", "/w/boot.log")
        self.assertNotIn("usb-storage", " ".join(a))
        self.assertIn("if=virtio,format=raw,file=/w/a.raw", a)
        self.assertTrue(any("file=/w/vars.fd" in x for x in a))
        self.assertEqual(a[a.index("-nic") + 1], "none")
        self.assertEqual(a[a.index("-serial") + 1], "file:/w/boot.log")


class Unchanged(unittest.TestCase):
    def test_a_sparse_disk_with_no_block_written(self):
        self.assertTrue(it.unchanged(0))
        self.assertFalse(it.unchanged(8))


class Serial(unittest.TestCase):
    def test_greenboot_passed(self):
        line = "[\x1b[0;32m  OK  \x1b[0m] Reached target \x1b[0;1;39mgreenboot-success.t…\x1b[0meenBoot Healthcheck Success Target."
        self.assertTrue(it.greenboot_passed("boot\n" + line + "\n"))
        self.assertTrue(it.greenboot_passed("systemd[1]: Reached target greenboot-success.target - GreenBoot\n"))
        self.assertFalse(it.greenboot_passed("Starting greenboot-healthcheck.service\n"))
        self.assertFalse(it.greenboot_passed(line + "\n[FAILED] Failed to start greenboot-healthcheck.service\n"))

    def test_the_firmware_started_the_nodes_entry(self):
        ok = 'BdsDxe: starting Boot0004 "Fedora" from HD(2,GPT,2C35,0x1000,0x100000)/\\EFI\\fedora\\shimx64.efi\n'
        self.assertTrue(it.started_fedora_entry(ok))
        self.assertFalse(it.started_fedora_entry('BdsDxe: starting Boot0003 "EFI Internal Shell" from Fv(7C)\n'))
        self.assertFalse(it.started_fedora_entry(
            'BdsDxe: starting Boot0002 "UEFI Misc Device" from PciRoot(0x0)/Pci(0x3,0x0)\n'))

    def test_the_nodes_entry_was_the_first_the_firmware_tried(self):
        fedora = ('BdsDxe: loading Boot0004 "Fedora" from HD(2,GPT,2C35,0x1000,0x100000)/\\EFI\\fedora\\shimx64.efi\r\n'
                  'BdsDxe: starting Boot0004 "Fedora" from HD(2,GPT,2C35,0x1000,0x100000)/\\EFI\\fedora\\shimx64.efi\n')
        self.assertTrue(it.first_tried_is_fedora("\x1b[2J" + fedora))
        misc = 'BdsDxe: loading Boot0002 "UEFI Misc Device" from PciRoot(0x0)/Pci(0x3,0x0)\n'
        failed = "BdsDxe: failed to load Boot0002 \"UEFI Misc Device\" from PciRoot(0x0)/Pci(0x3,0x0): Not Found\n"
        self.assertFalse(it.first_tried_is_fedora(misc + failed + fedora))
        self.assertFalse(it.first_tried_is_fedora(""))
        self.assertFalse(it.first_tried_is_fedora('BdsDxe: loading Boot0001 "Fedora" from PciRoot(0x0)/Pci(0x3,0x0)\n'))
        self.assertFalse(it.first_tried_is_fedora(
            'BdsDxe: loading Boot0005 "Linux" from HD(2,GPT,2C35,0x1000,0x100000)/\\EFI\\BOOT\\BOOTX64.EFI\n' + fedora))
        self.assertTrue(it.first_tried_is_fedora(fedora.replace("Boot0004", "Boot000a")))   # edk2 prints %04x

    def test_the_installer_said_its_entry_is_first(self):
        self.assertTrue(it.said_boot_first(it.ri.BOOT_FIRST % 4 + "\r\n" + it.ri.INSTALLED))
        self.assertTrue(it.said_boot_first("\x1b[0m" + it.ri.BOOT_FIRST % 0x1A))
        self.assertFalse(it.said_boot_first(it.ri.INSTALLED))
        self.assertFalse(it.said_boot_first(it.ri.INSTALLED_UNSURE + "\n  " + it.ri.BOOT_NOT_FIRST))


class FromTheDisk(unittest.TestCase):
    def test_origin_reference(self):
        text = "[origin]\ncontainer-image-reference=ostree-unverified-registry:%s\n" % TARGET
        self.assertEqual(it.origin_ref(text), "ostree-unverified-registry:" + TARGET)
        self.assertIsNone(it.origin_ref("[origin]\n"))

    def test_manifest_digest_from_ostree_show(self):
        self.assertEqual(it.manifest_digest("'%s'\n" % DIGEST), DIGEST)
        self.assertIsNone(it.manifest_digest("error: No such metadata key\n"))
        for bad in ("short", "abc", "c" * 63, "c" * 65, "C" * 64):
            self.assertIsNone(it.manifest_digest("'sha256:%s'\n" % bad), bad)

    def test_commit_of_a_deployment(self):
        name = "a7b03c9be64412ab4e3d5602049e4f145377bbf064579e967e17c9c2bb7e44c4.0.origin"
        self.assertEqual(it.commit_of(name), name.split(".")[0])
        self.assertIsNone(it.commit_of("notacommit.0.origin"))


class WhatTheDiskHolds(unittest.TestCase):
    ORIGIN = "[origin]\ncontainer-image-reference=ostree-unverified-registry:%s\n" % TARGET
    SHOWN = "'%s'\n" % DIGEST
    # sfdisk -J of the installed disk, as util-linux prints it (types in capitals).
    TABLE = {"partitiontable": {"label": "gpt", "device": "/dev/loop0", "partitions": [
        {"node": "/dev/loop0p1", "start": 2048, "size": 2048, "type": "21686148-6449-6E6F-744E-656564454649",
         "name": "BIOS-BOOT", "attrs": "LegacyBIOSBootable"},
        {"node": "/dev/loop0p2", "start": 4096, "size": 1048576, "type": "C12A7328-F81F-11D2-BA4B-00A0C93EC93B",
         "name": "EFI-SYSTEM"},
        {"node": "/dev/loop0p3", "start": 1052672, "size": 1044480,
         "type": "0FC63DAF-8483-4772-8E79-3D69D8477DE4", "name": "boot"},
        {"node": "/dev/loop0p4", "start": 2097152, "size": 39845855,
         "type": "4F68BCE3-E8CD-4DB1-96E7-FBCAF984B709", "name": "root"}]}}

    LUKS = {"recovery": True, "wrong": False, "empty": False, "seals": [[]]}

    def found(self, **kw):
        found = {"table": self.TABLE, "luks": self.LUKS, "origin_partition": 4, "origin": self.ORIGIN,
                 "digest": self.SHOWN}
        found.update(kw)
        return found

    def check(self, found):
        it.check_disk(found, TARGET, DIGEST)

    def refused(self, found):
        with self.assertRaises(it.Failed, msg=found):
            self.check(found)

    def test_the_one_deployment_of_the_target_and_the_embedded_digest(self):
        self.check(self.found())

    def test_the_root_is_a_luks_volume_the_recovery_passphrase_opens(self):
        # S5 step 3: the passphrase shown opens it, a mistyped or an empty one does not, and its header
        # holds one TPM seal bound to no PCR (the installer's; owner, 2026-12-07, option 1); anything
        # else, or nothing read, fails.
        good = dict(self.LUKS)
        for luks in (dict(good, recovery=False), dict(good, wrong=True), dict(good, empty=True),
                     dict(good, seals=[]), dict(good, seals=[[7]]), dict(good, seals=[[], []]),
                     dict(good, seals=None), {"recovery": True, "wrong": False, "empty": False},
                     {"recovery": True, "wrong": False}, {}, None, "yes"):
            with self.subTest(luks=luks):
                self.refused(self.found(luks=luks))
        found = self.found()
        del found["luks"]
        self.refused(found)

    def test_nothing_or_several_deployments(self):
        self.refused({})
        self.refused({"table": self.TABLE})
        self.refused(self.found(origins=["a.origin", "b.origin"]))

    def test_another_name_or_without_the_prefix(self):
        self.refused(self.found(origin=self.ORIGIN.replace("install-test-1", "other-1")))
        self.refused(self.found(origin=self.ORIGIN.replace("ostree-unverified-registry:", "")))

    def test_another_digest_or_none(self):
        self.refused(self.found(digest="'sha256:%s'\n" % ("d" * 64)))
        self.refused(self.found(digest="error: No such metadata key\n"))

    def test_the_deployment_on_another_partition(self):
        # bootc install to-disk's single root filesystem, or the deployment on /boot, is not this layout.
        for where in (None, 1, 2, 3, 5):
            with self.subTest(where=where):
                self.refused(self.found(origin_partition=where))

    def test_the_installers_four_partitions_and_nothing_else(self):
        parts = self.TABLE["partitiontable"]["partitions"]

        def table(ps, label="gpt"):
            return {"partitiontable": {"label": label, "partitions": ps}}
        lower = [dict(p, type=p["type"].lower()) for p in parts]
        self.check(self.found(table=table(lower)))   # the case of a GUID does not matter
        for bad in (None, {}, {"unreadable": "sfdisk: failed"}, table(parts, "dos"), table(parts[1:]),
                    table(parts + [parts[3]]), table(list(reversed(parts))),
                    table([dict(parts[0])] + [dict(parts[1], name="ESP")] + parts[2:]),
                    table(parts[:2] + [dict(parts[2], type=it.ri.ROOT_TYPE)] + parts[3:]),
                    table(parts[:3] + [dict(parts[3], type=it.ri.LINUX_TYPE)]),
                    table(parts[:2] + parts[3:]),     # no separate /boot: what to-disk made before
                    {"partitiontable": {"label": "gpt"}}, {"partitiontable": {"label": "gpt", "partitions": [5]}}):
            with self.subTest(bad=bad):
                self.refused(self.found(table=bad))


# From CI's console log of the Fedora 45 stick (#65's install evidence, no-console.log).
KMSCON = "[  OK  ] Started kmsconvt@tty1.service - KMS System Console on tty1.\n"


class ScreenLogins(unittest.TestCase):
    """A login service started on the screen's console takes it from the installer (SIGHUP)."""

    def test_kmscon_getty_and_autovt_on_tty1(self):
        self.assertEqual(it.screen_logins(KMSCON), ["kmsconvt@tty1.service"])
        self.assertEqual(it.screen_logins("[  OK  ] Started getty@tty1.service - Getty on tty1.\n"
                                          "[  OK  ] Started autovt@tty1.service - Getty on tty1.\n"),
                         ["getty@tty1.service", "autovt@tty1.service"])

    def test_nothing_else(self):
        self.assertEqual(it.screen_logins(
            "[  OK  ] Reached target getty.target - Login Prompts.\n"
            "         Starting rikuri-installer.service - Rikuri Node installer...\n"
            "[  OK  ] Started systemd-logind.service - User Login Management.\n"
            "[  OK  ] Started kmsconvt@tty2.service - KMS System Console on tty2.\n"), [])


class _Ended:
    def poll(self):
        return 0


class _Console:
    def __init__(self, text):
        self.said, self.sent = text, []

    def text(self):
        return self.said

    def wait_for(self, line, timeout, after=0):
        mark = line[:it.MARK]
        i = self.said.find(mark, after)
        if i < 0:
            raise it.Failed("no %r" % mark)
        return i + len(mark)

    def first_of(self, lines, timeout, after=0):
        seen = sorted((self.said.find(line[:it.MARK], after), line) for line in lines)
        seen = [(i, line) for i, line in seen if i >= 0]
        if not seen:
            raise it.Failed("none of %r" % lines)
        return seen[0][1], seen[0][0] + len(seen[0][1][:it.MARK])

    def send(self, line):
        self.sent.append(line)


class TheCases(unittest.TestCase):
    """The checks each case makes on what the installer said, and on the disks."""
    NAMED = "unknown model, 21 GB, no serial (/dev/%s)\n"
    LISTED = (it.ri.SEVERAL_DISKS + "\n  1) " + NAMED % "vda" + "  2) " + NAMED % "vdb" + it.ri.PICK)
    # S5 step 3: the passphrase shown, a mistyped one refused, then the one shown typed back.
    RECOVERED = (it.ri.RECOVERY + "\n  " + KEY + "\n" + it.ri.TYPE_BACK + it.wrong_key(KEY) + "\n" + it.ri.NO_MATCH
                 + "\n" + it.ri.TYPE_BACK + KEY + "\n" + it.ri.INSTALLING + "\n")
    # The installer read the node's entry back, first in BootOrder, then said INSTALLED (2026-12-25).
    DONE = it.ri.BOOT_FIRST % 4 + "\n" + it.ri.INSTALLED + "\n"

    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="cases")
        self.addCleanup(shutil.rmtree, self.dir)
        a = argparse.Namespace(iso="/w/node.iso", target=TARGET, digest=DIGEST, workdir=self.dir, artifacts=self.dir)
        self.test = it.Test(a)
        self.test.vars = lambda name: os.path.join(self.dir, name + "-vars.fd")
        self.test.ended = lambda proc, timeout: None
        self.test.tpm_state = lambda name: "state-" + name

    def boots(self, text):
        self.con = _Console(text)
        self.tpms = []
        self.test.boot_stick = lambda name, disks, vars_fd, tpm=None: self.tpms.append(tpm) or (_Ended(), self.con)

    def test_every_case_fails_if_a_login_took_the_screen(self):
        for case, text in (("wrong_number", self.LISTED + "3\n" + it.ri.NOTHING_ERASED + "\n" + it.ri.POWER_OFF + "\n"),
                           ("answered_no", it.ri.PROMPT + "no\n" + it.ri.NOTHING_ERASED + "\n" + it.ri.POWER_OFF + "\n"),
                           ("erase", SB + self.LISTED + "2\n" + it.ri.ERASE_THIS + "\n  " + self.NAMED % "vdb" + it.ri.PROMPT
                            + "ERASE\n" + TheCases.RECOVERED + TheCases.DONE)):
            with self.subTest(case=case):
                self.boots(KMSCON + text)
                self.test.alone = self.test.read_disk = lambda *a: None
                with self.assertRaisesRegex(it.Failed, "kmsconvt@tty1.service took the screen"):
                    getattr(self.test, case)()

    def test_a_wrong_number_leaves_both_disks(self):
        self.boots(self.LISTED + "3\n" + it.ri.NOTHING_ERASED + "\n" + it.ri.POWER_OFF + "\n")
        self.test.wrong_number()
        self.assertEqual(self.con.sent, ["3", ""])

    def test_a_list_without_both_disks_fails(self):
        self.boots(it.ri.SEVERAL_DISKS + "\n  1) " + self.NAMED % "vda" + it.ri.PICK + "3\n" + it.ri.NOTHING_ERASED
                   + "\n" + it.ri.POWER_OFF + "\n")
        with self.assertRaisesRegex(it.Failed, "both"):
            self.test.wrong_number()

    def test_a_wrong_number_that_asked_to_erase_fails(self):
        self.boots(self.LISTED + "3\n" + it.ri.PROMPT + it.ri.NOTHING_ERASED + "\n" + it.ri.POWER_OFF + "\n")
        with self.assertRaisesRegex(it.Failed, "asked to erase"):
            self.test.wrong_number()

    def written_disk(self, which):
        disk = self.test.disk
        def written(name):
            path = disk(name)
            if name == which:
                with open(path, "r+b") as f:
                    f.write(b"x" * 4096)
                    f.flush()
                    os.fsync(f.fileno())
            return path
        return written

    def test_a_disk_written_fails(self):
        self.boots(self.LISTED + "3\n" + it.ri.NOTHING_ERASED + "\n" + it.ri.POWER_OFF + "\n")
        self.test.disk = self.written_disk("wrong-b")
        with self.assertRaisesRegex(it.Failed, "wrong-b.raw was written"):
            self.test.wrong_number()

    def test_answered_no_leaves_the_disk(self):
        self.boots(it.ri.PROMPT + "no\n" + it.ri.NOTHING_ERASED + "\n" + it.ri.POWER_OFF + "\n")
        self.test.answered_no()
        self.assertEqual(self.con.sent, ["no", ""])

    def test_answered_no_with_the_disk_written_fails(self):
        self.boots(it.ri.PROMPT + "no\n" + it.ri.NOTHING_ERASED + "\n" + it.ri.POWER_OFF + "\n")
        self.test.disk = self.written_disk("no")
        with self.assertRaisesRegex(it.Failed, "no.raw was written"):
            self.test.answered_no()

    def test_erase_picks_the_second_disk_and_installs_only_there(self):
        self.boots(SB + self.LISTED + "2\n" + it.ri.ERASE_THIS + "\n  " + self.NAMED % "vdb" + it.ri.PROMPT + "ERASE\n"
                   + self.RECOVERED + TheCases.DONE)
        calls = []
        self.test.alone = lambda disk, vars_fd, tpm: calls.append(("alone", os.path.basename(disk), tpm))
        self.test.read_disk = lambda disk, key: calls.append(("read", os.path.basename(disk), key))
        with self.assertRaisesRegex(it.Failed, "empty after the install"):
            self.test.erase()
        self.assertEqual(self.con.sent, ["2", it.ri.CONFIRM, it.wrong_key(KEY), KEY])
        self.assertEqual(calls, [])
        self.test.disk = self.written_disk("erase-b")
        self.test.erase()
        self.assertEqual(calls, [("alone", "erase-b.raw", "state-erase"), ("read", "erase-b.raw", KEY)])
        self.assertEqual(self.tpms, ["state-erase", "state-erase"])   # each stick boot (two runs) had the TPM

    def test_erase_fails_at_once_when_the_install_fails(self):
        start = SB + self.LISTED + "2\n" + it.ri.ERASE_THIS + "\n  " + self.NAMED % "vdb" + it.ri.PROMPT + "ERASE\n"
        self.boots(start + self.RECOVERED + "Cannot format device /dev/vdb4\n" + it.ri.FAILED + "\n"
                   + it.ri.POWER_OFF + "\n")
        self.test.disk = self.written_disk("erase-b")
        self.test.alone = self.test.read_disk = lambda *a: None
        with self.assertRaisesRegex(it.Failed, "the install failed: .*Cannot format device /dev/vdb4"):
            self.test.erase()

    def test_erase_fails_unless_one_passphrase_is_shown_or_if_a_wrong_one_goes_on(self):
        start = SB + self.LISTED + "2\n" + it.ri.ERASE_THIS + "\n  " + self.NAMED % "vdb" + it.ri.PROMPT + "ERASE\n"
        no_key = self.RECOVERED.replace("\n  " + KEY + "\n", "\n\n", 1)
        on_after_wrong = self.RECOVERED.replace(it.ri.NO_MATCH + "\n", it.ri.NO_MATCH + "\n" + it.ri.INSTALLING + "\n")
        for recovered, message in ((no_key, "one recovery passphrase"),
                                   (on_after_wrong, "went on after a wrong passphrase")):
            with self.subTest(message=message):
                self.boots(start + recovered + TheCases.DONE)
                self.test.disk = self.written_disk("erase-b")
                self.test.alone = self.test.read_disk = lambda *a: None
                with self.assertRaisesRegex(it.Failed, message):
                    self.test.erase()

    def test_erase_with_the_first_disk_written_fails(self):
        self.boots(SB + self.LISTED + "2\n" + it.ri.ERASE_THIS + "\n  " + self.NAMED % "vdb" + it.ri.PROMPT + "ERASE\n"
                   + self.RECOVERED + TheCases.DONE)
        self.test.alone = self.test.read_disk = lambda *a: None
        disk = self.written_disk("erase-a")
        both = self.written_disk("erase-b")
        self.test.disk = lambda name: (disk if name == "erase-a" else both)(name)
        with self.assertRaisesRegex(it.Failed, "erase-a.raw was written"):
            self.test.erase()

    def test_erase_that_names_the_wrong_disk_fails(self):
        self.boots(SB + self.LISTED + "2\n" + it.ri.ERASE_THIS + "\n  " + self.NAMED % "vda" + it.ri.PROMPT + "ERASE\n"
                   + self.RECOVERED + TheCases.DONE)
        self.test.disk = self.written_disk("erase-b")
        self.test.alone = self.test.read_disk = lambda *a: None
        with self.assertRaisesRegex(it.Failed, "vdb"):
            self.test.erase()

    def test_erase_fails_unless_the_kernel_said_secure_boot_was_on(self):
        for said in ("", "[    0.000000] Secure boot disabled\n", SB + "[    0.000000] Secure boot disabled\n"):
            with self.subTest(said=said):
                self.boots(said + self.LISTED + "2\n" + it.ri.ERASE_THIS + "\n  " + self.NAMED % "vdb" + it.ri.PROMPT
                           + "ERASE\n" + self.RECOVERED + TheCases.DONE)
                self.test.disk = self.written_disk("erase-b")
                self.test.alone = self.test.read_disk = lambda *a: None
                with self.assertRaisesRegex(it.Failed, "Secure Boot was on"):
                    self.test.erase()
                self.assertEqual(self.con.sent, [])   # it stops before it picks a disk

    def test_the_other_cases_boot_with_a_tpm(self):
        self.boots(self.LISTED + "3\n" + it.ri.NOTHING_ERASED + "\n" + it.ri.POWER_OFF + "\n")
        self.test.wrong_number()
        self.assertEqual(self.tpms, ["state-wrong"])
        self.boots(it.ri.PROMPT + "no\n" + it.ri.NOTHING_ERASED + "\n" + it.ri.POWER_OFF + "\n")
        self.test.answered_no()
        self.assertEqual(self.tpms, ["state-no"])

    NO_TPM = it.ri.TITLE + "\n" + it.ri.NO_TPM + "\n" + it.ri.POWER_OFF + "\n"

    def test_no_tpm_boots_without_one_and_leaves_the_disk(self):
        self.boots(self.NO_TPM)
        self.test.no_tpm()
        self.assertEqual(self.tpms, [None])
        self.assertEqual(self.con.sent, [""])

    def test_no_tpm_that_named_a_disk_or_asked_fails(self):
        for extra in (it.ri.PROMPT, it.ri.PICK, it.ri.ERASE_THIS):
            with self.subTest(extra=extra[:20]):
                self.boots(self.NO_TPM + extra)
                with self.assertRaisesRegex(it.Failed, "without a TPM"):
                    self.test.no_tpm()

    def test_no_tpm_with_the_disk_written_fails(self):
        self.boots(self.NO_TPM)
        self.test.disk = self.written_disk("no-tpm")
        with self.assertRaisesRegex(it.Failed, "no-tpm.raw was written"):
            self.test.no_tpm()

    def test_no_tpm_fails_without_the_installers_words(self):
        self.boots(it.ri.TITLE + "\n" + it.ri.NO_SECURE_BOOT + "\n" + it.ri.POWER_OFF + "\n")
        with self.assertRaisesRegex(it.Failed, "no "):
            self.test.no_tpm()

    def test_erase_fails_unless_the_installer_read_its_entry_back_first(self):
        start = SB + self.LISTED + "2\n" + it.ri.ERASE_THIS + "\n  " + self.NAMED % "vdb" + it.ri.PROMPT + "ERASE\n"
        for end in (it.ri.INSTALLED + "\n",
                    it.ri.INSTALLED_UNSURE + "\n  " + it.ri.BOOT_NOT_FIRST + "\n" + it.ri.BOOT_FIX % "x" + "\n"
                    + it.ri.POWER_OFF + "\n"):
            with self.subTest(end=end[:20]):
                self.boots(start + self.RECOVERED + end)
                self.test.disk = self.written_disk("erase-b")
                self.test.alone = self.test.read_disk = lambda *a: self.fail("went on")
                with self.assertRaisesRegex(it.Failed, "did not read the node's entry back first"):
                    self.test.erase()

    def alone_with(self, log_text):
        class Proc:
            def poll(self):
                return None   # running: alone() reads the log until greenboot passes

            def kill(self):
                pass

            def wait(self):
                pass

        self.test.start_tpm = lambda state: "/tmp/%s/ctrl.sock" % state
        with open(os.path.join(self.dir, "erase-alone-console.log"), "w", encoding="utf-8") as f:
            f.write(log_text)
        real, sleep = it.subprocess.Popen, it.time.sleep
        it.subprocess.Popen = lambda argv: Proc()
        it.time.sleep = lambda s: None
        try:
            self.test.alone("/w/b.raw", "/w/vars.fd", "state-erase")
        finally:
            it.subprocess.Popen, it.time.sleep = real, sleep

    def test_the_disk_alone_starts_fedora_first(self):
        fedora = ('BdsDxe: loading Boot0004 "Fedora" from HD(2,GPT,2C35,0x1000,0x100000)/\\EFI\\fedora\\shimx64.efi\n'
                  'BdsDxe: starting Boot0004 "Fedora" from HD(2,GPT,2C35,0x1000,0x100000)/\\EFI\\fedora\\shimx64.efi\n')
        ok = "systemd[1]: Reached target greenboot-success.target - GreenBoot\n"
        self.alone_with(fedora + ok)
        misc = ('BdsDxe: loading Boot0002 "UEFI Misc Device" from PciRoot(0x0)/Pci(0x3,0x0)\n'
                'BdsDxe: failed to load Boot0002 "UEFI Misc Device" from PciRoot(0x0)/Pci(0x3,0x0): Not Found\n')
        with self.assertRaisesRegex(it.Failed, "tried another entry before"):
            self.alone_with(misc + fedora + ok)

    def test_the_disk_alone_boots_with_the_installs_tpm(self):
        started, argvs = [], []

        class Proc:
            def poll(self):
                return 0

            def kill(self):
                pass

            def wait(self):
                pass

        self.test.start_tpm = lambda state: started.append(state) or "/tmp/%s/ctrl.sock" % state
        with open(os.path.join(self.dir, "erase-alone-console.log"), "w", encoding="utf-8"):
            pass
        real = it.subprocess.Popen
        it.subprocess.Popen = lambda argv: argvs.append(argv) or Proc()
        try:
            with self.assertRaisesRegex(it.Failed, "Fedora"):
                self.test.alone("/w/b.raw", "/w/vars.fd", "state-erase")
        finally:
            it.subprocess.Popen = real
        self.assertEqual(started, ["state-erase"])
        self.assertEqual(argvs, [it.disk_argv("/w/b.raw", "/w/vars.fd",
                                              os.path.join(self.dir, "erase-alone-console.log"),
                                              "/tmp/state-erase/ctrl.sock")])

    def test_every_case_runs_no_tpm_included(self):
        names = []
        self.test.case = lambda name, fn: names.append((name, fn.__name__))
        self.assertEqual(self.test.main(), 0)
        self.assertEqual(names, [("wrong number", "wrong_number"), ("no", "answered_no"), ("no TPM", "no_tpm"),
                                 ("erase", "erase")])


class SecureBootAndTpm(unittest.TestCase):
    """S5: every VM boots with Secure Boot on (Microsoft's keys, as a PC ships); a machine's software
    TPM 2.0 keeps its state across that machine's boots."""

    def test_secure_boot_firmware_on_every_boot(self):
        self.assertEqual(it.OVMF_CODE, "/usr/share/OVMF/OVMF_CODE_4M.secboot.fd")
        self.assertEqual(it.OVMF_VARS, "/usr/share/OVMF/OVMF_VARS_4M.ms.fd")
        for a in (it.stick_argv("/w/node.iso", ["/w/a.raw"], "/w/vars.fd", "/w/con.sock"),
                  it.disk_argv("/w/a.raw", "/w/vars.fd", "/w/boot.log", "/tmp/t/ctrl.sock")):
            self.assertEqual(a[a.index("-machine") + 1], "q35,smm=on")
            self.assertEqual(a[a.index("-global") + 1], "driver=cfi.pflash01,property=secure,value=on")
            drives = [a[i + 1] for i, x in enumerate(a) if x == "-drive"]
            self.assertIn("if=pflash,format=raw,unit=0,readonly=on,file=" + it.OVMF_CODE, drives)

    def test_a_tpm_only_when_given(self):
        for a in (it.stick_argv("/w/node.iso", ["/w/a.raw"], "/w/vars.fd", "/w/con.sock", "/tmp/t/ctrl.sock"),
                  it.disk_argv("/w/a.raw", "/w/vars.fd", "/w/boot.log", "/tmp/t/ctrl.sock")):
            chardevs = [a[i + 1] for i, x in enumerate(a) if x == "-chardev"]
            self.assertIn("socket,id=chrtpm,path=/tmp/t/ctrl.sock", chardevs)
            self.assertEqual(a[a.index("-tpmdev") + 1], "emulator,id=tpm0,chardev=chrtpm")
            self.assertIn("tpm-tis,tpmdev=tpm0", [a[i + 1] for i, x in enumerate(a) if x == "-device"])
        for a in (it.stick_argv("/w/node.iso", ["/w/a.raw"], "/w/vars.fd", "/w/con.sock"),
                  it.disk_argv("/w/a.raw", "/w/vars.fd", "/w/boot.log")):
            self.assertNotIn("-tpmdev", a)
            self.assertNotIn("chrtpm", " ".join(a))

    def test_the_console_is_still_the_serial_one_with_a_tpm(self):
        a = it.stick_argv("/w/node.iso", ["/w/a.raw"], "/w/vars.fd", "/w/con.sock", "/tmp/t/ctrl.sock")
        chardevs = [a[i + 1] for i, x in enumerate(a) if x == "-chardev"]
        self.assertIn("socket,id=con,path=/w/con.sock,server=on,wait=off", chardevs)
        self.assertEqual(a[a.index("-serial") + 1], "chardev:con")

    def test_swtpm_a_tpm_2_with_its_state_kept_ending_with_the_vm(self):
        a = it.swtpm_argv("/tmp/rikuri-swtpm-x", "/tmp/rikuri-swtpm-x/ctrl.sock")
        self.assertEqual(a[:3], ["/usr/bin/swtpm", "socket", "--tpm2"])
        self.assertEqual(a[a.index("--tpmstate") + 1], "dir=/tmp/rikuri-swtpm-x")
        self.assertEqual(a[a.index("--ctrl") + 1], "type=unixio,path=/tmp/rikuri-swtpm-x/ctrl.sock")
        self.assertEqual(a[a.index("--log") + 1], "file=/tmp/rikuri-swtpm-x/swtpm.log,level=2")
        self.assertIn("--terminate", a)
        self.assertEqual(it.SWTPM_ROOT, "/tmp")   # Ubuntu's AppArmor profile for swtpm writes only there

    def test_the_kernel_said_secure_boot_was_on(self):
        self.assertTrue(it.secure_boot_said("\x1b[0m[    0.000000] Secure boot enabled\r\n"))
        for text in ("", "[    0.000000] Secure boot disabled\n",
                     "Secure boot enabled\nSecure boot disabled\n", "secure boot enabled\n"):
            with self.subTest(text=text):
                self.assertFalse(it.secure_boot_said(text))


class Prompts(unittest.TestCase):
    def test_the_test_waits_for_the_installers_own_words(self):
        sys.path.insert(0, os.path.join(HERE, os.pardir, "installer"))
        import rikuri_install as ri
        self.assertIs(it.ri, ri)
        for text in (ri.PROMPT, ri.PICK, ri.SEVERAL_DISKS, ri.ERASE_THIS, ri.NOTHING_ERASED, ri.INSTALLED, ri.POWER_OFF):
            self.assertTrue(text.strip())


if __name__ == "__main__":
    unittest.main()
