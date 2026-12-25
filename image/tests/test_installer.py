"""Tests for image/installer/rikuri_install.py, the node's USB installer.

Its rules run here, through a stand-in for the machine: which disk it may
erase (exactly one internal disk, never the stick, a removable, read-only or
USB disk, or zram), the one answer that erases it (`ERASE`), the command that
installs (from the stick's read-only store, offline, with the firmware entry
written: no `--generic-image`), and that every refusal and every failure
erases nothing and waits for power-off. Also what `configure` writes into the
stick at build time (its console, its kernel line, the target name) and what
it refuses, and the installer's Containerfile. The install itself runs only in
CI (image/drill/install_test.py, .github/workflows/image.yml, job install).
No VM, container, disk or network here.
Record: docs/build-records/2026-10-29-install-media.md
"""
from __future__ import annotations

import contextlib
import io
import json
import os
import re
import string
import subprocess
import sys
import struct
import tempfile
import unittest
import uuid
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
INSTALLER = os.path.join(HERE, os.pardir, "installer")
sys.path.insert(0, INSTALLER)
import rikuri_install as ri  # noqa: E402

TARGET = "ghcr.io/rikuripi/rikurinode:44.20261030.1"
IMAGE_ID = "f" * 64


def disk(name, size=1_000_204_886_016, rm=False, ro=False, tran="nvme", model="Samsung SSD 980 1TB",
         serial="S64ANS0T", type_="disk", children=None):
    d = {"name": name, "path": "/dev/" + name, "type": type_, "rm": rm, "ro": ro, "size": size,
         "model": model, "serial": serial, "tran": tran}
    if children:
        d["children"] = children
    return d


def part(name):
    return {"name": name, "path": "/dev/" + name, "type": "part", "rm": False, "ro": False, "size": 1,
            "model": None, "serial": None, "tran": None}


STICK = disk("sda", size=32_000_000_000, rm=True, ro=False, tran="usb", model="SanDisk 3.2Gen1",
             serial="0401", children=[part("sda1"), part("sda2")])
NVME = disk("nvme0n1", children=[part("nvme0n1p1")])
SATA = disk("sdb", tran="sata", model="CT1000MX500SSD1", serial="2201E5F")
EMMC = disk("mmcblk0", size=62_537_072_640, tran=None, model="DA4064", serial="0x1a2b3c4d")   # soldered, as on the N150
ZRAM = disk("zram0", size=8_000_000_000, tran=None, model=None, serial=None)
LOOP = disk("loop0", type_="loop", tran=None)
DVD = disk("sr0", type_="rom", rm=True, ro=True, tran="sata")


def lsblk(*devices):
    return json.dumps({"blockdevices": list(devices)})


def images(*ids):
    return json.dumps([{"Id": i, "Names": ["ghcr.io/rikuripi/rikurinode@sha256:" + "b" * 64]} for i in ids])


CONF = json.dumps({"target": TARGET, "kargs": []})
# The stand-in's random bytes: the recovery passphrase's 32, then the LUKS volume's UUID's 16.
KEY_RAW = bytes(range(32))
UUID_RAW = bytes(range(200, 216))
KEY = ri.recovery_key(KEY_RAW)
VOLUME = ri.luks_uuid(UUID_RAW)


def steps_on(disk, kargs=()):
    """The install's steps on `disk` with the stand-in's passphrase and volume."""
    return ri.install_steps(IMAGE_ID, TARGET, list(kargs), disk, VOLUME, KEY)
# The SecureBoot variable as efivarfs gives it: attributes NV+BS+RT (0x06), then the value.
SB_ON = bytes([6, 0, 0, 0, 1])
SB_OFF = bytes([6, 0, 0, 0, 0])

# The firmware's boot variables as efivarfs gives them, built here from the UEFI 2.10 layout (§3.1.3
# EFI_LOAD_OPTION, §10.3 device path nodes), not from the installer's own code.
VAR_ATTRS = bytes([7, 0, 0, 0])   # NV+BS+RT
ESP_UUID = "2c35b1f0-7e1a-4d4e-9b3c-0a1b2c3d4e5f"      # the new ESP's PARTUUID
OTHER_UUID = "9e1f0c3a-5b2d-4a6e-8c7f-112233445566"   # another disk's ESP


def pci_node():
    return struct.pack("<BBHBB", 1, 1, 6, 0, 0x1d)


def hd_node(guid, number=2):
    return struct.pack("<BBHIQQ16sBB", 4, 1, 42, number, 2048, 1048576, uuid.UUID(guid).bytes_le, 2, 2)


def file_node(path):
    text = (path + "\0").encode("utf-16-le")
    return struct.pack("<BBH", 4, 4, 4 + len(text)) + text


END_NODE = struct.pack("<BBH", 0x7F, 0xFF, 4)


def option(label, nodes, attrs=1, extra=b""):
    paths = b"".join(nodes) + END_NODE
    return VAR_ATTRS + struct.pack("<IH", attrs, len(paths)) + (label + "\0").encode("utf-16-le") + paths + extra


def order(*numbers):
    return VAR_ATTRS + struct.pack("<%dH" % len(numbers), *numbers)


FEDORA = option("Fedora", [hd_node(ESP_UUID), file_node(ri.LOADER)])
USB = option("UEFI: SanDisk 3.2Gen1", [pci_node(), struct.pack("<BBHBB", 3, 5, 6, 1, 0)])   # USB class node
SHELL = option("EFI Internal Shell", [struct.pack("<BBH16s", 4, 6, 20, b"\x01" * 16)])
OTHER_FEDORA = option("Fedora", [hd_node(OTHER_UUID), file_node(ri.LOADER)])


class Firmware:
    """A stand-in for the firmware's boot variables, and what efibootmgr does to them."""

    def __init__(self, entries=None, boot_order=(4, 1, 2), rc=0, keeps_entry=True, keeps_order=True):
        self.entries = {1: USB, 2: SHELL, 4: FEDORA} if entries is None else dict(entries)
        self.order = None if boot_order is None else list(boot_order)
        self.rc, self.keeps_entry, self.keeps_order = rc, keeps_entry, keeps_order
        self.reads = 0

    def vars(self):
        self.reads += 1
        return (None if self.order is None else order(*self.order)), dict(self.entries)

    def run(self, argv):
        """The efibootmgr step `argv` (podman run ... efibootmgr ARGS); its exit code."""
        args = argv[argv.index("efibootmgr") + 1:]
        if self.rc:
            return self.rc
        if args[:1] == ["--create"]:
            number = max(self.entries, default=0) + 1
            if self.keeps_entry:
                self.entries[number] = option(args[args.index("--label") + 1],
                                              [hd_node(ESP_UUID), file_node(args[args.index("--loader") + 1])])
                if self.keeps_order:
                    self.order = [number] + (self.order or [])
        elif args[:1] == ["--bootorder"] and self.keeps_order:
            self.order = [int(n, 16) for n in args[1].split(",")]
        return 0


class Machine:
    """A stand-in for the live system: what it reports, what it is told to do."""

    def __init__(self, devices=(STICK, NVME, ZRAM, LOOP), live="/dev/sda1", answer="ERASE",
                 imgs=(IMAGE_ID,), install_rc=0, conf=CONF, tpm=("2\n", True), sb=SB_ON, typed=(KEY,),
                 firmware=None):
        self.devices, self.live, self.answer, self.imgs = devices, live, answer, imgs
        self.install_rc, self.conf_text = install_rc, conf
        self.firmware = Firmware() if firmware is None else firmware
        self.firmware_steps, self.partuuids = [], []
        self.tpm, self.sb, self.typed = tpm, sb, typed
        self.said, self.installs, self.events, self.storage = [], [], [], None
        self.asked, self.errors, self.checked, self.randoms = [], [], [], []

    def conf(self):
        return self.conf_text

    def write_storage_conf(self, text):
        self.storage = text

    def images(self):
        return images(*self.imgs)

    def lsblk(self):
        return lsblk(*self.devices)

    def live_source(self):
        return self.live

    def _read(self, value):
        if isinstance(value, Exception):
            raise value
        return value

    def tpm_version(self):
        self.checked.append("tpm")
        return self._read(self.tpm[0])

    def tpm_device(self):
        return self._read(self.tpm[1])

    def secure_boot(self):
        self.checked.append("secure boot")
        return self._read(self.sb)

    def say(self, text):
        self.said.append(text)

    def ask(self, prompt):
        self.asked.append(prompt)
        if prompt == ri.TYPE_BACK:   # the recovery passphrase typed back: the answers in turn
            return self.typed[self.asked.count(ri.TYPE_BACK) - 1]
        if isinstance(self.answer, tuple):   # several questions: the answers in turn
            return self.answer[len(self.asked) - 1]
        return self.answer

    def random_bytes(self, n):
        self.randoms.append(n)
        return {32: KEY_RAW, 16: UUID_RAW}[n]

    def wait_enter(self):
        self.events.append("enter")

    def install(self, argv):
        if len(argv) == 1 and "efibootmgr" in argv[0][0]:   # a firmware step, after the install
            self.firmware_steps.append(argv[0])
            return self.firmware.run(argv[0][0])
        self.installs.append(argv)
        return self.install_rc

    def boot_vars(self):
        return self.firmware.vars()

    def partuuid(self, path):
        self.partuuids.append(path)
        return ESP_UUID.upper()   # lsblk's case may differ from the device path's

    def sleep(self, seconds):
        self.events.append("sleep %d" % seconds)

    def reboot(self):
        self.events.append("reboot")

    def poweroff(self):
        self.events.append("poweroff")

    def record_error(self, text):
        self.errors.append(text)

    def text(self):
        return "\n".join(self.said)


