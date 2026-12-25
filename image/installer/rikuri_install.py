#!/usr/bin/env python3
"""The node's USB installer: stage 1 change 5a.

    rikuri_install.py                                  install (the stick's unit runs this)
    rikuri_install.py show-failure                     why it stopped (the installer unit's OnFailure= runs it)
    rikuri_install.py configure --console C --target T --root R
                                                       write the stick's files (its build)

On the live system of the USB stick, on its one console, with no network: it
finds the machine's internal disks and names each (model, size, serial). With
several, the person types the number of one; with one, there is nothing to
pick. Before it names any disk, it refuses a machine without a usable TPM
2.0 or with Secure Boot off: the node's disk is to be locked with LUKS,
sealed to the TPM and the Secure Boot state (S5; owner, 2026-12-06 and
2026-12-07). It erases that disk only when the person then types ERASE and
presses Enter, and then types back the disk's recovery passphrase, which it
shows once, before anything is erased (S5 step 3, the owner's answer 3a);
Enter alone there stops with nothing erased. Then it partitions that disk itself (the EFI system partition, a
separate /boot and the root partition, S5 step 2), makes the root partition a
LUKS2 volume with that passphrase, seals it to this machine's TPM without
checking the boot state (so the node opens its disk with no one there; the
node's first boot re-seals it to the Secure Boot state, PCR 7, and removes
this first seal, S5 step 4; owner, 2026-12-07, option 1), mounts the new filesystems and installs into them the node image
the stick carries, read-only, with the image's own `bootc install
to-filesystem`, under the fixed name `TARGET` the node updates from, and
writes the node's entry into the firmware. Every refusal, and a failed
install, erases nothing more and waits for Enter to power off. A good install
powers off by itself, so the machine never starts the stick again. An error it
does not expect is kept, shown, and ends the same way; if even that fails, the
unit's OnFailure= unit shows the error and the unit's log. It never
chooses between disks itself: no internal disk, a number not listed, or a
stick it cannot find, end the same way.

`configure` runs once, in the stick's build (image/installer/Containerfile):
the console (tty1, the screen, for the published stick; ttyS0 for CI's test),
the kernel line image-builder puts on the stick, and the target name.
Tests: image/tests/test_installer.py; in a VM: image/drill/install_test.py.
Records: docs/build-records/2026-10-29-install-media.md,
docs/build-records/2026-12-07-s5-installer-tpm-secure-boot.md,
docs/build-records/2026-12-07-s5-install-layout.md,
docs/build-records/2026-12-07-s5-luks-volume.md
"""
from __future__ import annotations

import json
import os
import re
import secrets
import subprocess
import sys
import time
import traceback
import uuid

CONF = "/usr/lib/rikuri-installer/installer.json"
STICK_STORE = "/var/lib/containers/storage"
WORK_STORE = "/run/containers/storage"
# The installer's own file, named to podman by CONTAINERS_STORAGE_CONF: Podman 6 (Fedora 45) leaves
# /etc/containers/storage.conf unread (probe f45-podman, docs/build-records/2026-11-03-fedora-45.md).
STORAGE_CONF = "/run/rikuri-installer/storage.conf"
# An unexpected error is kept here, for rikuri-installer-failed.service to show
# (docs/build-records/2026-11-04-installer-visible-failure.md).
ERROR_FILE = "/run/rikuri-installer/error.txt"
JOURNAL_LINES = 20
LIVE = "/run/initramfs/live"
LABEL = "RIKURI-NODE"
REPO = "ghcr.io/rikuripi/rikurinode"
CONSOLES = {"tty1": ("console=tty0 quiet", []), "ttyS0": ("console=ttyS0", ["console=ttyS0"])}
CONFIRM = "ERASE"
# The firmware's Secure Boot variable (the EFI global variable GUID): 4 bytes of attributes, then 1 when on.
SECURE_BOOT_VAR = "/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c"
TPM_VERSION = "/sys/class/tpm/tpm0/tpm_version_major"
TPM_DEVICE = "/dev/tpmrm0"   # the kernel's TPM resource manager, which systemd-cryptenroll uses
# Where the new filesystems are mounted for bootc install to-filesystem (S5 step 2).
TARGET_DIR = "/run/rikuri-installer/target"
# GPT partition types: BIOS boot, the EFI system partition, Linux data, the x86-64 root (the
# Discoverable Partitions Specification), as bootc install to-disk sets them; sizes as bootc's.
BIOS_BOOT_TYPE = "21686148-6449-6E6F-744E-656564454649"
ESP_TYPE = "C12A7328-F81F-11D2-BA4B-00A0C93EC93B"
LINUX_TYPE = "0FC63DAF-8483-4772-8E79-3D69D8477DE4"
ROOT_TYPE = "4F68BCE3-E8CD-4DB1-96E7-FBCAF984B709"
ESP_MIB = 512
BOOT_MIB = 510
# S5 step 3: the root partition is a LUKS2 volume, opened as luks-<its UUID>, as systemd names it at boot.
MAPPER = "/dev/mapper/luks-"
# systemd's recovery-key form (systemd-cryptenroll --recovery-key): 32 random bytes, each as two of
# these 16 "modhex" letters, in eight groups of eight joined by "-".
MODHEX = "cbdefghijklnrtuv"
RECOVERY_BYTES = 32
# The partitions, by name and type, in order (layout()); the install test and the drill read them back.
PARTITIONS = (("BIOS-BOOT", BIOS_BOOT_TYPE), ("EFI-SYSTEM", ESP_TYPE), ("boot", LINUX_TYPE), ("root", ROOT_TYPE))
POWER_OFF_AFTER_S = 15   # time to read INSTALLED; then it powers off, so it never starts the stick again
# The firmware's boot entries, read back after the install (docs/build-records/2026-12-25-installer-boot-order.md):
# efivarfs names each variable <name>-<vendor GUID>; BootOrder and Boot#### are the EFI global ones.
EFIVARS = "/sys/firmware/efi/efivars"
EFI_GLOBAL = "8be4df61-93ca-11d2-aa0d-00e098032b8c"
# The entry bootupd writes (its src/efi.rs, v0.3.2): shim on the ESP, labelled with the image's system name.
LOADER = "\\EFI\\fedora\\shimx64.efi"
ENTRY_LABEL = "Fedora"
ESP_NUMBER = 2           # the ESP's partition number in layout()
LOAD_OPTION_ACTIVE = 1   # UEFI 2.10 §3.1.3: the firmware skips an entry without it

