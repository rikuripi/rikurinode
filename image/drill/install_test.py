#!/usr/bin/env python3
"""CI's install test of the node's USB installer: stage 1 change 5a.

    sudo install_test.py --iso <stick.iso> --target <name> --digest <sha256:…> --image <node image> --workdir <dir> --artifacts <dir>

Runs only on an x86_64 Linux runner with KVM, QEMU, OVMF, swtpm and ostree, as root
(.github/workflows/image.yml, job install). It boots the ISO under UEFI with
Secure Boot on (Microsoft's keys enrolled, as a PC ships) as a removable,
read-only USB stick, with no network, and with a software TPM 2.0 whose state
is kept across that machine's boots (S5). It types at the installer
through the VM's serial console (a socket it reads all the time, and logs), waiting
for the installer's own words (imported from rikuri_install.py). It fails on
any miss:

  wrong number  two blank disks: the installer lists both by number; `3`
              is not one, so "Nothing was erased"; Enter powers off; neither
              disk has a block written.
  no          one blank disk, answered `no`: "Nothing was erased"; Enter
              powers off; the disk has no block written.
  no TPM      one blank disk, Secure Boot on, no TPM: the installer says it
              needs a TPM 2.0 and how to turn it on, names no disk and asks
              nothing; Enter powers off; the disk has no block written.
  erase       two blank disks, `2` picked (the stick's kernel said Secure
              Boot was on): the second disk is named alone,
              then answered `ERASE`; the recovery passphrase it then shows
              is read from the screen, typed back once with its last letter
              changed (refused, asked again, nothing installed), then as
              shown: installed, and the VM powers off by
              itself (a restart would boot the stick again); the first disk has no block written. Then the
              second disk alone, with the firmware
              settings and the TPM the install left (as on the machine once the stick is
              pulled): the firmware starts the node's own entry ("Fedora") and
              greenboot passes, the LUKS root opened with no one there (the
              installer's seal to the TPM, no PCR; owner 2026-12-07, option 1).
              Last, read from the disk with the node image's cryptsetup
              (--image): the root partition opens with the passphrase shown,
              not with the mistyped one nor an empty one, and its header holds
              one TPM seal bound to no PCR; the origin names the
              target, and the deployment's manifest digest is the embedded
              image's (--digest).

The stick is built with CONSOLE=ttyS0 for this test; the published one uses
the screen. Evidence (the consoles' logs, what was read) goes to --artifacts;
the console log holds this run's throwaway recovery passphrase.
Records: docs/build-records/2026-10-29-install-media.md,
docs/build-records/2026-12-07-s5-installer-tpm-secure-boot.md,
docs/build-records/2026-12-07-s5-luks-volume.md
"""
from __future__ import annotations

import argparse
import glob
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, os.pardir, "installer"))   # python3 -I leaves these out
import rikuri_install as ri  # noqa: E402

OVMF_CODE = "/usr/share/OVMF/OVMF_CODE_4M.secboot.fd"   # Secure Boot (S5); needs SMM
OVMF_VARS = "/usr/share/OVMF/OVMF_VARS_4M.ms.fd"        # Microsoft's keys enrolled, Secure Boot on, as a PC ships
SWTPM = "/usr/bin/swtpm"
# Ubuntu's AppArmor profile for swtpm lets it write only under /tmp (and a few libvirt paths).
SWTPM_ROOT = "/tmp"
DISK_SIZE = 20 * 1024 ** 3
ANSI = re.compile(r"\x1b\[[0-9;?]*[A-Za-z]")
GREENBOOT_OK = re.compile(r"Reached target\s+greenboot-success\.t")
GREENBOOT_FAILED = re.compile(r"Failed to start\s+greenboot-healthcheck|greenboot-healthcheck\.service: Failed")
FEDORA_ENTRY = re.compile(r'BdsDxe: starting Boot[0-9A-F]{4} "Fedora" from HD\(')
# OVMF's BdsDxe says "loading" then "starting" for each entry it tries, in BootOrder's order.
TRIED_ENTRY = re.compile(r'BdsDxe: (?:loading|starting) Boot[0-9A-Fa-f]{4} "([^"]*)" from (\S+)')
# The installer's line once it read the node's entry back, first in BootOrder (rikuri_install.BOOT_FIRST).
SAID_BOOT_FIRST = re.compile(r"The firmware starts the node's disk first: boot entry Boot[0-9A-F]{4} \"Fedora\"\.")
# The kernel's own line (arch/x86/kernel/setup.c); the stick's kernel line has no `quiet`.
SECURE_BOOT_ENABLED = "Secure boot enabled"
SECURE_BOOT_DISABLED = "Secure boot disabled"
MARK = 40   # the first characters of an installer line; a kernel line may split the rest