class Unexpected(unittest.TestCase):
    """An error the installer does not expect is shown, kept, and ends like every stop."""

    def machine(self):
        m = Machine()
        m.lsblk = lambda: "[]"   # N5: lsblk's JSON not an object; boot_disk raises AttributeError
        return m

    def test_it_is_shown_kept_and_powers_off(self):
        m = self.machine()
        self.assertEqual(ri.guarded(m), 8)
        self.assertIn(ri.UNEXPECTED, m.said)
        self.assertTrue(any(s.strip().startswith("AttributeError:") for s in m.said), m.said)
        self.assertEqual(m.said[-1], ri.POWER_OFF)
        self.assertEqual(m.events[-2:], ["enter", "poweroff"])
        self.assertEqual(len(m.errors), 1)
        self.assertIn("Traceback", m.errors[0])
        self.assertIn("AttributeError", m.errors[0])
        self.assertEqual(m.installs, [])

    def test_it_is_kept_before_it_is_shown(self):
        m = self.machine()
        def say(text):
            if text == ri.TITLE:
                m.said.append(text)
                return
            raise OSError(5, "Input/output error")   # the screen hung up
        m.say = say
        self.assertEqual(ri.guarded(m), 8)            # never raises
        self.assertEqual(len(m.errors), 1)
        self.assertNotIn("poweroff", m.events)        # the unit then fails, and its OnFailure unit shows it

    def test_it_is_kept_before_it_waits_for_enter(self):
        m = self.machine()
        m.record_error = lambda text: m.events.append("kept")
        ri.guarded(m)
        self.assertEqual(m.events, ["kept", "enter", "poweroff"])   # kept even if no one presses Enter

    def test_a_failure_to_keep_it_still_shows_it(self):
        m = self.machine()
        def record_error(text):
            raise OSError(30, "Read-only file system")
        m.record_error = record_error
        self.assertEqual(ri.guarded(m), 8)
        self.assertIn(ri.UNEXPECTED, m.said)
        self.assertEqual(m.events[-2:], ["enter", "poweroff"])

    def test_expected_stops_and_the_install_are_unchanged(self):
        m = Machine(answer="no")
        self.assertEqual(ri.guarded(m), 6)
        self.assertNotIn(ri.UNEXPECTED, m.said)
        self.assertEqual(m.errors, [])
        m = Machine()
        self.assertEqual(ri.guarded(m), 0)
        self.assertEqual(m.events, ["sleep 15", "poweroff"])
        self.assertEqual(m.errors, [])

    def test_the_message_says_what_to_do(self):
        for words in ("unexpected error", "Installing", "nothing was erased", "may be partly erased", "photo"):
            with self.subTest(words=words):
                self.assertIn(words, ri.UNEXPECTED)

    def test_the_kept_error_is_the_one_shown(self):
        d = tempfile.mkdtemp()
        with mock.patch.object(ri, "ERROR_FILE", os.path.join(d, "rikuri-installer", "error.txt")):
            ri.System().record_error("Traceback\nAttributeError: x\n")
            self.assertEqual(ri.read_error(), "Traceback\nAttributeError: x\n")

    def test_the_stick_runs_the_installer_guarded(self):
        with mock.patch.object(ri, "guarded", return_value=8) as g, mock.patch.object(ri.subprocess, "call"):
            self.assertEqual(ri.main([]), 8)
        self.assertIsInstance(g.call_args.args[0], ri.System)

    def test_the_error_file_is_the_installers_own(self):
        self.assertEqual(ri.ERROR_FILE, "/run/rikuri-installer/error.txt")


class ShowFailure(unittest.TestCase):
    """rikuri-installer-failed.service: what the screen shows when the installer's unit failed."""

    def test_it_shows_the_error_and_the_units_log(self):
        journal = "\n".join("line %d" % i for i in range(1, 51)) + "\n"
        text = ri.show_failure("Traceback (most recent call last):\nAttributeError: 'list' object\n", journal)
        self.assertTrue(text.startswith(ri.SHOW_FAILURE + "\n"))
        self.assertIn("AttributeError: 'list' object", text)
        self.assertIn("line 50", text)
        self.assertIn("line %d" % (51 - ri.JOURNAL_LINES), text)
        self.assertNotIn("line %d\n" % (50 - ri.JOURNAL_LINES), text)
        self.assertTrue(text.rstrip().endswith(ri.HOLD_POWER))

    def test_without_an_error_file_it_still_shows_the_log(self):
        text = ri.show_failure("", "Failed to set up standard input: No such device\n")
        self.assertIn(ri.NO_ERROR_FILE, text)
        self.assertIn("Failed to set up standard input", text)

    def test_the_message_says_what_to_do(self):
        for words in ("unexpected error", "Installing", "nothing was erased", "photo"):
            with self.subTest(words=words):
                self.assertIn(words, ri.SHOW_FAILURE)
        self.assertIn("hold the power button", ri.HOLD_POWER)

    def test_the_command_reads_the_file_and_the_units_log(self):
        out = io.StringIO()
        with mock.patch.object(ri, "read_error", return_value="E\n"), \
                mock.patch.object(ri, "unit_journal", return_value="J\n"), contextlib.redirect_stdout(out):
            self.assertEqual(ri.main(["show-failure"]), 0)
        self.assertEqual(out.getvalue(), ri.show_failure("E\n", "J\n"))

    def test_the_units_log_is_the_installers(self):
        with mock.patch.object(ri.subprocess, "run") as run:
            run.return_value.stdout = "J\n"
            self.assertEqual(ri.unit_journal(), "J\n")
        self.assertEqual(run.call_args.args[0],
                         ["journalctl", "-b", "-o", "cat", "--no-pager", "-u", "rikuri-installer.service"])

    def test_a_missing_journal_or_file_is_not_an_error(self):
        with mock.patch.object(ri.subprocess, "run", side_effect=OSError(2, "No such file")):
            self.assertEqual(ri.unit_journal(), "")
        with mock.patch.object(ri, "ERROR_FILE", "/nonexistent/rikuri/error.txt"):
            self.assertEqual(ri.read_error(), "")


class Candidates(unittest.TestCase):
    def names(self, *devices, boot="sda"):
        return [x["name"] for x in ri.candidates(json.loads(lsblk(*devices)), boot)]

    def test_the_one_internal_disk(self):
        self.assertEqual(self.names(STICK, NVME, ZRAM, LOOP, DVD), ["nvme0n1"])

    def test_never_the_stick_even_if_it_looks_internal(self):
        fixed = disk("sda", rm=False, tran="sata", children=[part("sda1")])
        self.assertEqual(self.names(fixed, NVME, boot="sda"), ["nvme0n1"])

    def test_never_removable_read_only_usb_or_zram(self):
        self.assertEqual(self.names(disk("sdc", rm=True, tran="sata"), disk("sdd", ro=True),
                                    disk("sde", tran="usb"), ZRAM, boot="sda"), [])

    def test_lsblk_flags_as_strings_too(self):
        # util-linux before 2.37 writes "0"/"1"; both forms mean the same.
        old = dict(NVME, rm="1")
        self.assertEqual(self.names(old, boot="sda"), [])
        self.assertEqual(self.names(dict(NVME, rm="0", ro="0"), boot="sda"), ["nvme0n1"])

    def test_never_a_disk_with_no_size(self):
        # A card reader's empty slot, a missing medium: lsblk lists it with size 0.
        self.assertEqual(self.names(disk("sdf", size=0), disk("sdg", size=None), boot="sda"), [])
        self.assertEqual(self.names(disk("sdf", size=0), NVME, boot="sda"), ["nvme0n1"])

    def test_two_internal_disks_are_both_candidates(self):
        self.assertEqual(self.names(STICK, NVME, SATA), ["nvme0n1", "sdb"])


class BootDisk(unittest.TestCase):
    def test_the_disk_that_holds_the_live_medium(self):
        tree = json.loads(lsblk(STICK, NVME))
        self.assertEqual(ri.boot_disk(tree, "/dev/sda1"), "sda")
        self.assertEqual(ri.boot_disk(tree, "/dev/sda"), "sda")

    def test_unknown_when_nothing_holds_it(self):
        tree = json.loads(lsblk(STICK, NVME))
        self.assertIsNone(ri.boot_disk(tree, "/dev/sr0"))
        self.assertIsNone(ri.boot_disk(tree, ""))


class Describe(unittest.TestCase):
    def test_model_size_in_gb_serial_and_path(self):
        self.assertEqual(ri.describe(NVME), "Samsung SSD 980 1TB, 1000 GB, serial S64ANS0T (/dev/nvme0n1)")

    def test_missing_model_and_serial_are_said(self):
        self.assertEqual(ri.describe(disk("vda", size=21_474_836_480, model=None, serial=None, tran=None)),
                         "unknown model, 21 GB, no serial (/dev/vda)")


class Picked(unittest.TestCase):
    def test_a_listed_number_is_its_disk(self):
        self.assertEqual(ri.picked("1", 2), 0)
        self.assertEqual(ri.picked(" 2\n", 2), 1)
        self.assertEqual(ri.picked("10", 12), 9)

    def test_anything_else_is_none(self):
        for answer in ("", "\n", "0", "3", "-1", "+1", "1.0", "01", "1 2", "two", "\uff11", "\u0661", None, 1):
            self.assertIsNone(ri.picked(answer, 2), repr(answer))
        for answer in ("1\u0661", "1\uff11", "\u0661\u0661"):   # a non-ASCII digit after an ASCII one
            self.assertIsNone(ri.picked(answer, 20), repr(answer))


class Confirmed(unittest.TestCase):
    def test_only_erase_exactly(self):
        for answer in ("ERASE", "ERASE\n", "  ERASE  "):
            self.assertTrue(ri.confirmed(answer), repr(answer))
        for answer in ("", "\n", "erase", "Erase", "ERASE!", "yes", "y", "ERASE ERASE", "E RASE", None):
            self.assertFalse(ri.confirmed(answer), repr(answer))