TITLE = "Rikuri Node installer"
ERASE_THIS = "This disk will be erased, and everything on it lost:"
PROMPT = "Type ERASE and press Enter to erase it and install Rikuri Node. Anything else stops: "
NOTHING_ERASED = "Nothing was erased."
NO_DISK = "No internal disk was found to install on. Nothing was erased."
SEVERAL_DISKS = "This machine has more than one internal disk. Pick the one for the node; everything on it will be lost:"
PICK = "Type the number of the disk to erase and press Enter. Anything else stops: "
NO_STICK = "The installer cannot tell which disk is this USB stick, so it erases none. Nothing was erased."
DAMAGED = "This USB stick is damaged or incomplete. Nothing was erased. Write the stick again from the downloaded file."
NO_TPM = ("This machine has no TPM 2.0 the installer can use, or it is switched off. Rikuri Node needs it "
          "to lock its disk. Nothing was erased. To turn it on: power off, then start the machine and press "
          "Delete (on some machines F2) to open its firmware settings. Find the setting named TPM, PTT, fTPM "
          "or Security Device Support, set it to Enabled, save, and start again from the stick.")
NO_SECURE_BOOT = ("Secure Boot is off on this machine. Rikuri Node needs it on to keep its disk locked. "
                  "Nothing was erased. To turn it on: power off, then start the machine and press Delete "
                  "(on some machines F2) to open its firmware settings. Set CSM (or Legacy boot) to Disabled "
                  "and Secure Boot to Enabled, with its standard keys; save, and start again from the stick.")
RECOVERY = ("This is the recovery passphrase of the node's disk. Write it down now, exactly, and keep it "
            "somewhere safe, away from the node. It is shown only this once. You need it if the machine's "
            "firmware settings are changed or the disk is moved to another machine; without it, nothing on "
            "the disk can be read. Nothing has been erased yet.")
TYPE_BACK = "Type the recovery passphrase as you wrote it down and press Enter. Press Enter alone to stop: "
NO_MATCH = "That is not the recovery passphrase. Check what you wrote down against the screen, and type it again."
INSTALLING = "Installing. This takes a few minutes; do not power off."
FAILED = ("The install failed. The disk may be partly erased; nothing else was changed. "
          "Power off, then start again from the stick.")
INSTALLED = ("Rikuri Node is installed. This machine powers off in 15 seconds. "
             "Then remove the USB stick and press the power button to start the node. "
             "Once it has started, its screen shows everything needed to set it up.")