def _common(vars_fd: str, tpm_sock) -> list:
    argv = ["qemu-system-x86_64", "-enable-kvm", "-machine", "q35,smm=on", "-cpu", "host", "-smp", "2",
            "-m", "8192", "-global", "driver=cfi.pflash01,property=secure,value=on",
            "-drive", "if=pflash,format=raw,unit=0,readonly=on,file=" + OVMF_CODE,
            "-drive", "if=pflash,format=raw,unit=1,file=" + vars_fd]
    if tpm_sock:   # the machine's TPM 2.0: a software TPM (swtpm), its state kept between the machine's boots
        argv += ["-chardev", "socket,id=chrtpm,path=" + tpm_sock, "-tpmdev", "emulator,id=tpm0,chardev=chrtpm",
                 "-device", "tpm-tis,tpmdev=tpm0"]
    return argv


def swtpm_argv(state: str, sock: str) -> list:
    """One boot's software TPM 2.0: its state in `state` (kept across boots), ending when the VM does."""
    return [SWTPM, "socket", "--tpm2", "--tpmstate", "dir=" + state, "--ctrl", "type=unixio,path=" + sock,
            "--log", "file=%s,level=2" % os.path.join(state, "swtpm.log"), "--terminate"]


def stick_argv(iso: str, disks: list, vars_fd: str, sock: str, tpm_sock=None) -> list:
    argv = _common(vars_fd, tpm_sock) + [
        "-device", "qemu-xhci",
        "-drive", "if=none,id=stick,format=raw,readonly=on,file=" + iso,
        "-device", "usb-storage,drive=stick,removable=on"]
    for disk in disks:
        argv += ["-drive", "if=virtio,format=raw,file=" + disk]
    return argv + ["-nic", "none", "-display", "none",
                   "-chardev", "socket,id=con,path=%s,server=on,wait=off" % sock,
                   "-serial", "chardev:con"]   # no -no-reboot: a restart would boot the stick again, and fail


def disk_argv(disk: str, vars_fd: str, log: str, tpm_sock=None) -> list:
    return _common(vars_fd, tpm_sock) + ["-drive", "if=virtio,format=raw,file=" + disk,
                                         "-nic", "none", "-display", "none", "-serial", "file:" + log, "-no-reboot"]


def secure_boot_said(serial: str) -> bool:
    """The kernel said Secure Boot was on, and never that it was off."""
    text = clean(serial)
    return SECURE_BOOT_ENABLED in text and SECURE_BOOT_DISABLED not in text


def unchanged(blocks: int) -> bool:
    """A disk made sparse is unchanged while no block of it is allocated."""
    return blocks == 0


def clean(text: str) -> str:
    return ANSI.sub("", text.replace("\r", ""))


def greenboot_passed(serial: str) -> bool:
    text = clean(serial)
    return bool(GREENBOOT_OK.search(text)) and not GREENBOOT_FAILED.search(text)


def started_fedora_entry(serial: str) -> bool:
    return bool(FEDORA_ENTRY.search(clean(serial)))


def first_tried_is_fedora(serial: str) -> bool:
    """The first entry the firmware tried was the node's "Fedora" on a disk: it was first in BootOrder."""
    tried = TRIED_ENTRY.search(clean(serial))
    return bool(tried) and tried.group(1) == "Fedora" and tried.group(2).startswith("HD(")


def said_boot_first(text: str) -> bool:
    """The installer said it read the node's entry back, first in BootOrder."""
    return bool(SAID_BOOT_FIRST.search(clean(text)))


def origin_ref(text: str):
    m = re.search(r"(?m)^container-image-reference=(\S+)$", text)
    return m.group(1) if m else None