class InstallArgv(unittest.TestCase):
    def setUp(self):
        self.argv = ri.install_argv(IMAGE_ID, TARGET, ["console=ttyS0"])

    def test_runs_the_sticks_image_offline_with_the_firmware_entry(self):
        a = self.argv
        self.assertEqual(a[:3], ["podman", "run", "--rm"])
        self.assertIn("--network=none", a)
        self.assertIn("--privileged", a)
        i = a.index(IMAGE_ID)
        self.assertEqual(a[i + 1:i + 4], ["bootc", "install", "to-filesystem"])
        self.assertNotIn("--generic-image", a)   # probe 6d: the disk alone fell to the UEFI shell
        self.assertIn("/sys/firmware/efi/efivars:/sys/firmware/efi/efivars", a)
        self.assertIn("--skip-fetch-check", a)
        self.assertEqual(a[a.index("--target-imgref") + 1], TARGET)
        self.assertEqual(a[a.index("--karg") + 1], "console=ttyS0")
        self.assertEqual(a[-1], "/target")

    def test_bootc_installs_into_the_mounted_filesystems_and_erases_nothing_itself(self):
        mounts = [self.argv[i + 1] for i, x in enumerate(self.argv) if x == "-v"]
        self.assertIn(ri.TARGET_DIR + ":/target", mounts)
        self.assertEqual(ri.TARGET_DIR, "/run/rikuri-installer/target")
        for flag in ("--wipe", "--replace", "to-disk", "--block-setup", "--acknowledge-destructive"):
            self.assertNotIn(flag, self.argv)
        self.assertFalse(any(x.startswith("--replace") for x in self.argv))

    def test_the_sticks_store_is_read_only(self):
        mounts = [self.argv[i + 1] for i, x in enumerate(self.argv) if x == "-v"]
        self.assertIn(ri.STICK_STORE + ":" + ri.STICK_STORE + ":ro", mounts)
        self.assertIn(ri.STORAGE_CONF + ":" + ri.STORAGE_CONF + ":ro", mounts)
        self.assertIn("/run/containers:/run/containers", mounts)

    def test_the_container_sees_the_hosts_processes_and_is_not_confined(self):
        # bootc install needs both, on a live system with SELinux off.
        self.assertIn("--pid=host", self.argv)
        self.assertEqual(self.argv[self.argv.index("--security-opt") + 1], "label=disable")

    def test_no_kargs_on_the_stick(self):
        self.assertNotIn("--karg", ri.install_argv(IMAGE_ID, TARGET, []))


class Partitions(unittest.TestCase):
    """S5 step 2: the installer partitions the disk itself, as bootc install to-disk would with a
    separate /boot, so the next step can put the root filesystem in LUKS."""

    def test_partition_names(self):
        for disk, n, name in (("/dev/sda", 2, "/dev/sda2"), ("/dev/vdb", 4, "/dev/vdb4"),
                              ("/dev/nvme0n1", 2, "/dev/nvme0n1p2"), ("/dev/nvme10n1", 4, "/dev/nvme10n1p4"),
                              ("/dev/mmcblk0", 3, "/dev/mmcblk0p3")):
            with self.subTest(disk=disk):
                self.assertEqual(ri.partition(disk, n), name)

    def test_the_layout_is_bootc_to_disks_with_a_separate_boot(self):
        self.assertEqual(ri.layout(), (
            "label: gpt\n"
            'size=1MiB, bootable, type=21686148-6449-6E6F-744E-656564454649, name="BIOS-BOOT"\n'
            'size=512MiB, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B, name="EFI-SYSTEM"\n'
            'size=510MiB, type=0FC63DAF-8483-4772-8E79-3D69D8477DE4, name="boot"\n'
            'type=4F68BCE3-E8CD-4DB1-96E7-FBCAF984B709, name="root"\n'))

    def test_the_steps_erase_make_and_mount_in_order(self):
        t = ri.TARGET_DIR
        root = "/dev/mapper/luks-" + VOLUME
        self.assertEqual(ri.prepare_steps("/dev/nvme0n1", VOLUME, KEY), [
            (["wipefs", "--all", "/dev/nvme0n1"], None),
            (["sfdisk", "--wipe", "always", "--wipe-partitions", "always", "/dev/nvme0n1"], ri.layout()),
            (["udevadm", "settle"], None),
            (["cryptsetup", "luksFormat", "--type", "luks2", "--batch-mode", "--uuid", VOLUME,
              "--key-file", "-", "/dev/nvme0n1p4"], KEY),
            (["systemd-cryptenroll", "--unlock-key-file=/dev/stdin", "--tpm2-device=auto", "--tpm2-pcrs=",
              "/dev/nvme0n1p4"], KEY),
            (["cryptsetup", "open", "--type", "luks2", "--key-file", "-", "/dev/nvme0n1p4", "luks-" + VOLUME], KEY),
            (["mkfs.fat", "-n", "EFI-SYSTEM", "/dev/nvme0n1p2"], None),
            (["mkfs.ext4", "-q", "-F", "-L", "boot", "/dev/nvme0n1p3"], None),
            (["mkfs.ext4", "-q", "-F", "-O", "verity", "-L", "root", root], None),
            (["mkdir", "-p", t], None),
            (["mount", root, t], None),
            (["mkdir", t + "/boot"], None),
            (["mount", "/dev/nvme0n1p3", t + "/boot"], None),
            (["mkdir", t + "/boot/efi"], None),
        ])

    def test_the_install_is_the_steps_then_bootc_then_unmount_and_close(self):
        steps = steps_on("/dev/vdb", ["console=ttyS0"])
        self.assertEqual(steps[:-3], ri.prepare_steps("/dev/vdb", VOLUME, KEY))
        self.assertEqual(steps[-3], (ri.install_argv(IMAGE_ID, TARGET, [
            "console=ttyS0", "rd.luks.uuid=" + VOLUME, "rd.luks.options=%s=tpm2-device=auto" % VOLUME]), None))
        self.assertEqual(steps[-2], (["umount", "--recursive", ri.TARGET_DIR], None))
        self.assertEqual(steps[-1], (["cryptsetup", "close", "luks-" + VOLUME], None))

    def test_only_the_picked_disk_and_its_volume_are_named(self):
        for argv, _ in steps_on("/dev/vdb"):
            for word in argv:
                if word.startswith("/dev/") and word not in ("/dev:/dev",):
                    self.assertTrue(word.startswith(("/dev/vdb", "/dev/mapper/luks-" + VOLUME)), argv)
            for word in argv:   # the enrolment reads the passphrase from its standard input, the step's
                if word.startswith("--unlock-key-file="):
                    self.assertEqual(word, "--unlock-key-file=/dev/stdin", argv)