POWER_OFF = "Press Enter to power off."
BOOT_FIRST = "The firmware starts the node's disk first: boot entry Boot%04X \"Fedora\"."
INSTALLED_UNSURE = "Rikuri Node is installed, but this machine may not start it by itself:"
BOOT_MISSING = "its firmware has no boot entry for the node's disk; it did not keep the one the installer wrote."
BOOT_NOT_FIRST = "its firmware does not start the node's disk first; it did not keep the boot order the installer wrote."
BOOT_REFUSED = "its firmware refused the installer's change to its boot entries."
BOOT_UNREADABLE = "the installer could not read its firmware's boot entries."
BOOT_FIX = ("Set it once, by hand: when this machine has powered off, remove the USB stick. Press the power button "
            "and, as it starts, press Delete several times (on some machines F2) to open its firmware settings. "
            "Under Boot, set Boot Option #1 to the node's disk: the entry named Fedora or, if there is none, the "
            "one named after the disk, %s. Leave the other "
            "options as they are. Save and exit (often F10). If, with the stick out, the screen keeps flashing a page "
            "that asks for Enter or Esc, the firmware found nothing to start: open its settings the same way and set "
            "the same. Once the node has started, its screen shows everything needed to set it up.")
UNEXPECTED = ("The installer stopped on an unexpected error. If it had not yet said Installing, "
              "nothing was erased; if it had, the disk may be partly erased. "
              "Take a photo of this screen, and report it.")
SHOW_FAILURE = UNEXPECTED
NO_ERROR_FILE = "(The installer kept no error: it may never have started.)"
UNIT_LOG = "The installer's log:"
HOLD_POWER = "To power off, hold the power button until the machine is off."


def _flag(value) -> bool:
    """lsblk's RM and RO: booleans, or "0"/"1" before util-linux 2.37."""
    return value is True or value == 1 or value == "1"


def _walk(dev):
    yield dev
    for child in dev.get("children") or []:
        yield from _walk(child)


def boot_disk(tree: dict, source: str):
    """The whole disk that holds the live medium (`source`, a device path), or None."""
    if not source:
        return None
    for dev in tree.get("blockdevices", []):
        if any(d.get("path") == source for d in _walk(dev)):
            return dev.get("name")
    return None


def candidates(tree: dict, boot: str) -> list:
    """The internal disks the node may be installed on: whole disks, not removable,
    read-only, USB, zram or the stick."""
    out = []
    for dev in tree.get("blockdevices", []):
        name = dev.get("name") or ""
        if (dev.get("type") != "disk" or _flag(dev.get("rm")) or _flag(dev.get("ro")) or dev.get("tran") == "usb"
                or name.startswith("zram") or name == boot or not dev.get("size")):
            continue
        out.append(dev)
    return out


def describe(dev: dict) -> str:
    model = (dev.get("model") or "").strip() or "unknown model"
    serial = (dev.get("serial") or "").strip()
    return "%s, %d GB, %s (%s)" % (model, round(int(dev["size"]) / 1e9),
                                   "serial " + serial if serial else "no serial", dev["path"])


def picked(answer, count: int):
    """The index of the disk numbered `answer` in a list of `count`, or None: ASCII digits only."""
    if not isinstance(answer, str) or not re.fullmatch(r"[1-9][0-9]*", answer.strip()):
        return None
    number = int(answer.strip())
    return number - 1 if number <= count else None


def confirmed(answer) -> bool:
    return isinstance(answer, str) and answer.strip() == CONFIRM


def recovery_key(raw: bytes) -> str:
    """The recovery passphrase made from RECOVERY_BYTES random bytes, in systemd's recovery-key form."""
    if len(raw) != RECOVERY_BYTES:
        raise ValueError("a recovery key needs %d random bytes" % RECOVERY_BYTES)
    letters = "".join(MODHEX[b >> 4] + MODHEX[b & 15] for b in raw)
    return "-".join(letters[i:i + 8] for i in range(0, len(letters), 8))


def typed_back(answer, key: str) -> bool:
    """The answer is the passphrase exactly, but for spaces and the line's end around it and the
    letters' case (the screen shows small letters, the form systemd's prompt takes)."""
    return isinstance(answer, str) and answer.strip().lower() == key


def luks_uuid(raw: bytes) -> str:
    """A fresh UUID (version 4) for the LUKS volume, from 16 random bytes."""
    return str(uuid.UUID(bytes=raw, version=4))


def luks_kargs(volume: str) -> list:
    """The kernel arguments that open the root volume at boot with the TPM (the installer's first
    seal, then the first boot's PCR 7 seal, S5 step 4); without it, the recovery passphrase."""
    return ["rd.luks.uuid=" + volume, "rd.luks.options=%s=tpm2-device=auto" % volume]


def seal_argv(part: str) -> list:
    """Seals the LUKS volume `part` to this machine's TPM with no PCRs: it opens in this machine
    only, whatever started it (owner, 2026-12-07, option 1); the node's first boot replaces this
    seal with one bound to the Secure Boot state (S5 step 4). The recovery passphrase that unlocks
    the volume for the enrolment comes on standard input, never as an argument."""
    return ["systemd-cryptenroll", "--unlock-key-file=/dev/stdin", "--tpm2-device=auto", "--tpm2-pcrs=", part]