def manifest_digest(text: str):
    m = re.search(r"'(sha256:[0-9a-f]{64})'", text)
    return m.group(1) if m else None


def commit_of(name: str):
    m = re.fullmatch(r"([0-9a-f]{64})\.\d+\.origin", name)
    return m.group(1) if m else None


_SCREEN_LOGIN = re.compile(r"Started ((?:kmsconvt|getty|autovt)@tty1\.service)")


def screen_logins(text: str) -> list:
    """Login services started on the screen's console: any takes it from the installer (SIGHUP)."""
    return _SCREEN_LOGIN.findall(text)


class Failed(Exception):
    pass


# The recovery passphrase as the installer shows it (rikuri_install.recovery_key).
KEY_SHOWN = re.compile(r"(?<![a-z-])((?:[%s]{8}-){7}[%s]{8})(?![a-z-])" % (ri.MODHEX, ri.MODHEX))


def shown_key(text: str):
    """The one recovery passphrase on the screen between RECOVERY and TYPE_BACK; None unless exactly one."""
    keys = KEY_SHOWN.findall(text)
    return keys[0] if len(keys) == 1 else None


def wrong_key(key: str) -> str:
    """The passphrase with its last letter changed: a typing mistake the installer must refuse."""
    return key[:-1] + ("c" if key[-1] != "c" else "b")


def in_image(image: str, argv: list) -> list:
    """argv run with the node image's own tools (cryptsetup is not in the runner's archive set).
    --ipc=host: device-mapper's udev handshake needs the host's IPC namespace (bootc #2089).
    -i: the passphrase reaches cryptsetup on standard input, which podman passes only with it."""
    return ["podman", "run", "--rm", "-i", "--privileged", "--network=none", "--ipc=host",
            "--security-opt", "label=disable", "-v", "/dev:/dev", image] + argv

def check_layout(table) -> None:
    """The installed disk's partition table (sfdisk -J): the installer's own four partitions,
    with a separate /boot (S5 step 2), each of the type the installer gave it."""
    want = list(ri.PARTITIONS)
    try:
        parts = table["partitiontable"]["partitions"]
        label = table["partitiontable"]["label"]
        got = [(p.get("name"), str(p.get("type", "")).upper()) for p in parts]
    except (KeyError, TypeError, AttributeError):
        raise Failed("the disk's partition table cannot be read: %r" % (table,))
    if label != "gpt" or got != want:
        raise Failed("the disk's partitions are %r (%r), not %r" % (got, label, want))


def mount_argv(dev: str, mnt: str, volume: bool) -> list:
    """Mounts one partition of the installed disk read-only. The root volume is opened read-only and
    its ext4 journal may need replaying (the disk alone was killed after greenboot): `noload` reads
    it as it is, where a plain `ro` mount would refuse a read-only device that needs a replay."""
    return ["mount", "-o", "ro,noload" if volume else "ro", dev, mnt]


def tpm2_seals(text):
    """The PCRs each TPM seal (a systemd-tpm2 token) of a LUKS2 volume is bound to, read from
    `cryptsetup luksDump --dump-json-metadata`; [[]] is one seal bound to no PCR. None if the
    header cannot be read."""
    try:
        tokens = json.loads(text)["tokens"]
        return [t.get("tpm2-pcrs") for t in tokens.values() if t.get("type") == "systemd-tpm2"]
    except (ValueError, KeyError, TypeError, AttributeError):
        return None


def check_disk(found: dict, target: str, digest: str) -> None:
    """What was read from the installed disk: the root partition a LUKS volume that the recovery
    passphrase shown on the screen opens, and neither a wrong nor an empty one does, sealed once to
    the machine's TPM with no PCR (the installer's seal, until the node's first boot re-seals it to
    PCR 7, S5 step 4; owner, 2026-12-07, option 1); one deployment, of the target, of the embedded
    image, on the root partition (the fourth), beside the installer's partition table."""
    check_layout(found.get("table"))
    luks = found.get("luks")
    if luks != {"recovery": True, "wrong": False, "empty": False, "seals": [[]]}:
        raise Failed("the root partition's LUKS volume: %r; want the recovery passphrase to open it, a wrong "
                     "or empty one not, and one TPM seal bound to no PCR" % (luks,))
    if "origins" in found or "origin" not in found:
        raise Failed("not exactly one deployment on the disk: %r" % found)
    if found.get("origin_partition") != 4:
        raise Failed("the deployment is on partition %r, not on the root partition (4)"
                     % found.get("origin_partition"))
    want = "ostree-unverified-registry:" + target
    if origin_ref(found["origin"]) != want:
        raise Failed("the origin is %r, not %r" % (origin_ref(found["origin"]), want))
    if manifest_digest(found["digest"]) != digest:
        raise Failed("the deployment's digest is %r, not %r" % (found["digest"].strip(), digest))