class RecoveryPassphrase(unittest.TestCase):
    """S5 step 3 (the owner's answer 3a, 2026-12-07): the root partition is a LUKS2 volume; its
    recovery passphrase is shown once after ERASE, before anything is erased, and the install goes
    on only once it is typed back."""

    def test_systemds_recovery_key_form(self):
        self.assertEqual(ri.recovery_key(bytes(32)), "-".join(["cccccccc"] * 8))
        self.assertEqual(ri.recovery_key(bytes([255] * 32)), "-".join(["vvvvvvvv"] * 8))
        self.assertEqual(ri.recovery_key(bytes([0x01, 0x23, 0x45, 0x67] + [0x89, 0xab, 0xcd, 0xef] + [0] * 24)),
                         "cbdefghi-jklnrtuv-" + "-".join(["cccccccc"] * 6))
        key = ri.recovery_key(KEY_RAW)
        self.assertEqual(len(key), 71)
        self.assertEqual([len(g) for g in key.split("-")], [8] * 8)
        self.assertTrue(set(key) <= set("cbdefghijklnrtuv-"))

    def test_every_byte_counts(self):
        # 256 bits: each of the 32 bytes changes the key, in its own two letters
        base = ri.recovery_key(bytes(32))
        for i in range(32):
            raw = bytearray(32)
            raw[i] = 0x5a
            self.assertNotEqual(ri.recovery_key(bytes(raw)), base, i)

    def test_it_needs_exactly_32_bytes(self):
        for n in (0, 16, 31, 33):
            with self.assertRaises(ValueError):
                ri.recovery_key(bytes(n))

    def test_the_system_draws_from_secrets(self):
        with mock.patch.object(ri.secrets, "token_bytes", return_value=b"x" * 32) as drawn:
            self.assertEqual(ri.System().random_bytes(32), b"x" * 32)
        drawn.assert_called_once_with(32)

    def test_the_volume_is_a_fresh_version_4_uuid(self):
        self.assertEqual(ri.luks_uuid(UUID_RAW), str(ri.uuid.UUID(bytes=UUID_RAW, version=4)))
        self.assertEqual(ri.uuid.UUID(VOLUME).version, 4)
        self.assertNotEqual(ri.luks_uuid(bytes(16)), ri.luks_uuid(bytes([1] * 16)))

    def test_typed_back(self):
        self.assertTrue(ri.typed_back(KEY, KEY))
        self.assertTrue(ri.typed_back("  " + KEY.upper() + "\n", KEY))
        for answer in ("", "\n", KEY[:-1], KEY + "c", KEY.replace("-", ""), KEY.replace("-", " "),
                       KEY[1:] + KEY[0], None, b"x"):
            self.assertFalse(ri.typed_back(answer, KEY), repr(answer))

    def test_shown_once_after_erase_before_anything_is_erased(self):
        m = Machine()
        self.assertEqual(ri.run(m), 0)
        self.assertEqual(m.asked, [ri.PROMPT, ri.TYPE_BACK])
        shown = m.said.index("  " + KEY)
        self.assertEqual(m.said[shown - 1], ri.RECOVERY)
        self.assertLess(m.said.index(ri.ERASE_THIS), shown)
        self.assertLess(shown, m.said.index(ri.INSTALLING))
        self.assertEqual(sum(KEY in s for s in m.said), 1)       # once
        self.assertEqual(m.randoms, [32, 16])
        self.assertEqual(m.installs, [steps_on("/dev/nvme0n1")])

    def test_a_wrong_answer_asks_again(self):
        m = Machine(typed=(KEY[:-1] + "d", "no", KEY))
        self.assertEqual(ri.run(m), 0)
        self.assertEqual(m.asked, [ri.PROMPT, ri.TYPE_BACK, ri.TYPE_BACK, ri.TYPE_BACK])
        self.assertEqual(m.said.count(ri.NO_MATCH), 2)
        self.assertEqual(sum(KEY in s for s in m.said), 1)       # never shown again
        self.assertEqual(len(m.installs), 1)

    def test_enter_alone_stops_with_nothing_erased(self):
        for typed in (("",), ("\n",), ("  ",), ("wrong", ""), (None,)):
            with self.subTest(typed=typed):
                m = Machine(typed=typed)
                self.assertEqual(ri.run(m), 11)
                self.assertEqual(m.installs, [])
                self.assertIn(ri.NOTHING_ERASED, m.said)
                self.assertNotIn(ri.INSTALLING, m.said)
                self.assertEqual(m.events, ["enter", "poweroff"])

    def test_no_passphrase_unless_erase(self):
        m = Machine(answer="no")
        ri.run(m)
        self.assertEqual(m.randoms, [])
        self.assertNotIn(ri.RECOVERY, m.said)
        self.assertNotIn(ri.TYPE_BACK, m.asked)

    def test_the_passphrase_is_only_ever_a_steps_input(self):
        steps = steps_on("/dev/nvme0n1")
        given = [argv for argv, stdin in steps if stdin == KEY]
        self.assertEqual([argv[:2] for argv in given],
                         [["cryptsetup", "luksFormat"], ["systemd-cryptenroll", "--unlock-key-file=/dev/stdin"],
                          ["cryptsetup", "open"]])
        for argv, stdin in steps:
            self.assertFalse(any(KEY in word or KEY.replace("-", "") in word for word in argv), argv)
            self.assertNotEqual(stdin, KEY + "\n")   # cryptsetup's --key-file - would keep the newline

    def test_the_failure_paths_never_keep_it(self):
        m = Machine(install_rc=1)
        self.assertEqual(ri.run(m), 7)
        self.assertEqual(m.errors, [])
        m = Machine()
        def boom(_steps):
            raise RuntimeError("the install broke")
        m.install = boom
        self.assertEqual(ri.guarded(m), 8)
        self.assertEqual(len(m.errors), 1)
        self.assertNotIn(KEY, m.errors[0])

    def test_the_kargs_open_the_volume_with_the_tpm(self):
        self.assertEqual(ri.luks_kargs(VOLUME), ["rd.luks.uuid=" + VOLUME,
                                                 "rd.luks.options=" + VOLUME + "=tpm2-device=auto"])

    def test_sealed_to_the_tpm_with_no_pcr(self):
        # Owner, 2026-12-07, option 1: the installer seals without checking the boot state (no PCR,
        # so nothing the stick measured enters the seal); the first boot re-seals to PCR 7 (step 4).
        self.assertEqual(ri.seal_argv("/dev/vdb4"), ["systemd-cryptenroll", "--unlock-key-file=/dev/stdin",
                                                    "--tpm2-device=auto", "--tpm2-pcrs=", "/dev/vdb4"])
        steps = ri.prepare_steps("/dev/vdb", VOLUME, KEY)
        sealed = steps.index((ri.seal_argv("/dev/vdb4"), KEY))
        formatted = next(i for i, (argv, _) in enumerate(steps) if argv[:2] == ["cryptsetup", "luksFormat"])
        opened = next(i for i, (argv, _) in enumerate(steps) if argv[:2] == ["cryptsetup", "open"])
        self.assertLess(formatted, sealed)
        self.assertLess(sealed, opened)
        self.assertFalse(any("luksAddKey" in argv or "/dev/null" in argv for argv, _ in steps))

    def test_the_words(self):
        for words in ("recovery passphrase", "Write it down", "only this once", "firmware", "moved",
                      "Nothing has been erased yet"):
            self.assertIn(words, ri.RECOVERY)
        self.assertIn("Enter alone to stop", ri.TYPE_BACK)
        self.assertIn("type it again", ri.NO_MATCH)


class SystemInstall(unittest.TestCase):
    """The live system runs each step in turn and stops at the first that fails."""

    def run_steps(self, codes, steps=None):
        seen = []

        def record(argv, **kw):
            seen.append((argv, kw))
            rc = codes[len(seen) - 1]
            if isinstance(rc, Exception):
                raise rc
            return mock.Mock(returncode=rc)
        steps = steps or [(["a"], None), (["b"], "table\n"), (["c"], None)]
        with mock.patch.object(ri.subprocess, "run", side_effect=record):
            rc = ri.System().install(steps)
        return rc, seen

    def test_all_steps_run_in_order(self):
        rc, seen = self.run_steps([0, 0, 0])
        self.assertEqual(rc, 0)
        self.assertEqual([argv for argv, _ in seen], [["a"], ["b"], ["c"]])

    def test_the_first_failure_ends_it_with_its_code(self):
        rc, seen = self.run_steps([0, 3, 0])
        self.assertEqual(rc, 3)
        self.assertEqual([argv for argv, _ in seen], [["a"], ["b"]])

    def test_a_tool_that_cannot_start_ends_it(self):
        rc, seen = self.run_steps([FileNotFoundError(2, "no sfdisk"), 0, 0])
        self.assertEqual(rc, 127)
        self.assertEqual(len(seen), 1)

    def test_a_step_reads_its_input_or_nothing_never_the_console(self):
        _, seen = self.run_steps([0, 0, 0])
        self.assertIs(seen[0][1].get("stdin"), ri.subprocess.DEVNULL)
        self.assertNotIn("input", seen[0][1])
        self.assertEqual(seen[1][1].get("input"), "table\n")
        self.assertNotIn("stdin", seen[1][1])
        for _, kw in seen:
            self.assertEqual(kw["env"]["CONTAINERS_STORAGE_CONF"], ri.STORAGE_CONF)

    def test_bootc_reads_the_installers_storage_file(self):
        # Podman 6.1.3 (Fedora 45) leaves /etc/containers/storage.conf unread (probe f45-podman, run 2),
        # so the file is named to podman, and to bootc inside the container, by the variable.
        a = ri.install_argv(IMAGE_ID, TARGET, [])
        envs = [a[i + 1] for i, x in enumerate(a) if x == "-e"]
        self.assertEqual(envs, ["CONTAINERS_STORAGE_CONF=" + ri.STORAGE_CONF])
        self.assertLess(a.index("-e"), a.index(IMAGE_ID))


class StorageConf(unittest.TestCase):
    def test_podmans_store_in_memory_the_sticks_read_only_beside_it(self):
        text = ri.storage_conf()
        self.assertIn('graphroot = "/run/containers/storage"', text)
        self.assertIn('additionalimagestores = ["/var/lib/containers/storage"]', text)
        self.assertIn('driver = "overlay"', text)

    def test_the_file_is_the_installers_own_not_fedoras(self):
        # Fedora 45 reads /usr/share/containers/storage.conf.d and ignores this name; a path of the
        # installer's own cannot be mistaken for, or merged with, Fedora's.
        self.assertEqual(ri.STORAGE_CONF, "/run/rikuri-installer/storage.conf")


class SystemPodman(unittest.TestCase):
    """The live system's own podman calls name the installer's storage file."""

    def calls(self):
        seen = []

        def record(argv, **kw):
            seen.append((argv, kw))
            return mock.Mock(returncode=0, stdout="[]")
        with mock.patch.object(ri.subprocess, "run", side_effect=record), \
                mock.patch.object(ri.subprocess, "call", side_effect=lambda argv, **kw: record(argv, **kw).returncode):
            ri.System().images()
            ri.System().install([(["podman", "run", "--rm", IMAGE_ID], None)])
        return seen

    def test_images_and_the_install_read_the_installers_storage_file(self):
        seen = self.calls()
        self.assertEqual([argv[0] for argv, _ in seen], ["podman", "podman"])
        for argv, kw in seen:
            with self.subTest(argv=argv[:2]):
                env = kw.get("env")
                self.assertIsNotNone(env)
                self.assertEqual(env["CONTAINERS_STORAGE_CONF"], ri.STORAGE_CONF)
                self.assertEqual(env.get("PATH"), os.environ.get("PATH"))