def secure_boot_on(data) -> bool:
    """The SecureBoot variable's content: 4 bytes of attributes, then the value, 1 when on."""
    return isinstance(data, bytes) and len(data) == 5 and data[4] == 1


def tpm2_usable(version, device) -> bool:
    """A TPM 2.0 (sysfs tpm_version_major "2") with the kernel's resource manager device."""
    return device is True and isinstance(version, str) and version.strip() == "2"


def _check_target(target):
    if not isinstance(target, str) or not target.startswith(REPO + ":"):
        raise ValueError("the target must be %s:<fixed tag>" % REPO)
    # A tag without a number floats: latest, stable, edge (AGENTS.md, "Never in git").
    tag = target[len(REPO) + 1:]
    if not re.fullmatch(r"[A-Za-z0-9_][A-Za-z0-9._-]{0,127}", tag) or not re.search(r"[0-9]", tag):
        raise ValueError("the target's tag must be a fixed one, with a number: %r" % tag)


def load_conf(text: str):
    """(target, kargs) from the stick's installer.json; ValueError if it is not one this build writes."""
    conf = json.loads(text)
    target, kargs = conf["target"], conf["kargs"]
    _check_target(target)
    if not (isinstance(kargs, list) and kargs in ([], ["console=ttyS0"])):
        raise ValueError("kargs: %r" % (kargs,))
    return target, kargs


def storage_conf() -> str:
    # Probe 6d: podman refuses a store on the live system's overlayfs; its own store
    # goes in memory and the stick's is read beside it, read-only.
    return ('[storage]\ndriver = "overlay"\ngraphroot = "%s"\nrunroot = "/run/containers/runroot"\n\n'
            '[storage.options]\nadditionalimagestores = ["%s"]\n' % (WORK_STORE, STICK_STORE))


def image_ids(text: str) -> list:
    return [i["Id"] for i in json.loads(text)]


def podman_env() -> dict:
    """The environment of the installer's podman calls: its own, plus the storage file."""
    return dict(os.environ, CONTAINERS_STORAGE_CONF=STORAGE_CONF)


def partition(disk: str, number: int) -> str:
    """The kernel's name of partition `number` of `disk`: /dev/sda2, /dev/nvme0n1p2, /dev/mmcblk0p2."""
    return "%s%s%d" % (disk, "p" if disk[-1:].isdigit() else "", number)


def layout() -> str:
    """The disk's partition table, as sfdisk reads it: the layout `bootc install to-disk` makes on
    x86_64 when it needs a separate /boot (bootc's baseline.rs), so the next S5 step can put the root
    filesystem in a LUKS volume that GRUB never has to read."""
    return ("label: gpt\n"
            'size=1MiB, bootable, type=%s, name="BIOS-BOOT"\n'
            'size=%dMiB, type=%s, name="EFI-SYSTEM"\n'
            'size=%dMiB, type=%s, name="boot"\n'
            'type=%s, name="root"\n' % (BIOS_BOOT_TYPE, ESP_MIB, ESP_TYPE, BOOT_MIB, LINUX_TYPE, ROOT_TYPE))


def prepare_steps(disk: str, volume: str, key: str, target: str = TARGET_DIR) -> list:
    """(argv, stdin) of each step that erases `disk` and mounts its new filesystems under `target`,
    in order: the old table and signatures gone, the new table; the root partition made a LUKS2
    volume (UUID `volume`) with the recovery passphrase `key`, sealed to the TPM (seal_argv), and
    opened; the three filesystems; the mounts. The passphrase is only ever a step's standard input,
    never an argument, which any process can read. -F: mkfs never stops to ask on the installer's
    console about a signature it finds."""
    esp, boot, part = (partition(disk, n) for n in (2, 3, 4))
    root = MAPPER + volume
    return [
        (["wipefs", "--all", disk], None),
        (["sfdisk", "--wipe", "always", "--wipe-partitions", "always", disk], layout()),
        (["udevadm", "settle"], None),
        (["cryptsetup", "luksFormat", "--type", "luks2", "--batch-mode", "--uuid", volume,
          "--key-file", "-", part], key),
        (seal_argv(part), key),
        (["cryptsetup", "open", "--type", "luks2", "--key-file", "-", part, "luks-" + volume], key),
        (["mkfs.fat", "-n", "EFI-SYSTEM", esp], None),
        (["mkfs.ext4", "-q", "-F", "-L", "boot", boot], None),
        (["mkfs.ext4", "-q", "-F", "-O", "verity", "-L", "root", root], None),   # verity: as to-disk does
        (["mkdir", "-p", target], None),
        (["mount", root, target], None),
        (["mkdir", target + "/boot"], None),
        (["mount", boot, target + "/boot"], None),
        (["mkdir", target + "/boot/efi"], None),   # bootupd mounts the ESP there, as after to-disk
    ]