class Console:
    """The VM's serial console: typed into through its socket. A reader drains the socket
    all the time and writes the log itself: unread, the socket fills and the guest stalls
    on its console writes, and QEMU's own log of it repeats characters (CI run 83)."""

    def __init__(self, sock: str, log: str, proc):
        self.log, self.proc, self.conn = log, proc, None
        deadline = time.time() + 30
        while self.conn is None:
            try:
                s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
                s.connect(sock)
                self.conn = s
            except OSError:
                if time.time() > deadline:
                    raise Failed("the VM's console socket did not open")
                time.sleep(0.5)
        self.read, self.lock = bytearray(), threading.Lock()
        self.reader = threading.Thread(target=self._drain, daemon=True)
        self.reader.start()

    def _drain(self):
        with open(self.log, "wb") as f:
            while True:
                try:
                    data = self.conn.recv(65536)
                except OSError:
                    return
                if not data:
                    return
                f.write(data)
                f.flush()
                with self.lock:
                    self.read += data

    def text(self) -> str:
        with self.lock:
            data = bytes(self.read)
        return clean(data.decode("utf-8", errors="replace"))

    def wait_for(self, line: str, timeout: int, after: int = 0) -> int:
        """Wait until the installer's `line` appears after offset `after`; its end offset."""
        mark = line[:MARK]
        deadline = time.time() + timeout
        while time.time() < deadline:
            text = self.text()
            i = text.find(mark, after)
            if i >= 0:
                return i + len(mark)
            if self.proc.poll() is not None:
                raise Failed("the VM ended before the installer said %r" % mark)
            time.sleep(1)
        raise Failed("no %r on the console within %d s" % (mark, timeout))

    def send(self, line: str) -> None:
        self.conn.sendall((line + "\r").encode())

    def first_of(self, lines, timeout: int, after: int = 0):
        """Wait until one of the installer's `lines` appears after offset `after`: (that line, its
        end offset), the earliest on the screen if several have."""
        deadline = time.time() + timeout
        while time.time() < deadline:
            text = self.text()
            seen = sorted((i, line) for i, line in ((text.find(line[:MARK], after), line) for line in lines) if i >= 0)
            if seen:
                i, line = seen[0]
                return line, i + len(line[:MARK])
            if self.proc.poll() is not None:
                raise Failed("the VM ended before the installer said any of %r" % [line[:MARK] for line in lines])
            time.sleep(1)
        raise Failed("none of %r on the console within %d s" % ([line[:MARK] for line in lines], timeout))

    def close(self):
        try:
            self.conn.shutdown(socket.SHUT_RDWR)
        except OSError:
            pass
        self.conn.close()
        self.reader.join(10)