class Run(unittest.TestCase):
    def test_erase_installs_on_the_one_disk_then_powers_off(self):
        m = Machine()
        self.assertEqual(ri.run(m), 0)
        self.assertEqual(len(m.installs), 1)
        self.assertEqual(m.installs[0], steps_on("/dev/nvme0n1"))
        self.assertIn(ri.describe(NVME), m.text())
        self.assertEqual(m.said[-1], ri.INSTALLED)
        self.assertEqual(m.events, ["sleep 15", "poweroff"])   # never a restart, so never into the stick again
        self.assertEqual(m.storage, ri.storage_conf())

    def test_the_installed_message_says_what_to_do(self):
        for words in ("installed", "powers off in 15 seconds", "remove the USB stick", "press the power button",
                      # Owner directive 11 (2026-12-11): one line on what the screen shows after the restart.
                      "its screen shows everything needed to set it up"):
            with self.subTest(words=words):
                self.assertIn(words, ri.INSTALLED)

    def test_the_stick_never_restarts_the_machine(self):
        self.assertFalse(hasattr(ri.System, "reboot"))

    def test_it_asks_once_after_naming_the_disk(self):
        m = Machine()
        ri.run(m)
        self.assertEqual(m.asked, [ri.PROMPT, ri.TYPE_BACK])
        self.assertLess(m.said.index(next(s for s in m.said if ri.describe(NVME) in s)), len(m.said))

    def refused(self, m, message, installs=0):
        rc = ri.run(m)
        self.assertNotEqual(rc, 0)
        self.assertEqual(len(m.installs), installs, "nothing erased, or only by the one failed install")
        self.assertIn(message, m.text())
        self.assertIn(ri.POWER_OFF, m.text())
        self.assertEqual(m.events[-2:], ["enter", "poweroff"])
        self.assertNotIn("reboot", m.events)
        return rc

    def test_any_other_answer_erases_nothing(self):
        for answer in ("", "no", "erase", "ERASE!"):
            m = Machine(answer=answer)
            self.refused(m, ri.NOTHING_ERASED)

    def test_no_internal_disk(self):
        m = Machine(devices=(STICK, ZRAM))
        self.refused(m, ri.NO_DISK)
        self.assertEqual(m.asked, [])

    def test_several_internal_disks_are_listed_by_number(self):
        m = Machine(devices=(STICK, EMMC, NVME), answer=("", ))
        ri.run(m)
        self.assertIn(ri.SEVERAL_DISKS, m.said)
        self.assertIn("  1) " + ri.describe(EMMC), m.said)
        self.assertIn("  2) " + ri.describe(NVME), m.said)
        self.assertNotIn(ri.describe(STICK), m.text())
        self.assertEqual(m.asked, [ri.PICK])

    def test_the_picked_disk_alone_is_named_then_erase_is_asked(self):
        m = Machine(devices=(STICK, EMMC, NVME), answer=("2", "ERASE"))
        self.assertEqual(ri.run(m), 0)
        self.assertEqual(m.asked, [ri.PICK, ri.PROMPT, ri.TYPE_BACK])
        self.assertEqual(m.installs, [steps_on("/dev/nvme0n1")])
        after = m.said[m.said.index(ri.ERASE_THIS):]
        self.assertIn("  " + ri.describe(NVME), after)
        self.assertNotIn(ri.describe(EMMC), "\n".join(after))
        m = Machine(devices=(STICK, EMMC, NVME), answer=("1", "ERASE"))
        ri.run(m)
        self.assertEqual(m.installs[0], steps_on("/dev/mmcblk0"))

    def test_a_pick_still_needs_erase(self):
        for word in ("", "no", "erase", "2"):
            m = Machine(devices=(STICK, EMMC, NVME), answer=("2", word))
            self.refused(m, ri.NOTHING_ERASED)
            self.assertEqual(m.asked, [ri.PICK, ri.PROMPT])

    def test_anything_but_a_listed_number_erases_nothing(self):
        for pick in ("", "0", "3", "-1", "+1", "1.0", "01", "1 2", "12", "one", "ERASE", "\uff12", "\u0662"):
            m = Machine(devices=(STICK, EMMC, NVME), answer=(pick, "ERASE"))
            self.refused(m, ri.NOTHING_ERASED)
            self.assertEqual(m.asked, [ri.PICK], repr(pick))   # ERASE is never asked

    def test_the_stick_cannot_be_found(self):
        m = Machine(live="/dev/sr0")
        self.refused(m, ri.NO_STICK)
        self.assertEqual(m.asked, [])

    def test_not_exactly_one_image_on_the_stick(self):
        for imgs in ((), (IMAGE_ID, "e" * 64)):
            m = Machine(imgs=imgs)
            self.refused(m, ri.DAMAGED)
            self.assertEqual(m.asked, [])

    def test_a_bad_config_is_a_damaged_stick(self):
        for conf in ("", "{", json.dumps({"target": "quay.io/x/y:1", "kargs": []}),
                     json.dumps({"target": TARGET, "kargs": ["init=/bin/sh"]}),
                     json.dumps({"kargs": []}), json.dumps({"target": TARGET}),   # a key missing
                     "[]", "null", '"text"',                                      # not an object
                     json.dumps({"target": 5, "kargs": []}), json.dumps({"target": None, "kargs": []})):
            m = Machine(conf=conf)
            self.refused(m, ri.DAMAGED)

    def test_a_tool_that_fails_is_a_refusal_not_a_crash(self):
        fail = subprocess.CalledProcessError(1, "tool")
        for method, message in (("images", ri.DAMAGED), ("write_storage_conf", ri.DAMAGED), ("conf", ri.DAMAGED),
                                ("lsblk", ri.NO_STICK), ("live_source", ri.NO_STICK)):
            for error in (fail, OSError("gone")):
                m = Machine()
                def raises(*_, error=error):
                    raise error
                setattr(m, method, raises)
                self.refused(m, message)
                self.assertEqual(m.asked, [])

    def test_output_it_cannot_read_is_a_refusal_not_a_crash(self):
        m = Machine()
        m.lsblk = lambda: "not json"
        self.refused(m, ri.NO_STICK)
        m = Machine()
        m.images = lambda: "not json"
        self.refused(m, ri.DAMAGED)

    def test_a_failed_install_says_so_and_waits(self):
        m = Machine(install_rc=1)
        self.refused(m, ri.FAILED, installs=1)


class TpmAndSecureBoot(unittest.TestCase):
    """S5 (owner, 2026-12-06 and 2026-12-07): the node's disk is to be locked with LUKS, sealed to the
    TPM and the Secure Boot state, so the installer refuses a machine without a usable TPM 2.0
    (answer 4a) or with Secure Boot off (answers 1a, 2), before it names any disk."""

    def run_on(self, **kw):
        m = Machine(**kw)
        listed = []
        lsblk = m.lsblk
        m.lsblk = lambda: listed.append("lsblk") or lsblk()
        return ri.run(m), m, listed

    def assert_refused(self, rc, m, listed, code, line, checked):
        self.assertEqual(rc, code)
        self.assertEqual(m.said, [ri.TITLE, line, ri.POWER_OFF])
        self.assertEqual(m.installs, [])
        self.assertEqual(m.asked, [])          # nothing named, nothing asked
        self.assertEqual(listed, [])           # not even the disks were read
        self.assertEqual(m.events, ["enter", "poweroff"])
        self.assertEqual(m.checked, checked)

    def test_a_usable_tpm_and_secure_boot_on_install(self):
        rc, m, listed = self.run_on()
        self.assertEqual(rc, 0)
        self.assertEqual(m.checked, ["tpm", "secure boot"])
        self.assertEqual(listed, ["lsblk"])
        self.assertEqual(len(m.installs), 1)

    def test_no_tpm_2_is_refused_before_any_disk(self):
        for tpm in (("1\n", True), ("2\n", False), ("20\n", True), ("", True), ("2\n", None),
                    (FileNotFoundError(2, "No such file"), True), ("2\n", PermissionError(13, "denied"))):
            with self.subTest(tpm=tpm):
                rc, m, listed = self.run_on(tpm=tpm)
                self.assert_refused(rc, m, listed, 9, ri.NO_TPM, ["tpm"])

    def test_secure_boot_off_or_unreadable_is_refused_before_any_disk(self):
        for sb in (SB_OFF, bytes([6, 0, 0, 0, 2]), b"\x01", bytes([6, 0, 0, 1]), SB_ON + b"\x00", b"",
                   "\x06\x00\x00\x00\x01", None, FileNotFoundError(2, "No such file")):
            with self.subTest(sb=sb):
                rc, m, listed = self.run_on(sb=sb)
                self.assert_refused(rc, m, listed, 10, ri.NO_SECURE_BOOT, ["tpm", "secure boot"])

    def test_the_tpm_is_asked_first(self):
        rc, m, listed = self.run_on(tpm=("1\n", True), sb=SB_OFF)
        self.assert_refused(rc, m, listed, 9, ri.NO_TPM, ["tpm"])

    def test_a_damaged_stick_is_said_before_either(self):
        m = Machine(imgs=(), tpm=("1\n", True), sb=SB_OFF)
        self.assertEqual(ri.run(m), 2)
        self.assertEqual(m.checked, [])
        self.assertIn(ri.DAMAGED, m.said)

    def test_secure_boot_on(self):
        self.assertTrue(ri.secure_boot_on(SB_ON))
        self.assertTrue(ri.secure_boot_on(bytes([7, 0, 0, 0, 1])))   # the attributes do not matter
        for data in (SB_OFF, bytes([6, 0, 0, 0, 2]), bytes([6, 0, 0, 0]), SB_ON + b"\x01", b"", None,
                     "\x06\x00\x00\x00\x01", bytearray(SB_ON), [6, 0, 0, 0, 1]):
            with self.subTest(data=data):
                self.assertFalse(ri.secure_boot_on(data))

    def test_tpm2_usable(self):
        self.assertTrue(ri.tpm2_usable("2\n", True))
        self.assertTrue(ri.tpm2_usable("2", True))
        for version, device in (("2\n", False), ("2\n", 1), ("2\n", None), ("1\n", True), ("20", True),
                                ("", True), (None, True), (2, True), (b"2", True)):
            with self.subTest(version=version, device=device):
                self.assertFalse(ri.tpm2_usable(version, device))

    def test_the_messages_erase_nothing_and_say_how_to_turn_it_on(self):
        for line in (ri.NO_TPM, ri.NO_SECURE_BOOT):
            self.assertIn(ri.NOTHING_ERASED, line)
            self.assertIn("firmware settings", line)
            self.assertIn("start again from the stick", line)
        for word in ("TPM 2.0", "PTT", "fTPM", "Enabled"):
            self.assertIn(word, ri.NO_TPM)
        for word in ("CSM", "Disabled", "Secure Boot to Enabled"):
            self.assertIn(word, ri.NO_SECURE_BOOT)

    def test_the_stick_reads_the_kernels_tpm_and_the_firmwares_variable(self):
        self.assertEqual(ri.SECURE_BOOT_VAR,
                         "/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c")
        self.assertEqual(ri.TPM_VERSION, "/sys/class/tpm/tpm0/tpm_version_major")
        self.assertEqual(ri.TPM_DEVICE, "/dev/tpmrm0")
        s = ri.System()
        with mock.patch("builtins.open", mock.mock_open(read_data=SB_ON)) as o:
            self.assertEqual(s.secure_boot(), SB_ON)
        o.assert_called_once_with(ri.SECURE_BOOT_VAR, "rb")
        with mock.patch("builtins.open", mock.mock_open(read_data="2\n")) as o:
            self.assertEqual(s.tpm_version(), "2\n")
        self.assertEqual(o.call_args.args, (ri.TPM_VERSION,))
        for there in (True, False):
            with mock.patch("os.path.exists", return_value=there) as e:
                self.assertIs(s.tpm_device(), there)
            e.assert_called_once_with(ri.TPM_DEVICE)