def install_argv(image_id: str, target: str, kargs: list) -> list:
    # No --generic-image: bootupd writes the node's entry into the firmware, or the
    # disk alone falls to the firmware's shell (probe 6d, run 2). bootc takes root= from the
    # filesystem mounted at /target and boot= from the one mounted at /target/boot.
    argv = ["podman", "run", "--rm", "--privileged", "--pid=host", "--network=none",
            "--security-opt", "label=disable",
            "-v", "/dev:/dev", "-v", "/run/containers:/run/containers",
            "-v", STICK_STORE + ":" + STICK_STORE + ":ro", "-v", STORAGE_CONF + ":" + STORAGE_CONF + ":ro",
            "-v", "/sys/firmware/efi/efivars:/sys/firmware/efi/efivars",
            "-v", TARGET_DIR + ":/target",
            "-e", "CONTAINERS_STORAGE_CONF=" + STORAGE_CONF,
            image_id, "bootc", "install", "to-filesystem", "--skip-fetch-check",
            "--target-imgref", target]
    for karg in kargs:
        argv += ["--karg", karg]
    return argv + ["/target"]


def install_steps(image_id: str, target: str, kargs: list, disk: str, volume: str, key: str) -> list:
    """Every step of the install, in order; the first that fails ends it."""
    return prepare_steps(disk, volume, key) + [
        (install_argv(image_id, target, kargs + luks_kargs(volume)), None),
        (["umount", "--recursive", TARGET_DIR], None),
        (["cryptsetup", "close", "luks-" + volume], None)]


def boot_order(data) -> list:
    """The entry numbers in a BootOrder variable as efivarfs gives it (4 bytes of attributes, then
    little-endian 16-bit numbers); [] when the variable does not exist (None). ValueError if malformed."""
    if data is None:
        return []
    if not isinstance(data, bytes) or len(data) < 4 or len(data) % 2:
        raise ValueError("BootOrder: %d bytes" % len(data) if isinstance(data, bytes) else "BootOrder: not bytes")
    return [int.from_bytes(data[i:i + 2], "little") for i in range(4, len(data), 2)]


def load_option(data) -> tuple:
    """(label, active, GPT partition GUID or None, file path or None) of a Boot#### variable as efivarfs
    gives it: an EFI_LOAD_OPTION (UEFI 2.10 §3.1.3) after 4 bytes of attributes. ValueError if malformed."""
    if not isinstance(data, bytes) or len(data) < 10:
        raise ValueError("a boot entry too short")
    attributes = int.from_bytes(data[4:8], "little")
    paths_length = int.from_bytes(data[8:10], "little")
    end = 10
    while True:   # the label: UTF-16LE up to a 0x0000 on a character boundary
        if end + 2 > len(data):
            raise ValueError("a boot entry's label has no end")
        if data[end:end + 2] == b"\0\0":
            break
        end += 2
    label = data[10:end].decode("utf-16-le", errors="replace")
    paths = data[end + 2:end + 2 + paths_length]
    if len(paths) != paths_length:
        raise ValueError("a boot entry's device path is cut short")
    guid = path = None
    disks = files = 0
    at = 0
    while at < len(paths):   # device path nodes (§10.3): type, subtype, 16-bit length with the header
        if at + 4 > len(paths):
            raise ValueError("a device path node cut short")
        kind, sub = paths[at], paths[at + 1]
        length = int.from_bytes(paths[at + 2:at + 4], "little")
        if length < 4 or at + length > len(paths):
            raise ValueError("a device path node of length %d" % length)
        node = paths[at + 4:at + length]
        if kind == 0x7F:   # an end node: of this instance (0x01) or of the whole path (0xFF). Only the
            break          # first instance of the first path is what the firmware starts (§3.1.3, §10.3.1)
        if kind == 4 and sub == 1:   # Hard Drive: number, start, size, signature, format, signature type
            if len(node) != 38:
                raise ValueError("a hard drive node of length %d" % length)
            disks += 1
            if node[36] == 2 and node[37] == 2:   # a GPT partition: the signature is its GUID
                guid = str(uuid.UUID(bytes_le=node[20:36]))
        elif kind == 4 and sub == 4:   # File Path: UTF-16LE, ending in 0x0000
            files += 1
            path = node.decode("utf-16-le", errors="replace").split("\0", 1)[0]
        if disks > 1 or files > 1:   # the firmware joins File Path nodes; the installer does not guess
            raise ValueError("a device path with %d disks and %d files" % (disks, files))
        at += length
    return label, bool(attributes & LOAD_OPTION_ACTIVE), guid, path


def node_entries(options: dict, partuuid: str) -> list:
    """The numbers, in order, of the active entries that start LOADER from the partition `partuuid`."""
    found = []
    for number in sorted(options):
        try:
            _, active, guid, path = load_option(options[number])
        except ValueError:
            continue   # another entry the installer cannot read is not the node's
        if active and guid == partuuid.lower() and (path or "").lower() == LOADER.lower():
            found.append(number)
    return found