class Test:
    def __init__(self, a):
        self.a = a
        os.makedirs(a.workdir, exist_ok=True)
        os.makedirs(a.artifacts, exist_ok=True)
        self.results, self.tpms = [], []

    def log(self, msg):
        print("[install-test] " + msg, flush=True)

    def disk(self, name):
        path = os.path.join(self.a.workdir, name + ".raw")
        with open(path, "wb") as f:
            f.truncate(DISK_SIZE)
        return path

    def vars(self, name):
        path = os.path.join(self.a.workdir, name + "-vars.fd")
        shutil.copyfile(OVMF_VARS, path)
        return path

    def boot_stick(self, name, disks, vars_fd, tpm=None):
        """The stick in a VM; `tpm` is the machine's software TPM state folder, or None for no TPM."""
        sock = os.path.join(self.a.workdir, name + ".sock")
        log = os.path.join(self.a.artifacts, name + "-console.log")
        tpm_sock = self.start_tpm(tpm) if tpm else None
        proc = subprocess.Popen(stick_argv(self.a.iso, disks, vars_fd, sock, tpm_sock))
        return proc, Console(sock, log, proc)

    def tpm_state(self, name):
        """A machine's TPM: its state folder, kept across that machine's boots."""
        return tempfile.mkdtemp(prefix="rikuri-swtpm-%s-" % name, dir=SWTPM_ROOT)

    def start_tpm(self, state):
        """The software TPM for one boot of the machine whose TPM state is `state`; its socket."""
        sock = os.path.join(state, "ctrl.sock")
        if os.path.exists(sock):
            os.unlink(sock)
        self.tpms.append((state, subprocess.Popen(swtpm_argv(state, sock))))
        deadline = time.time() + 30
        while not os.path.exists(sock):
            if time.time() > deadline:
                raise Failed("the software TPM's socket did not open")
            time.sleep(0.2)
        return sock

    def stop_tpms(self):
        for state, proc in self.tpms:
            if proc.poll() is None:
                proc.kill()
            proc.wait()
            log = os.path.join(state, "swtpm.log")
            if os.path.exists(log):
                shutil.copyfile(log, os.path.join(self.a.artifacts, os.path.basename(state) + "-swtpm.log"))
        self.tpms = []

    def screen_is_the_installers(self, con):
        """CI's stick uses ttyS0, so a login on tty1 does not stop it here; on the screen it would."""
        found = screen_logins(con.text())
        if found:
            raise Failed("%s took the screen: the published stick's installer would be hung up" % ", ".join(found))

    def ended(self, proc, timeout):
        try:
            proc.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            raise Failed("the VM did not end within %d s" % timeout)

    def untouched(self, *disks):
        for disk in disks:
            blocks = os.stat(disk).st_blocks
            if not unchanged(blocks):
                raise Failed("%s was written: %d blocks" % (os.path.basename(disk), blocks))

    def case(self, name, fn):
        self.log("case %s" % name)
        try:
            fn()
            self.results.append((name, "pass", ""))
            self.log("case %s: pass" % name)
        except Failed as e:
            self.results.append((name, "FAIL", str(e)))
            self.log("case %s: FAIL: %s" % (name, e))
        finally:
            subprocess.call(["pkill", "-f", "qemu-system-x86_64"])
            self.stop_tpms()

    def wrong_number(self):
        a, b = self.disk("wrong-a"), self.disk("wrong-b")
        proc, con = self.boot_stick("wrong-number", [a, b], self.vars("wrong"), self.tpm_state("wrong"))
        at = con.wait_for(ri.SEVERAL_DISKS, 900)
        at = con.wait_for(ri.PICK, 60, at)
        self.screen_is_the_installers(con)
        text = con.text()
        if "1) unknown model, 21 GB" not in text or "2) unknown model, 21 GB" not in text:
            raise Failed("the list does not name both disks")
        con.send("3")
        at = con.wait_for(ri.NOTHING_ERASED, 60, at)
        con.wait_for(ri.POWER_OFF, 60, at)
        if ri.PROMPT[:MARK] in con.text():
            raise Failed("it asked to erase")
        con.send("")
        self.ended(proc, 180)
        self.untouched(a, b)

    def answered_no(self):
        a = self.disk("no")
        proc, con = self.boot_stick("no", [a], self.vars("no"), self.tpm_state("no"))
        at = con.wait_for(ri.PROMPT, 900)
        self.screen_is_the_installers(con)
        con.send("no")
        at = con.wait_for(ri.NOTHING_ERASED, 60, at)
        con.wait_for(ri.POWER_OFF, 60, at)
        con.send("")
        self.ended(proc, 180)
        self.untouched(a)

    def no_tpm(self):
        a = self.disk("no-tpm")
        proc, con = self.boot_stick("no-tpm", [a], self.vars("no-tpm"))   # Secure Boot on, no TPM at all
        at = con.wait_for(ri.NO_TPM, 900)
        self.screen_is_the_installers(con)
        con.wait_for(ri.POWER_OFF, 60, at)
        text = con.text()
        for line in (ri.PROMPT, ri.PICK, ri.ERASE_THIS):
            if line[:MARK] in text:
                raise Failed("without a TPM it still named a disk or asked: %r" % line[:MARK])
        con.send("")
        self.ended(proc, 180)
        self.untouched(a)

    def erase(self):
        a, b, v = self.disk("erase-a"), self.disk("erase-b"), self.vars("erase")
        t = self.tpm_state("erase")
        proc, con = self.boot_stick("erase", [a, b], v, t)
        at = con.wait_for(ri.PICK, 900)
        self.screen_is_the_installers(con)
        if not secure_boot_said(con.text()):
            raise Failed("the stick's kernel did not say Secure Boot was on")
        con.send("2")
        at = con.wait_for(ri.ERASE_THIS, 60, at)
        named = con.wait_for(ri.PROMPT, 60, at)
        shown = con.text()[at:named]
        if "(/dev/vdb)" not in shown or "(/dev/vda)" in shown:
            raise Failed("after 2, it did not name /dev/vdb alone: %r" % shown)
        con.send(ri.CONFIRM)
        # The recovery passphrase, shown once: a typing mistake is refused and asked again; the
        # passphrase as shown goes on to the install, and opens the disk read back below.
        at = con.wait_for(ri.RECOVERY, 60, named)
        asked = con.wait_for(ri.TYPE_BACK, 60, at)
        key = shown_key(con.text()[at:asked])
        if key is None:
            raise Failed("the installer did not show one recovery passphrase: %r" % con.text()[at:asked])
        con.send(wrong_key(key))
        at = con.wait_for(ri.NO_MATCH, 60, asked)
        again = con.wait_for(ri.TYPE_BACK, 60, at)
        if ri.INSTALLING[:MARK] in con.text()[asked:again]:
            raise Failed("the installer went on after a wrong passphrase")
        asked = again
        con.send(key)
        # A failed step ends the install at once (FAILED, then it waits for Enter): stop waiting then,
        # with what the step said on the console, rather than at INSTALLED's long timeout.
        said, end = con.first_of([ri.INSTALLED, ri.INSTALLED_UNSURE, ri.FAILED], 1800, asked)
        if said == ri.FAILED:
            raise Failed("the install failed: %r" % con.text()[asked:end][-3000:])
        if not said_boot_first(con.text()[asked:end]):   # INSTALLED_UNSURE never says it
            raise Failed("the installer did not read the node's entry back first in BootOrder: %r"
                         % con.text()[asked:][-3000:])
        self.ended(proc, 120)   # it powers off; a restart would boot the stick again, and time out
        self.untouched(a)
        if unchanged(os.stat(b).st_blocks):
            raise Failed("the disk is empty after the install")
        self.alone(b, v, t)
        self.read_disk(b, key)

    def alone(self, disk, vars_fd, tpm):
        """The disk alone, with the firmware settings and the TPM the install left."""
        log = os.path.join(self.a.artifacts, "erase-alone-console.log")
        proc = subprocess.Popen(disk_argv(disk, vars_fd, log, self.start_tpm(tpm)))
        deadline = time.time() + 900
        text = ""
        while time.time() < deadline and proc.poll() is None:
            time.sleep(5)
            with open(log, encoding="utf-8", errors="replace") as f:
                text = f.read()
            if greenboot_passed(text) or "Shell>" in text or GREENBOOT_FAILED.search(clean(text)):
                break
        proc.kill()
        proc.wait()
        if not started_fedora_entry(text):
            raise Failed("the firmware did not start the node's entry \"Fedora\"")
        if not first_tried_is_fedora(text):
            raise Failed("the firmware tried another entry before the node's \"Fedora\": %r"
                         % TRIED_ENTRY.findall(clean(text))[:5])
        if not greenboot_passed(text):
            raise Failed("greenboot did not pass on the disk alone")

    def luks(self, part, key):
        """What opens the root partition's LUKS volume: cryptsetup --test-passphrase, the node image's own."""
        def opens(text_in, key_file="-"):
            return subprocess.run(in_image(self.a.image, ["cryptsetup", "open", "--test-passphrase",
                                                          "--key-file", key_file, part]),
                                  input=text_in, text=True, capture_output=True).returncode == 0
        dump = subprocess.run(in_image(self.a.image, ["cryptsetup", "luksDump", "--dump-json-metadata", part]),
                              text=True, capture_output=True).stdout
        return {"recovery": opens(key), "wrong": opens(wrong_key(key)), "empty": opens("", "/dev/null"),
                "seals": tpm2_seals(dump)}

    def read_disk(self, disk, key):
        loop = subprocess.run(["losetup", "-fP", "--show", disk], check=True, capture_output=True,
                              text=True).stdout.strip()
        mnt = os.path.join(self.a.workdir, "root")
        os.makedirs(mnt, exist_ok=True)
        found = {}
        name = "rikuri-install-test"
        opened = False
        try:
            subprocess.call(["udevadm", "settle"])
            r = subprocess.run(["sfdisk", "-J", loop], capture_output=True, text=True)
            try:
                found["table"] = json.loads(r.stdout)
            except ValueError:
                found["table"] = {"unreadable": r.stdout + r.stderr}
            root = ri.partition(loop, 4)
            found["luks"] = self.luks(root, key)
            opened = subprocess.run(in_image(self.a.image, ["cryptsetup", "open", "--readonly", "--key-file", "-",
                                                            root, name]),
                                    input=key, text=True).returncode == 0
            found["opened"] = opened   # evidence only: whether the read below saw inside the volume
            subprocess.call(["udevadm", "settle"])
            for p in sorted(glob.glob(loop + "p*")):
                number = int(p[len(loop) + 1:])
                volume = number == 4 and opened
                dev = "/dev/mapper/" + name if volume else p
                mounted = subprocess.run(mount_argv(dev, mnt, volume), capture_output=True, text=True)
                if mounted.returncode != 0:
                    found.setdefault("mount_errors", []).append("%s: %s" % (dev, mounted.stderr.strip()[-300:]))
                    continue
                try:
                    origins = glob.glob(os.path.join(mnt, "ostree/deploy/*/deploy/*.origin"))
                    if len(origins) == 1:
                        found["origin_partition"] = number
                        with open(origins[0], encoding="utf-8") as f:
                            found["origin"] = f.read()
                        commit = commit_of(os.path.basename(origins[0]))
                        r = subprocess.run(["ostree", "--repo=" + os.path.join(mnt, "ostree/repo"), "show",
                                            "--print-metadata-key=ostree.manifest-digest", commit or "-"],
                                           capture_output=True, text=True)
                        found["digest"] = r.stdout + r.stderr
                    elif origins:
                        found["origins"] = origins
                finally:
                    subprocess.call(["umount", mnt])
        finally:
            if opened:
                subprocess.call(in_image(self.a.image, ["cryptsetup", "close", name]))
            subprocess.call(["losetup", "-d", loop])
        with open(os.path.join(self.a.artifacts, "erase-read-from-disk.json"), "w", encoding="utf-8") as f:
            json.dump(found, f, indent=2)
        check_disk(found, self.a.target, self.a.digest)

    def main(self):
        self.case("wrong number", self.wrong_number)
        self.case("no", self.answered_no)
        self.case("no TPM", self.no_tpm)
        self.case("erase", self.erase)
        with open(os.path.join(self.a.artifacts, "results.json"), "w", encoding="utf-8") as f:
            json.dump(self.results, f, indent=2)
        summary = os.environ.get("GITHUB_STEP_SUMMARY")
        lines = ["### Install test"] + ["- %s: %s %s" % r for r in self.results]
        if summary:
            with open(summary, "a", encoding="utf-8") as f:
                f.write("\n".join(lines) + "\n")
        print("\n".join(lines))
        return 0 if all(r[1] == "pass" for r in self.results) else 1


def main(argv=None) -> int:
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("--iso", required=True)
    p.add_argument("--target", required=True)
    p.add_argument("--digest", required=True)
    p.add_argument("--image", required=True, help="the node image, whose cryptsetup opens the installed disk")
    p.add_argument("--workdir", required=True)
    p.add_argument("--artifacts", required=True)
    return Test(p.parse_args(argv)).main()


if __name__ == "__main__":
    sys.exit(main())