class LoadConf(unittest.TestCase):
    def test_target_and_kargs(self):
        self.assertEqual(ri.load_conf(json.dumps({"target": TARGET, "kargs": ["console=ttyS0"]})),
                         (TARGET, ["console=ttyS0"]))

    def test_refuses_another_repository_or_a_moving_name(self):
        # Same length as the repository, so only the name check refuses them (mutant "target: any repo").
        for target in ("quay.io/rikuripi/rikurinode:44.1", "ghcr.io/rikuripi/rikurinodf:44.1",
                       "ghcr.io/rikuripi/other:1", "ghcr.io/rikuripi/rikurinode", "ghcr.io/rikuripi/rikurinode:",
                       "ghcr.io/rikuripi/rikurinode:a b", "docker://ghcr.io/rikuripi/rikurinode:1",
                       "ghcr.io/rikuripi/rikurinode:latest",
                       "ghcr.io/rikuripi/rikurinodeX1", "ghcr.io/rikuripi/rikurinode1:44.1"):   # another repository
            with self.assertRaises(ValueError, msg=target):
                ri.load_conf(json.dumps({"target": target, "kargs": []}))

    def tag(self, tag):
        return ri.load_conf(json.dumps({"target": ri.REPO + ":" + tag, "kargs": []}))

    def test_a_tag_without_a_number_floats(self):
        # AGENTS.md, "Never in git": latest, stable, lts and other tags without a number float.
        for tag in ("latest", "stable", "lts", "Latest", "edge", "main", "install-test", "rc", "_", "a.b-c"):
            with self.assertRaises(ValueError, msg=tag):
                self.tag(tag)

    def test_fixed_tags_are_accepted(self):
        # The number may be anywhere in the tag.
        for tag in ("44.20261030.1", "44", "install-test-1", "v1", "_1", "1" * 128, "1a", "44.1-rc", "a1b"):
            self.assertEqual(self.tag(tag)[0], ri.REPO + ":" + tag)

    def test_every_ascii_character_and_every_digit(self):
        # Verifier pass 3: cases chosen one by one kept missing variants of this rule, so all are tried.
        first = string.ascii_letters + string.digits + "_"
        rest = first + ".-"
        for c in map(chr, range(128)):
            for tag, allowed in ((c + "1", c in first), ("1" + c, c in rest), ("1" + c + "1", c in rest),
                                 (c, c in string.digits)):
                if allowed:
                    self.assertEqual(self.tag(tag)[0], ri.REPO + ":" + tag)
                else:
                    with self.assertRaises(ValueError, msg=repr(tag)):
                        self.tag(tag)
        for d in string.digits:
            for tag in (d, "v" + d, "a" + d + "b"):
                self.assertEqual(self.tag(tag)[0], ri.REPO + ":" + tag)
        for c in string.ascii_letters + "_":
            with self.assertRaises(ValueError, msg=c):
                self.tag("a" + c + "b")   # no number

    def test_a_tag_is_what_a_registry_accepts(self):
        for tag in (".1", "-1", "1/2", "1@2", "1:2", "1 2", "1" * 129, "1\n", "\u0661",
                    "\u00e91", "1\u00e9", "\u0661" + "1", "1\u0661"):   # not ASCII, first or later
            with self.assertRaises(ValueError, msg=tag):
                self.tag(tag)

    def test_refuses_any_karg_but_the_serial_console(self):
        for kargs in (["init=/bin/sh"], ["console=ttyS0", "console=ttyS0"], "console=ttyS0"):
            with self.assertRaises(ValueError, msg=kargs):
                ri.load_conf(json.dumps({"target": TARGET, "kargs": kargs}))


class Configure(unittest.TestCase):
    def files(self, console, target=TARGET):
        root = tempfile.mkdtemp()
        ri.configure(console, target, root)
        out = {}
        for dirpath, _, names in os.walk(root):
            for n in names:
                p = os.path.join(dirpath, n)
                with open(p, encoding="utf-8") as f:
                    out[os.path.relpath(p, root)] = f.read()
        return out

    def test_the_published_stick_uses_the_screen_and_adds_no_karg(self):
        f = self.files("tty1")
        iso = f["usr/lib/image-builder/bootc/iso.yaml"]
        self.assertIn('label: "RIKURI-NODE"', iso)
        line = re.search(r'linux: "([^"]+)"', iso).group(1)
        self.assertEqual(line.split(), ["/images/pxeboot/vmlinuz", "root=live:CDLABEL=RIKURI-NODE", "rd.live.image",
                                        "selinux=0", "rd.emergency=poweroff", "console=tty0", "quiet"])
        self.assertIn('initrd: "/images/pxeboot/initrd.img"', iso)
        self.assertNotIn("${", iso)   # probe 6: v87 fills no ${...}
        self.assertIn("TTYPath=/dev/tty1", f["usr/lib/systemd/system/rikuri-installer.service"])
        self.assertEqual(json.loads(f["usr/lib/rikuri-installer/installer.json"]), {"target": TARGET, "kargs": []})

    def test_cis_stick_uses_the_serial_console(self):
        f = self.files("ttyS0")
        line = re.search(r'linux: "([^"]+)"', f["usr/lib/image-builder/bootc/iso.yaml"]).group(1)
        self.assertEqual(line.split()[-1], "console=ttyS0")
        self.assertNotIn("quiet", line)
        self.assertIn("TTYPath=/dev/ttyS0", f["usr/lib/systemd/system/rikuri-installer.service"])
        self.assertEqual(json.loads(f["usr/lib/rikuri-installer/installer.json"])["kargs"], ["console=ttyS0"])

    def test_the_unit_owns_its_console(self):
        unit = self.files("tty1")["usr/lib/systemd/system/rikuri-installer.service"]
        self.assertIn("StandardInput=tty", unit)
        self.assertIn("StandardOutput=tty", unit)
        self.assertIn("TTYReset=yes", unit)
        self.assertIn("TTYVHangup=yes", unit)
        self.assertIn("ExecStart=/usr/bin/python3 -I /usr/lib/rikuri-installer/rikuri_install.py", unit)
        self.assertIn("WantedBy=multi-user.target", unit)

    def test_a_failed_installer_starts_the_unit_that_shows_why(self):
        for console in ("tty1", "ttyS0"):
            with self.subTest(console=console):
                f = self.files(console)
                installer = f["usr/lib/systemd/system/rikuri-installer.service"]
                self.assertIn("\nOnFailure=rikuri-installer-failed.service\n", installer)
                self.assertLess(installer.index("OnFailure="), installer.index("[Service]"))   # in [Unit], or ignored
                shown = f["usr/lib/systemd/system/rikuri-installer-failed.service"]
                self.assertIn("ExecStart=/usr/bin/python3 -I /usr/lib/rikuri-installer/rikuri_install.py show-failure\n",
                              shown)
                # /dev/console needs no TTY set up, so it shows even when the installer's own TTY failed
                self.assertIn("StandardOutput=journal+console\n", shown)
                self.assertIn("StandardError=journal+console\n", shown)
                for absent in ("StandardInput=tty", "TTYPath", "TTYReset", "TTYVHangup", "OnFailure", "WantedBy",
                               "DefaultDependencies"):
                    self.assertNotIn(absent, shown)   # it reads nothing, keeps the screen, starts only on failure

    def test_refuses_another_console_or_target(self):
        for console in ("tty2", "ttyS1", "", "tty1 quiet"):
            with self.assertRaises(ValueError, msg=console):
                ri.configure(console, TARGET, tempfile.mkdtemp())
        with self.assertRaises(ValueError):
            ri.configure("tty1", "ghcr.io/rikuripi/rikurinode:latest", tempfile.mkdtemp())


class Containerfile(unittest.TestCase):
    def setUp(self):
        with open(os.path.join(INSTALLER, "Containerfile"), encoding="utf-8") as f:
            self.text = f.read()
        with open(os.path.join(HERE, os.pardir, "Containerfile"), encoding="utf-8") as f:
            self.node = f.read()

    def test_the_nodes_own_pinned_base(self):
        base = re.findall(r"(?m)^FROM (\S+)", self.text)
        # The node's last stage is its base; the stages before it only build the
        # setup pages (5c.3a: docs/build-records/2026-11-11-5c3a-ui-pipeline.md)
        # and the control plane (docs/build-records/2026-11-06-5c1-control-plane-on-node.md).
        node = re.findall(r"(?m)^FROM (\S+)", self.node)
        self.assertEqual(len(node), 3, node)
        self.assertRegex(node[0], r"^docker\.io/library/node:")
        self.assertRegex(node[1], r"^docker\.io/library/rust:")
        self.assertEqual(base, node[-1:])
        self.assertRegex(base[0], r"@sha256:[0-9a-f]{64}$")

    def test_the_live_module_and_the_iso_tools(self):
        for pkg in ("dracut-live", "squashfs-tools", "xorriso", "isomd5sum", "grub2-efi-x64-cdboot", "python3"):
            self.assertRegex(self.text, r"dnf install [^\n]*\b%s\b" % re.escape(pkg))
        self.assertIn("dmsquash-live", self.text)

    def test_configured_from_the_build_arguments(self):
        self.assertIn("ARG CONSOLE", self.text)
        self.assertIn("ARG TARGET", self.text)
        self.assertIn('rikuri_install.py configure --console "$CONSOLE" --target "$TARGET" --root /', self.text)
        self.assertIn("systemctl enable rikuri-installer.service", self.text)

    def test_no_logins_and_no_network_on_the_stick(self):
        mask = " ".join(re.findall(r"systemctl mask ([^\n&|]+)", self.text))
        for unit in ("getty@tty1.service", "autovt@tty1.service", "kmsconvt@tty1.service", "serial-getty@ttyS0.service",
                     "sshd.service", "sshd.socket", "NetworkManager.service"):
            self.assertIn(unit, mask.split(), unit)