def reordered(order: list, number: int) -> list:
    """BootOrder with `number` first and every other entry kept, in its old order."""
    return [number] + [n for n in order if n != number]


def efibootmgr_argv(image_id: str, args: list) -> list:
    """The node image's own efibootmgr, the one bootupd runs, offline, with the firmware's variables."""
    return (["podman", "run", "--rm", "--privileged", "--network=none", "--security-opt", "label=disable",
             "-v", "/dev:/dev", "-v", STICK_STORE + ":" + STICK_STORE + ":ro",
             "-v", STORAGE_CONF + ":" + STORAGE_CONF + ":ro",
             "-v", EFIVARS + ":" + EFIVARS, "-e", "CONTAINERS_STORAGE_CONF=" + STORAGE_CONF,
             image_id, "efibootmgr"] + list(args))


def _read_entries(m, partuuid: str):
    """(BootOrder, the node's entries) as the firmware holds them now."""
    order_data, options = m.boot_vars()
    return boot_order(order_data), node_entries(options, partuuid)


def boot_entry(m, image_id: str, disk: str) -> tuple:
    """(None, entry number) once the node's entry is first in BootOrder, read back; otherwise
    (the plain reason, None). Creates the entry if missing and puts it first, keeping the others."""
    unreadable = (OSError, ValueError, subprocess.SubprocessError)
    try:
        partuuid = str(uuid.UUID(m.partuuid(partition(disk, ESP_NUMBER)).strip()))
        order, ours = _read_entries(m, partuuid)
    except unreadable:
        return BOOT_UNREADABLE, None
    if not ours:
        create = ["--create", "--disk", disk, "--part", str(ESP_NUMBER), "--loader", LOADER, "--label", ENTRY_LABEL]
        if m.install([(efibootmgr_argv(image_id, create), None)]) != 0:
            return BOOT_REFUSED, None
        try:
            order, ours = _read_entries(m, partuuid)
        except unreadable:
            return BOOT_UNREADABLE, None
        if not ours:
            return BOOT_MISSING, None
    if not order or order[0] not in ours:
        first = next((n for n in order if n in ours), ours[0])
        new = ",".join("%04X" % n for n in reordered(order, first))
        if m.install([(efibootmgr_argv(image_id, ["--bootorder", new]), None)]) != 0:
            return BOOT_REFUSED, None
        try:
            order, ours = _read_entries(m, partuuid)
        except unreadable:
            return BOOT_UNREADABLE, None
        if not order or order[0] not in ours:
            return BOOT_NOT_FIRST, None
    return None, order[0]


def _stop(m, *lines) -> None:
    for line in lines:
        m.say(line)
    m.say(POWER_OFF)
    m.wait_enter()
    m.poweroff()


def run(m) -> int:
    """The install, on machine `m` (System on the stick; a stand-in in the tests)."""
    m.say(TITLE)
    try:
        target, kargs = load_conf(m.conf())
        m.write_storage_conf(storage_conf())
        ids = image_ids(m.images())
    except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError):
        ids = None
    if not ids or len(ids) != 1:
        _stop(m, DAMAGED)
        return 2
    # Before any disk is named: the node's disk is to be locked to this TPM and the Secure Boot
    # state (S5). An answer it cannot read is a refusal, never a guess.
    try:
        tpm = tpm2_usable(m.tpm_version(), m.tpm_device())
    except OSError:
        tpm = False
    if not tpm:
        _stop(m, NO_TPM)
        return 9
    try:
        secure = secure_boot_on(m.secure_boot())
    except OSError:
        secure = False
    if not secure:
        _stop(m, NO_SECURE_BOOT)
        return 10
    try:
        tree = json.loads(m.lsblk())
        boot = boot_disk(tree, m.live_source())
    except (OSError, ValueError, subprocess.SubprocessError):
        boot = None
    if boot is None:
        _stop(m, NO_STICK)
        return 3
    disks = candidates(tree, boot)
    if not disks:
        _stop(m, NO_DISK)
        return 4
    disk = disks[0]
    if len(disks) > 1:
        m.say(SEVERAL_DISKS)
        for number, d in enumerate(disks, 1):
            m.say("  %d) %s" % (number, describe(d)))
        index = picked(m.ask(PICK), len(disks))
        if index is None:
            _stop(m, NOTHING_ERASED)
            return 5
        disk = disks[index]
    m.say(ERASE_THIS)
    m.say("  " + describe(disk))
    if not confirmed(m.ask(PROMPT)):
        _stop(m, NOTHING_ERASED)
        return 6
    # Shown once, before anything is erased; the install goes on only once it is typed back, so it
    # is known to be written down (S5, the owner's answer 3a). Enter alone stops, nothing erased.
    key = recovery_key(m.random_bytes(RECOVERY_BYTES))
    volume = luks_uuid(m.random_bytes(16))
    m.say(RECOVERY)
    m.say("  " + key)
    while True:
        answer = m.ask(TYPE_BACK)
        if not isinstance(answer, str) or not answer.strip():
            _stop(m, NOTHING_ERASED)
            return 11
        if typed_back(answer, key):
            break
        m.say(NO_MATCH)
    m.say(INSTALLING)
    if m.install(install_steps(ids[0], target, kargs, disk["path"], volume, key)) != 0:
        _stop(m, FAILED)
        return 7
    # bootc's exit code does not say the firmware will start the disk: bootupd skips the write on a
    # read-only efivarfs, and a firmware may keep its own order. The firmware's variables, read back, do.
    reason, number = boot_entry(m, ids[0], disk["path"])
    if reason is not None:
        # Installed all the same: never reported as a failed install, never a bare INSTALLED either.
        _stop(m, INSTALLED_UNSURE, "  " + reason, BOOT_FIX % describe(disk))
        return 0
    m.say(BOOT_FIRST % number)
    m.say(INSTALLED)
    m.sleep(POWER_OFF_AFTER_S)
    m.poweroff()
    return 0


def guarded(m) -> int:
    """run(m), but an error it does not expect is kept, shown, and ends like every stop.
    Showing it may fail too (a screen hung up): then the unit fails, and its OnFailure unit shows it."""
    try:
        return run(m)
    except Exception:   # noqa: BLE001 - the last net: nothing important fails silently
        text = traceback.format_exc()
        try:
            m.record_error(text)
        except Exception:   # noqa: BLE001
            pass
        try:
            _stop(m, UNEXPECTED, "  " + text.strip().splitlines()[-1])
        except Exception:   # noqa: BLE001
            pass
        return 8


def read_error() -> str:
    try:
        with open(ERROR_FILE, encoding="utf-8", errors="replace") as f:
            return f.read()
    except OSError:
        return ""


def unit_journal() -> str:
    """The installer unit's own log: systemd's reason too, when it never started the program."""
    try:
        return subprocess.run(["journalctl", "-b", "-o", "cat", "--no-pager", "-u", "rikuri-installer.service"],
                              capture_output=True, text=True).stdout or ""
    except (OSError, subprocess.SubprocessError):
        return ""


def show_failure(error: str, journal: str) -> str:
    """What rikuri-installer-failed.service writes on the console."""
    lines = [SHOW_FAILURE, error.rstrip() if error.strip() else NO_ERROR_FILE, UNIT_LOG]
    lines += journal.rstrip("\n").splitlines()[-JOURNAL_LINES:]
    lines.append(HOLD_POWER)
    return "\n".join(lines) + "\n"


class System:
    """The live system on the stick."""

    def conf(self):
        with open(CONF, encoding="utf-8") as f:
            return f.read()

    def write_storage_conf(self, text):
        os.makedirs(WORK_STORE, exist_ok=True)
        os.makedirs(os.path.dirname(STORAGE_CONF), exist_ok=True)
        with open(STORAGE_CONF, "w", encoding="utf-8") as f:
            f.write(text)

    def images(self):
        return subprocess.run(["podman", "images", "--format", "json"], check=True, capture_output=True,
                              text=True, env=podman_env()).stdout

    def lsblk(self):
        return subprocess.run(["lsblk", "-J", "-b", "-o", "NAME,PATH,TYPE,RM,RO,SIZE,MODEL,SERIAL,TRAN"],
                              check=True, capture_output=True, text=True).stdout

    def live_source(self):
        r = subprocess.run(["findmnt", "-n", "-o", "SOURCE", LIVE], capture_output=True, text=True)
        return r.stdout.strip() if r.returncode == 0 else ""

    def tpm_version(self):
        with open(TPM_VERSION, encoding="ascii", errors="replace") as f:
            return f.read()

    def tpm_device(self):
        return os.path.exists(TPM_DEVICE)

    def secure_boot(self):
        with open(SECURE_BOOT_VAR, "rb") as f:
            return f.read()

    def boot_vars(self):
        """(BootOrder's bytes or None when it does not exist, {number: each Boot#### variable's bytes})."""
        suffix = "-" + EFI_GLOBAL
        options, order = {}, None
        for name in os.listdir(EFIVARS):
            if name == "BootOrder" + suffix:
                with open(os.path.join(EFIVARS, name), "rb") as f:
                    order = f.read()
            elif re.fullmatch(r"Boot[0-9A-F]{4}", name[:-len(suffix)]) and name.endswith(suffix):
                with open(os.path.join(EFIVARS, name), "rb") as f:
                    options[int(name[4:8], 16)] = f.read()
        return order, options

    def partuuid(self, path):
        """The GPT partition GUID of the partition `path`, as lsblk reads it from the disk."""
        return subprocess.run(["lsblk", "-n", "-d", "-o", "PARTUUID", path], check=True, capture_output=True,
                              text=True).stdout.strip().lower()

    def say(self, text):
        print(text, flush=True)

    def ask(self, prompt):
        print(prompt, end="", flush=True)
        return sys.stdin.readline()

    def wait_enter(self):
        sys.stdin.readline()

    def install(self, steps):
        """Each step in turn; the first that fails, or cannot start, ends it with its code."""
        for argv, stdin in steps:
            # A step reads only what it is given; never the person's console.
            try:
                if stdin is None:
                    rc = subprocess.run(argv, stdin=subprocess.DEVNULL, env=podman_env()).returncode
                else:
                    rc = subprocess.run(argv, input=stdin, text=True, env=podman_env()).returncode
            except OSError:
                rc = 127
            if rc != 0:
                return rc
        return 0

    def sleep(self, seconds):
        time.sleep(seconds)

    def random_bytes(self, n):
        return secrets.token_bytes(n)

    def poweroff(self):
        subprocess.call(["systemctl", "poweroff"])

    def record_error(self, text):
        os.makedirs(os.path.dirname(ERROR_FILE), exist_ok=True)
        with open(ERROR_FILE, "w", encoding="utf-8") as f:
            f.write(text)