class BootVariables(unittest.TestCase):
    """The firmware's BootOrder and Boot#### variables, read as efivarfs gives them."""

    def test_boot_order(self):
        self.assertEqual(ri.boot_order(order(4, 1, 0x2001)), [4, 1, 0x2001])
        self.assertEqual(ri.boot_order(order()), [])
        self.assertEqual(ri.boot_order(None), [])   # no BootOrder at all: a firmware may have none

    def test_a_malformed_boot_order_is_refused(self):
        for data in (b"", b"\x07\x00\x00", VAR_ATTRS + b"\x04", "text"):
            with self.subTest(data=data), self.assertRaises(ValueError):
                ri.boot_order(data)

    def test_the_node_entry(self):
        self.assertEqual(ri.load_option(FEDORA), ("Fedora", True, ESP_UUID, ri.LOADER))

    def test_after_other_nodes_and_with_optional_data(self):
        data = option("Fedora", [pci_node(), hd_node(ESP_UUID, 1), file_node(ri.LOADER)], extra=b"\x01\x02\x03")
        self.assertEqual(ri.load_option(data), ("Fedora", True, ESP_UUID, ri.LOADER))

    def test_an_inactive_entry_and_one_with_no_disk(self):
        self.assertEqual(ri.load_option(option("Fedora", [hd_node(ESP_UUID), file_node(ri.LOADER)], attrs=0))[1],
                         False)
        self.assertEqual(ri.load_option(option("Fedora", [hd_node(ESP_UUID), file_node(ri.LOADER)], attrs=9))[1],
                         True)
        self.assertEqual(ri.load_option(USB), ("UEFI: SanDisk 3.2Gen1", True, None, None))

    def test_a_mbr_partition_has_no_guid(self):
        mbr = struct.pack("<BBHIQQ16sBB", 4, 1, 42, 1, 2048, 1048576, b"\x11" * 16, 1, 1)
        self.assertEqual(ri.load_option(option("Old", [mbr, file_node(ri.LOADER)]))[2], None)
        odd = struct.pack("<BBHIQQ16sBB", 4, 1, 42, 1, 2048, 1048576, b"\x11" * 16, 1, 2)   # MBR format, GUID type
        self.assertEqual(ri.load_option(option("Odd", [odd, file_node(ri.LOADER)]))[2], None)

    def test_a_malformed_entry_is_refused(self):
        good = FEDORA
        for data in (b"", good[:9], good[:-3], good[:4] + good[4:8] + b"\xff\xff" + good[10:],
                     option("Fedora", [struct.pack("<BBH", 4, 1, 2)]),                # a node shorter than its header
                     option("Fedora", [struct.pack("<BBH", 4, 1, 200)]),              # a node past the list
                     option("Fedora", [struct.pack("<BBH", 4, 1, 10) + b"\x00" * 6]),  # an HD node too short
                     VAR_ATTRS + struct.pack("<IH", 1, 4) + "Fed".encode("utf-16-le"),  # a label with no end
                     VAR_ATTRS + struct.pack("<IH", 1, 0) + "Fed".encode("utf-16-le"),  # nor a path after it
                     option("X", [struct.pack("<BBH", 1, 1, 0)]),                     # a node of length 0
                     option("X", [struct.pack("<BBH", 1, 1, 200)]),                   # another kind, past the list
                     None):
            with self.subTest(data=data), self.assertRaises(ValueError):
                ri.load_option(data)

    def test_only_the_first_instance_of_the_first_path_counts(self):
        # Verifier PR #238 r1 I1: the disk and the file must come from the one device path instance the
        # firmware starts first (UEFI 2.10 §10.3.1: End This Instance 0x7F/0x01; §3.1.3: FilePathList[0]).
        end_instance = struct.pack("<BBH", 0x7F, 0x01, 4)
        mixed = option("Mixed", [hd_node(ESP_UUID), file_node("\\EFI\\other.efi"), end_instance,
                                 file_node(ri.LOADER)])
        self.assertEqual(ri.load_option(mixed), ("Mixed", True, ESP_UUID, "\\EFI\\other.efi"))
        other_first = option("Mixed", [hd_node(OTHER_UUID), file_node(ri.LOADER), end_instance,
                                       hd_node(ESP_UUID)])
        self.assertEqual(ri.load_option(other_first), ("Mixed", True, OTHER_UUID, ri.LOADER))
        disk_later = option("Mixed", [file_node(ri.LOADER), end_instance, hd_node(ESP_UUID)])
        self.assertEqual(ri.load_option(disk_later), ("Mixed", True, None, ri.LOADER))
        second_path = option("Mixed", [file_node("\\EFI\\other.efi"), END_NODE, hd_node(ESP_UUID),
                                       file_node(ri.LOADER)])
        self.assertEqual(ri.load_option(second_path)[2:], (None, "\\EFI\\other.efi"))
        ours_first = option("Fedora", [hd_node(ESP_UUID), file_node(ri.LOADER), end_instance,
                                       hd_node(OTHER_UUID), file_node("\\EFI\\other.efi")])
        self.assertEqual(ri.load_option(ours_first), ("Fedora", True, ESP_UUID, ri.LOADER))
        entries = {2: mixed, 3: other_first, 4: disk_later, 5: second_path, 6: ours_first}
        self.assertEqual(ri.node_entries(entries, ESP_UUID), [6])

    def test_an_instance_with_two_disks_or_two_files_is_refused(self):
        # The firmware joins File Path nodes into one path; the installer does not guess which disk or
        # file such an entry starts, so it is not the node's.
        for case, nodes in (("two disks", [hd_node(OTHER_UUID), hd_node(ESP_UUID), file_node(ri.LOADER)]),
                            ("a path in two", [hd_node(ESP_UUID), file_node("\\EFI"), file_node(ri.LOADER)]),
                            ("one file twice", [hd_node(ESP_UUID), file_node(ri.LOADER), file_node(ri.LOADER)])):
            with self.subTest(case=case), self.assertRaises(ValueError):
                ri.load_option(option("Twice", nodes))
        self.assertEqual(ri.node_entries({1: option("Twice", [hd_node(ESP_UUID), file_node("\\EFI"),
                                                              file_node(ri.LOADER)])}, ESP_UUID), [])

    def test_the_node_entries_are_active_ones_starting_shim_from_the_new_esp(self):
        entries = {1: USB, 3: OTHER_FEDORA, 4: FEDORA, 5: option("Fedora", [hd_node(ESP_UUID), file_node(ri.LOADER)],
                                                                 attrs=0),
                   6: option("Linux", [hd_node(ESP_UUID), file_node("\\EFI\\BOOT\\BOOTX64.EFI")]),
                   7: option("fedora", [hd_node(ESP_UUID), file_node("\\efi\\FEDORA\\SHIMX64.EFI")]),
                   8: b"garbage"}
        self.assertEqual(ri.node_entries(entries, ESP_UUID.upper()), [4, 7])
        self.assertEqual(ri.node_entries(entries, OTHER_UUID), [3])
        self.assertEqual(ri.node_entries({}, ESP_UUID), [])

    def test_reordered_keeps_every_other_entry_in_order(self):
        self.assertEqual(ri.reordered([1, 2, 4, 3], 4), [4, 1, 2, 3])
        self.assertEqual(ri.reordered([1, 2], 7), [7, 1, 2])
        self.assertEqual(ri.reordered([], 7), [7])
        self.assertEqual(ri.reordered([4, 1], 4), [4, 1])