def iso_yaml(console: str) -> str:
    # Probe 6: v87 copies the line as written (no ${...}); the squashfs carries no
    # SELinux labels (the installed node's are written by bootc from its policy).
    line = "/images/pxeboot/vmlinuz root=live:CDLABEL=%s rd.live.image selinux=0 rd.emergency=poweroff %s" % (
        LABEL, CONSOLES[console][0])
    return ('label: "%s"\ngrub2:\n  timeout: 1\n  entries:\n    - name: "Install Rikuri Node"\n'
            '      linux: "%s"\n      initrd: "/images/pxeboot/initrd.img"\n' % (LABEL, line))


def unit(console: str) -> str:
    # Probe 6d, run 1: a getty on the same console hangs it up; the stick masks them.
    return ("[Unit]\nDescription=%s\nAfter=multi-user.target\nOnFailure=rikuri-installer-failed.service\n\n"
            "[Service]\nType=oneshot\n"
            "ExecStart=/usr/bin/python3 -I /usr/lib/rikuri-installer/rikuri_install.py\n"
            "StandardInput=tty\nStandardOutput=tty\nStandardError=tty\nTTYPath=/dev/%s\n"
            "TTYReset=yes\nTTYVHangup=yes\n\n[Install]\nWantedBy=multi-user.target\n" % (TITLE, console))


def failed_unit() -> str:
    # Started only by the installer unit's OnFailure=. It reads nothing and leaves the
    # screen as it wrote it, so the person can photograph why the installer stopped.
    # /dev/console (the stick's console= line: the screen, or ttyS0 in CI) needs no TTY set
    # up, so it shows even when systemd could not set up the installer's own.
    return ("[Unit]\nDescription=%s: why it stopped\n\n[Service]\nType=oneshot\n"
            "ExecStart=/usr/bin/python3 -I /usr/lib/rikuri-installer/rikuri_install.py show-failure\n"
            "StandardOutput=journal+console\nStandardError=journal+console\n" % TITLE)


def configure(console: str, target: str, root: str) -> None:
    if console not in CONSOLES:
        raise ValueError("the console must be one of %s" % ", ".join(sorted(CONSOLES)))
    _check_target(target)
    files = {
        "usr/lib/image-builder/bootc/iso.yaml": iso_yaml(console),
        "usr/lib/systemd/system/rikuri-installer.service": unit(console),
        "usr/lib/systemd/system/rikuri-installer-failed.service": failed_unit(),
        CONF.lstrip("/"): json.dumps({"target": target, "kargs": CONSOLES[console][1]}) + "\n",
    }
    for rel, text in files.items():
        path = os.path.join(root, rel)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", encoding="utf-8") as f:
            f.write(text)


def main(argv) -> int:
    if argv[:1] == ["configure"]:
        import argparse
        p = argparse.ArgumentParser(prog="rikuri_install.py configure")
        p.add_argument("--console", required=True)
        p.add_argument("--target", required=True)
        p.add_argument("--root", required=True)
        a = p.parse_args(argv[1:])
        configure(a.console, a.target, a.root)
        return 0
    if argv[:1] == ["show-failure"]:
        print(show_failure(read_error(), unit_journal()), end="", flush=True)
        return 0
    subprocess.call(["dmesg", "-n", "1"])   # kernel messages off the console while it asks
    return guarded(System())


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