class BootEntry(unittest.TestCase):
    """After the install: the node's entry is first, read back, or the last screen says it is not and
    what to set (owner, 2026-12-25)."""

    def efibootmgr_args(self, m):
        return [argv[argv.index("efibootmgr") + 1:] for argv, _ in m.firmware_steps]

    def warned(self, m, reason):
        self.assertEqual(ri.run(m), 0)   # the install itself is not reported as failed
        self.assertEqual(m.said[-4:], [ri.INSTALLED_UNSURE, "  " + reason, ri.BOOT_FIX % ri.describe(NVME),
                                       ri.POWER_OFF])
        self.assertNotIn(ri.INSTALLED, m.said)
        self.assertFalse(any(s.startswith(ri.BOOT_FIRST[:30]) for s in m.said))
        self.assertEqual(m.events, ["enter", "poweroff"])   # it waits, so the screen can be read
        self.assertEqual(len(m.installs), 1)

    def test_bootupds_entry_first_is_confirmed_and_nothing_written(self):
        m = Machine()
        self.assertEqual(ri.run(m), 0)
        self.assertEqual(m.said[-2:], [ri.BOOT_FIRST % 4, ri.INSTALLED])
        self.assertEqual(m.firmware_steps, [])
        self.assertEqual(m.partuuids, ["/dev/nvme0n1p2"])
        self.assertEqual(m.events, ["sleep 15", "poweroff"])

    def test_the_check_comes_after_the_install(self):
        m = Machine()
        reads = []
        m.boot_vars = lambda: reads.append(len(m.installs)) or m.firmware.vars()
        ri.run(m)
        self.assertEqual(reads, [1])
        m = Machine(install_rc=1)
        m.boot_vars = lambda: self.fail("read after a failed install")
        ri.run(m)

    def test_behind_another_entry_it_is_put_first_keeping_the_others(self):
        m = Machine(firmware=Firmware(boot_order=(1, 2, 4)))
        self.assertEqual(ri.run(m), 0)
        self.assertEqual(self.efibootmgr_args(m), [["--bootorder", "0004,0001,0002"]])
        self.assertEqual(m.firmware.order, [4, 1, 2])
        self.assertEqual(m.said[-2:], [ri.BOOT_FIRST % 4, ri.INSTALLED])
        self.assertEqual(m.firmware.reads, 2)   # read back after the write

    def test_an_entry_not_in_the_order_is_put_first(self):
        m = Machine(firmware=Firmware(boot_order=(1, 2)))
        ri.run(m)
        self.assertEqual(self.efibootmgr_args(m), [["--bootorder", "0004,0001,0002"]])
        self.assertEqual(m.said[-2:], [ri.BOOT_FIRST % 4, ri.INSTALLED])

    def test_missing_it_is_created_for_the_new_esp_and_read_back(self):
        m = Machine(firmware=Firmware(entries={1: USB, 2: SHELL, 3: OTHER_FEDORA}, boot_order=(1, 3, 2)))
        self.assertEqual(ri.run(m), 0)
        self.assertEqual(self.efibootmgr_args(m), [["--create", "--disk", "/dev/nvme0n1", "--part", "2",
                                                    "--loader", ri.LOADER, "--label", "Fedora"]])
        self.assertEqual(m.firmware.order, [4, 1, 3, 2])   # the other disk's Fedora is kept
        self.assertEqual(m.said[-2:], [ri.BOOT_FIRST % 4, ri.INSTALLED])

    def test_missing_with_no_boot_order_at_all(self):
        m = Machine(firmware=Firmware(entries={}, boot_order=None))
        ri.run(m)
        self.assertEqual(m.said[-2:], [ri.BOOT_FIRST % 1, ri.INSTALLED])

    def test_present_with_no_boot_order_at_all(self):
        m = Machine(firmware=Firmware(boot_order=None))
        ri.run(m)
        self.assertEqual(self.efibootmgr_args(m), [["--bootorder", "0004"]])
        self.assertEqual(m.said[-2:], [ri.BOOT_FIRST % 4, ri.INSTALLED])

    def test_the_order_is_written_in_hex(self):
        m = Machine(firmware=Firmware(entries={1: USB, 0x1A: FEDORA}, boot_order=(1, 0x1A)))
        ri.run(m)
        self.assertEqual(self.efibootmgr_args(m), [["--bootorder", "001A,0001"]])
        self.assertEqual(m.said[-2:], [ri.BOOT_FIRST % 0x1A, ri.INSTALLED])
        self.assertIn("Boot001A", m.said[-2])

    def test_created_but_left_behind_it_is_then_put_first(self):
        fw = Firmware(entries={1: USB}, boot_order=(1,))
        created = fw.run

        def run(argv):
            rc = created(argv)
            if "--create" in argv:
                fw.order = [1, 2]   # the firmware appends a new entry
            return rc
        fw.run = run
        m = Machine(firmware=fw)
        ri.run(m)
        self.assertEqual([a[0] for a in self.efibootmgr_args(m)], ["--create", "--bootorder"])
        self.assertEqual(fw.order, [2, 1])
        self.assertEqual(m.said[-2:], [ri.BOOT_FIRST % 2, ri.INSTALLED])

    def test_an_inactive_entry_does_not_count(self):
        inactive = option("Fedora", [hd_node(ESP_UUID), file_node(ri.LOADER)], attrs=0)
        m = Machine(firmware=Firmware(entries={1: USB, 4: inactive}, boot_order=(4, 1)))
        ri.run(m)
        self.assertEqual(self.efibootmgr_args(m)[0][0], "--create")
        self.assertEqual(m.said[-2:], [ri.BOOT_FIRST % 5, ri.INSTALLED])

    def test_the_firmware_refuses_the_entry(self):
        self.warned(Machine(firmware=Firmware(entries={1: USB}, boot_order=(1,), rc=1)), ri.BOOT_REFUSED)

    def test_the_firmware_refuses_the_order(self):
        m = Machine(firmware=Firmware(boot_order=(1, 4), rc=5))
        self.warned(m, ri.BOOT_REFUSED)
        self.assertEqual(self.efibootmgr_args(m), [["--bootorder", "0004,0001"]])

    def test_a_tool_that_cannot_start_is_a_refusal(self):
        m = Machine(firmware=Firmware(boot_order=(1, 4), rc=127))
        self.warned(m, ri.BOOT_REFUSED)

    def test_the_firmware_drops_the_entry_it_was_given(self):
        self.warned(Machine(firmware=Firmware(entries={1: USB}, boot_order=(1,), keeps_entry=False)),
                    ri.BOOT_MISSING)

    def test_the_firmware_keeps_its_own_order(self):
        m = Machine(firmware=Firmware(boot_order=(1, 2, 4), keeps_order=False))
        self.warned(m, ri.BOOT_NOT_FIRST)
        self.assertEqual(m.firmware.reads, 2)

    def test_the_variables_cannot_be_read(self):
        for error in (OSError(5, "Input/output error"), subprocess.CalledProcessError(1, "lsblk")):
            for where in ("boot_vars", "partuuid"):
                with self.subTest(error=error, where=where):
                    m = Machine()
                    def raises(*_, error=error):
                        raise error
                    setattr(m, where, raises)
                    self.warned(m, ri.BOOT_UNREADABLE)
                    self.assertEqual(m.firmware_steps, [])

    def test_an_unreadable_order_or_no_partuuid_is_unreadable(self):
        m = Machine()
        m.boot_vars = lambda: (b"\x07", {4: FEDORA})
        self.warned(m, ri.BOOT_UNREADABLE)
        m = Machine()
        m.partuuid = lambda path: ""
        self.warned(m, ri.BOOT_UNREADABLE)
        self.assertEqual(m.firmware_steps, [])

    def test_the_read_back_can_fail_too(self):
        m = Machine(firmware=Firmware(boot_order=(1, 4)))
        first = m.boot_vars
        calls = []

        def boot_vars():
            calls.append(1)
            if len(calls) > 1:
                raise OSError(5, "Input/output error")
            return first()
        m.boot_vars = boot_vars
        self.warned(m, ri.BOOT_UNREADABLE)

    def test_the_fix_says_what_to_set(self):
        for words in ("remove the USB stick", "Delete", "F2", "Boot Option #1", "Fedora", "Enter or Esc",
                      "Leave the other", "Save", "its screen shows everything needed to set it up"):
            with self.subTest(words=words):
                self.assertIn(words, ri.BOOT_FIX)
        self.assertIn("installed", ri.INSTALLED_UNSURE)

    def test_efibootmgr_runs_from_the_node_image_offline_with_the_firmware_variables(self):
        argv = ri.efibootmgr_argv(IMAGE_ID, ["--bootorder", "0004"])
        self.assertEqual(argv[:4], ["podman", "run", "--rm", "--privileged"])
        self.assertIn("--network=none", argv)
        self.assertIn("/sys/firmware/efi/efivars:/sys/firmware/efi/efivars", argv)
        self.assertIn("/dev:/dev", argv)
        self.assertIn(ri.STICK_STORE + ":" + ri.STICK_STORE + ":ro", argv)
        self.assertIn("CONTAINERS_STORAGE_CONF=" + ri.STORAGE_CONF, argv)
        self.assertEqual(argv[-3:], [IMAGE_ID, "efibootmgr", "--bootorder", "0004"][-3:])
        self.assertEqual(argv[argv.index(IMAGE_ID):], [IMAGE_ID, "efibootmgr", "--bootorder", "0004"])


class SystemBootVars(unittest.TestCase):
    """The live system reads the boot variables from efivarfs and the ESP's PARTUUID from lsblk."""

    def test_it_reads_boot_order_and_every_boot_entry(self):
        d = tempfile.mkdtemp()
        g = ri.EFI_GLOBAL
        files = {"BootOrder-" + g: order(4, 1), "Boot0004-" + g: FEDORA, "Boot0001-" + g: USB,
                 "Boot0007-00000000-0000-0000-0000-000000000000": b"another vendor's",
                 "BootCurrent-" + g: VAR_ATTRS + b"\x01\x00", "Boot00G1-" + g: b"not hex",
                 "SecureBoot-" + g: SB_ON}
        for name, data in files.items():
            with open(os.path.join(d, name), "wb") as f:
                f.write(data)
        with mock.patch.object(ri, "EFIVARS", d):
            self.assertEqual(ri.System().boot_vars(), (order(4, 1), {4: FEDORA, 1: USB}))
            os.unlink(os.path.join(d, "BootOrder-" + g))
            self.assertEqual(ri.System().boot_vars(), (None, {4: FEDORA, 1: USB}))
        with mock.patch.object(ri, "EFIVARS", os.path.join(d, "missing")), self.assertRaises(OSError):
            ri.System().boot_vars()

    def test_partuuid_from_lsblk(self):
        seen = []

        def run(argv, **kw):
            seen.append(argv)
            return mock.Mock(returncode=0, stdout=ESP_UUID.upper() + "\n")
        with mock.patch.object(ri.subprocess, "run", side_effect=run):
            self.assertEqual(ri.System().partuuid("/dev/nvme0n1p2"), ESP_UUID)
        self.assertEqual(seen, [["lsblk", "-n", "-d", "-o", "PARTUUID", "/dev/nvme0n1p2"]])
        with mock.patch.object(ri.subprocess, "run", side_effect=subprocess.CalledProcessError(1, "lsblk")), \
                self.assertRaises(subprocess.CalledProcessError):
            ri.System().partuuid("/dev/nvme0n1p2")

    def test_a_partition_lsblk_cannot_read_is_an_error_not_an_empty_answer(self):
        with self.assertRaises(subprocess.CalledProcessError):   # the real lsblk, on a path that is no device
            ri.System().partuuid("/dev/rikuri-no-such-partition")


if __name__ == "__main__":
    unittest.main()
