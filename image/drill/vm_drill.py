#!/usr/bin/env python3
"""The OS image's rollback drill, in a VM: stage 1 changes 3 and 4.

    vm_drill.py --image <local image> --workdir <dir> --artifacts <dir> --registry <registry>

Runs only on an x86_64 Linux runner with KVM, sudo, podman, QEMU, OVMF and swtpm
(.github/workflows/image.yml, job drill). It installs the image with the
image's own `bootc install to-filesystem` onto a raw disk partitioned as the
USB installer does (a separate /boot; S5 step 2) with the root in a LUKS2
volume (S5 step 3), boots it under QEMU with a software TPM, types the
volume's throwaway recovery passphrase at the first boot's prompt (the runner
has no TPM to seal to), seals the volume inside the VM with the installer's
own step ("sealed in the VM"; owner, 2026-12-07, option 1), so every later
boot opens it with the TPM and no one there, and
checks, failing on any miss:

  first boot   greenboot passes; its journal shows Fedora's DNS check (D9) and
               update-platforms check (owner, 2026-10-24) skipped; the
               unapplied-update check ran.
  case 1       a staged update whose required check fails rolls back by itself
               to the installed image, with a /var marker intact.
  case 2b      an update whose finalize fails leaves the node on the installed
               image, with the check's "was never applied" in the journal,
               also after one more reboot (D22, greenboot-rs #219), and no
               boot counter at its first boot, read with greenboot's check
               held before the node's pre-check (N1, 2026-11-20).
  case 3       a power cut after greenboot armed its trigger and before the
               update was written does the same. The cut is deterministic: a
               drop-in in /run holds finalize's stop (greenboot's trigger stops
               first), and the VM is killed during the hold; no boot counter
               at the next boot either.
  containers range
               rikuri-containers-subid added Podman's range to /etc/subuid and
               /etc/subgid in the first boot, and greenboot's wanted check of
               it passed; after the cases both files read
               as they did then; last, a --userns=auto container starts
               (docs/build-records/2026-10-24-drill-first-boot-and-finalize.md).
  case 4       the node's own `bootc switch` refuses an unsigned image named
               ghcr.io/rikuripi/rikurinode, for the policy's reason ("no
               signature exists"), and stages nothing.
  case 5       it stages the first published image (2b), signed with the
               project's key: bootc status names exactly that name and digest.
               Cases 4 and 5 run last; the staged update meets no reboot
               (docs/build-records/2026-10-29-node-refuses-unsigned.md).
  boot cause   rikuri-boot-cause records each boot's cause (D22): first-boot at
               the first boot, with its unit active and the control plane's
               heartbeat fresh; update-applied and then rolled-back in case 1;
               clean after case 2b's shutdown, whose update was not applied;
               power-cut in case 3, dated by the last heartbeat before the
               shutdown (docs/build-records/2026-11-19-boot-cause-record.md).

The VM gets a key made for this run (root, on the drill's disk only; the image
is unchanged) and a user-mode network restricted to one forwarded SSH port on
loopback and one forward out, to a registry (--registry, distribution's
release) on the CI machine's loopback: it has no other network. Into that
registry go the published image with its signature (copied from ghcr.io by
the CI machine) and the image under test, unsigned. In the VM, two files
beside the shipped ones read the image's name from it; the policy and keys
are the image's own. The cases are those of
docs/build-records/2026-10-21-greenboot-drill-parallels.md, run there by hand.
Evidence goes to --artifacts. Record: docs/build-records/2026-10-22-ci-vm-drill.md
"""
from __future__ import annotations

import argparse
import base64
import hashlib
import json
import os
import re
import secrets
import socket
import ssl
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))   # python3 -I leaves this folder out
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), os.pardir, "installer"))
import signature_policy as sp  # noqa: E402
import rikuri_install as ri  # noqa: E402
import install_test as it  # noqa: E402  (its software TPM, and how a LUKS header's seals read)

OVMF_CODE = "/usr/share/OVMF/OVMF_CODE_4M.fd"
OVMF_VARS = "/usr/share/OVMF/OVMF_VARS_4M.fd"
PORT = 2222
DISK_SIZE = "20G"
POWER_CUT_AFTER_S = 30
DROPIN_DIR = "/run/systemd/system/ostree-finalize-staged.service.d"
DROPIN = DROPIN_DIR + "/99-drill.conf"
FINALIZE_FAILS = "[Service]\nExecStop=\nExecStop=/usr/bin/false\n"
FINALIZE_HOLDS = ("[Service]\nExecStop=\nExecStop=/usr/bin/sleep 240\n"
                  "ExecStop=/usr/bin/ostree admin finalize-staged\n")
MARKER = "/var/drill-marker"
# The first boot's passphrase prompt on the serial console: systemd's console agent says "Please
# enter passphrase for disk …", Plymouth's text mode the same words.
#
# The console interleaves systemd's status lines with the kernel's copy of the journal and drops
# characters, so a line can come out with spaces doubled or a colour code between its words (CI run
# 47912483217: both copies of "Finished systemd-cryptsetup@" garbled, the volume open, the drill timed
# out). These patterns are searched in the console's text without its escape sequences (it.clean, the
# install test's own), with any run of whitespace between words.
PASSPHRASE_PROMPT = re.compile(r"passphrase\s+for\s+disk", re.IGNORECASE)
# The volume is open: systemd's line once it is set up ("Finished systemd-cryptsetup@luks\x2d….service"),
# or the initrd finding its root device, which lives inside the volume. Each comes twice (status line
# and kernel copy), so one garbled copy is not enough to miss it. Not signs: cryptsetup.target (reached
# when the unit fails too) and the password agent's "finished successfully" (a wrong passphrase too).
UNLOCKED = re.compile(r"Finished\s+systemd-cryptsetup@|Reached\s+target\s+initrd-root-device\.target")
# D22's rollback rule (2026-11-20): greenboot's check held, by a drop-in after
# the node's own pre-check, while a flag in /var exists; /etc carries the
# drop-in into the new deployment, and /var the flag.
HOLD_FLAG = "/var/lib/rikuri-drill/hold-greenboot"
HOLD_DROPIN = "/etc/systemd/system/greenboot-healthcheck.service.d/99-drill-hold.conf"
GREENBOOT_HOLDS = "[Service]\nExecStartPre=/usr/bin/sh -c 'while [ -e %s ]; do sleep 1; done'\n" % HOLD_FLAG
# N1 (2026-11-20): the same hold, before the node's pre-check (`10-` sorts
# before its `50-`), to read the counter GRUB left at an unchanged image's first
# boot, before the pre-check clears anything.
HOLD_FIRST_DROPIN = "/etc/systemd/system/greenboot-healthcheck.service.d/10-drill-hold-first.conf"
# Case 2e: the staged update cancelled in the shutdown, after the node's note
# (its drop-in is 50-) and before ostree's finalize; in /run, for that boot only.
# docs/build-records/2026-11-20-boot-counter-cancelled.md
CANCEL_DROPIN = "/run/systemd/system/greenboot-set-rollback-trigger.service.d/99-drill-cancel.conf"
CANCELS = "[Service]\nExecStop=/usr/bin/ostree admin undeploy 0\n"
# Case 3b: a power cut seconds after the node's own grubenv write, made by its
# edit_grubenv (the clear's, the arm's and the give-back's) with the flush the fix
# adds. GRUB ignores ext4's journal, and after the cut Linux reads the new grubenv
# (e2fsck replays the journal): a stale read shows only when the write sets the
# counter, as here. GRUB counted (boot_counter 2) only if it read the write; 3 is
# grubenv as before it, read by Linux after GRUB found no counter to count
# (docs/build-records/2026-11-22-grubenv-flush-node-write.md; the experiment, run
# 44944602844: a lone write read stale after a cut at 1-30 s, 12 of 12).
BASELINE_3B = ("mount -o remount,rw /boot && grub2-editenv /boot/grub2/grubenv unset boot_counter boot_success; "
               "rc=$?; mount -o remount,bind,ro /boot; exit $rc")
FREEZE = "fsfreeze -f /boot; fsfreeze -u /boot"
FILEFRAG = "filefrag -v /boot/grub2/grubenv"
NODE_PROGRAM = "/usr/libexec/rikuri/greenboot-unapplied-update"
# The node's own write, loaded from its program (its __main__ block does not run).
NODE_WRITE = ("python3 -I -c 'import importlib.machinery as m, importlib.util as u; "
              "l = m.SourceFileLoader(\"node\", \"%s\"); n = u.module_from_spec(u.spec_from_loader(\"node\", l)); "
              "l.exec_module(n); raise SystemExit(n.edit_grubenv(n.default_run, n.read_mountinfo, "
              "[\"set\", \"boot_counter=3\", \"boot_success=0\"], \"set boot_counter (drill)\", \"case 3b\"))'"
              "; echo \"rc=$?\"" % NODE_PROGRAM)
FLUSH_UNIT = "rikuri-grubenv-flush.service"
FLUSH_FAILED = "grubenv-flush: FAILED|FAILED to write grubenv's journal home"
LEFT_WRITABLE = "/boot left writable"   # edit_grubenv's line when /boot's remount back to read-only failed
CASE3B_JOURNAL = FLUSH_FAILED + "|" + LEFT_WRITABLE
# Case 3b's search for lines that must be absent. journalctl exits 1 on an error and may on no match,
# so its standard error is kept apart; with -q its standard output is the matches alone. The command's
# own exit is 0 only when the temporary file, the copy and its removal all worked, so vm() returns it.
CASE3B_SEARCH = ('e=$(mktemp) || exit 1; journalctl -q --no-pager -o cat --grep "%s" 2>"$e"; echo "rc=$?"; '
                 'sed "s/^/stderr: /" "$e" && rm -f "$e"' % CASE3B_JOURNAL)
CUT_WITHIN_S = 8    # well inside the 1-30 s the experiment read stale (run 44944602844)
GIVEN_BACK = "/var/lib/rikuri/boot-count-given-back"
# The node's pre-check has decided this boot: its last line on each path.
RULE_DECIDED = re.compile(r"rikuri-unapplied-update: .*(it counts|this boot counts|nothing to give back|"
                          r"nothing given back|recorded in /var/lib/rikuri/boot-count-given-back|FAILED|"
                          r"could not be written)")
NEVER_APPLIED = "was never applied"
DNS_SKIPPED = "Skipping disabled script: 01_repository_dns_check.sh"
PLATFORMS_SKIPPED = "Skipping disabled script: 01_update_platforms_check.sh"
ROLLED_BACK = "Boot counter exhausted and next-deployment-id is set - initiating rollback"
BROKEN = "localhost/rikuri-os:broken"
BOOT_CAUSES = "/var/lib/rikuri/boot-cause/history.jsonl"
HEARTBEAT = "/var/lib/rikuri/control-plane/heartbeat"
HEARTBEAT_FRESH_S = 120
# Case 3's last heartbeat: at most one beat (60 s) before the reboot is asked
# for, and none after the control plane stops early in the shutdown.
POWER_CUT_BEFORE_S = 70
POWER_CUT_AFTER_REBOOT_S = 60
# The sentence (docs/build-records/2026-11-19-boot-cause-sentence.md): this
# boot's entry, which the boot service writes and the control plane reads, and
# /api/status as greenboot's check asks it, on the node's own loopback (no
# session there). The script goes in base64, which the shell takes as it is,
# to `python3 -I -`. Its TLS is not checked: the drill's other checks do that;
# this one reads the report.
THIS_BOOT = "/run/rikuri-boot-cause/this-boot.json"
STATUS_SCRIPT = """import socket, ssl, sys
ctx = ssl.create_default_context()
ctx.check_hostname = False
ctx.verify_mode = ssl.CERT_NONE
with socket.create_connection(("127.0.0.1", 443), timeout=10) as raw:
    with ctx.wrap_socket(raw, server_hostname="localhost") as conn:
        conn.sendall(b"GET /api/status HTTP/1.1\\r\\nHost: localhost\\r\\nConnection: close\\r\\n\\r\\n")
        data = b""
        while len(data) < 65536:
            chunk = conn.recv(4096)
            if not chunk:
                break
            data += chunk
sys.stdout.write(data.decode("utf-8", "replace"))
"""
STATUS_COMMAND = "echo %s | base64 -d | python3 -I -" % base64.b64encode(STATUS_SCRIPT.encode("ascii")).decode("ascii")
STATUS_TRIES = 12
STATUS_PAUSE_S = 5
# The journal of the boot that shut down: finalize's stop, ostree's own error,
# and when the EFI partition's automount on /boot went (the race, in
# docs/build-records/2026-11-11-case1-finalize-race.md).
FINALIZE_JOURNAL = "-b -1 -u ostree-finalize-staged.service -u boot.automount"
# ostree itself: not rpm-ostree, not ostree-prepare-root.
OSTREE_ERROR = re.compile(r"(?<![\w-])ostree\[\d+\]: (error: .*)$", re.M)
# The image masks the EFI partition's automount on /boot, so that ostree's /boot
# is the only one (docs/build-records/2026-11-11-boot-automount-mask.md).
SHOW_BOOT_AUTOMOUNT = "systemctl show -p LoadState -p ActiveState boot.automount"
BOOT_FSTYPES = "findmnt -n -o FSTYPE /boot"
# Stage 1: no shell login by default (docs/build-records/2026-11-24-no-shell-login.md).
# The drill's own key and kernel argument are allowed for; nothing else is.
# debug-shell.service gives a root shell on tty9 with no login.
SHOW_SSHD = "systemctl show -p Id -p LoadState -p UnitFileState sshd.service sshd.socket debug-shell.service"
CLOSED_UNITS = ("sshd.service", "sshd.socket", "debug-shell.service")
# Each account's name, its password field's first character and its length,
# and (passwd) its UID: never the field itself. pipefail: a getent that failed
# fails the command, so the reading is None.
ACCOUNTS = "set -o pipefail; getent passwd | awk -F: '{print $1 \":\" substr($2, 1, 1) \":\" length($2) \":\" $3}'"
PASSWORDS = "set -o pipefail; getent shadow | awk -F: '{print $1 \":\" substr($2, 1, 1) \":\" length($2)}'"
KEY_FILES = ("find -H /etc /root /home /var/roothome /var/home -name 'authorized_keys*' -type f "
             "-exec realpath {} + 2>/dev/null | sort -u | while read -r f; do echo \"file=$f\"; cat \"$f\"; echo; done")
# An ExecStart= that starts agetty with --autologin or -a (-a root, -aroot): a
# console that logs in by itself.
AUTOLOGIN = ("grep -rlE --include='*.service' --include='*.conf' "
             "-e 'ExecStart=.*agetty.*(--autologin|[[:space:]]-a)' /etc/systemd /usr/lib/systemd /run/systemd; "
             'echo "rc=$?"')
CMDLINE = "cat /proc/cmdline"
# The drill's own kernel arguments (install_argv); every other one is checked.
DRILL_KARGS = ("console=ttyS0", "systemd.wants=sshd.service")
# A kernel argument that gives a shell, or a credential, with no login. systemd
# reads - and _ in an argument's name alike (systemd.debug-shell), so a name is
# compared with each - as _ (repair 2, verifier nit A).
SHELL_KARGS = ("init=", "rd.break", "systemd.debug_shell", "rd.systemd.debug_shell", "systemd.set_credential",
               "systemd.wants=", "systemd.unit=", "SYSTEMD_SULOGIN_FORCE")
# Credentials agetty and login read (agetty.autologin, login.noauth): from the
# credential stores, or as systemd imported them at this boot (the kernel
# command line, SMBIOS).
CREDENTIALS = ("find /etc/credstore /etc/credstore.encrypted /run/credstore /run/credstore.encrypted "
               "/usr/lib/credstore /run/credentials/@system -mindepth 1 -maxdepth 1 -printf '%f\\n' "
               '2>/dev/null; echo "rc=done"')
LOGIN_CREDENTIALS = ("agetty.", "login.")
# Every enablement link for sshd in every folder systemd reads units from, as
# systemd-analyze lists them, with folder links followed
# (docs/build-records/2026-11-24-drill-sshd-runtime.md; repair 1, verifier
# I-1: /usr/local/lib/systemd/system and linked .wants folders count). A
# systemd-analyze or find that fails fails the search. The drill's
# systemd.wants=sshd.service makes systemd's debug generator write DRILL_LINK
# for that boot only (observed in run 45525627662); systemctl reports it as
# enabled-runtime. No other link explains that state.
SSHD_LINKS = ("set -o pipefail; systemd-analyze unit-paths | { rc=0; while read -r dir; do "
              "[ -d \"$dir\" ] || continue; "
              "find -L \"$dir\" \\( -path '*.wants/*' -o -path '*.requires/*' -o -path '*.upholds/*' \\) "
              "\\( -name sshd.service -o -name sshd.socket \\) -print || rc=1; done; exit $rc; }; "
              "echo \"rc=$?\"")
DRILL_LINK = "/run/systemd/generator.early/default.target.wants/sshd.service"
DRILL_WANTS = "systemd.wants=sshd.service"
# Login's UID_MIN to UID_MAX (1000-60000), and systemd-homed's 60001-60513.
HUMAN_UIDS = range(1000, 60514)
TRIGGER_STOPPED = re.compile(r"Stopped [^\n]*Greenboot Rollback trigger")
SUBID_LINE = "containers:2147483647:2147483648"
SUBID_FILES = ("/etc/subuid", "/etc/subgid")
SUBID_WANTED = "/usr/lib/greenboot/check/wanted.d/50-rikuri-containers-subid"
# 2c: the drill's registry, on the CI machine at sp.REG, is this address in the VM (one guestfwd).
MIRROR_IN_VM = "10.0.2.100:5000"
MIRROR_REPO = MIRROR_IN_VM + "/rikuripi/rikurinode"
MIRROR_CONF = "/etc/containers/registries.conf.d/99-drill-registry.conf"
MIRROR_REGISTRIES_D = "/etc/containers/registries.d/drill-registry.yaml"
MIRROR_FILES = (MIRROR_CONF, MIRROR_REGISTRIES_D)
# The first published image, signed with the project's key (2b, run 40794568497).
SIGNED_REF = sp.IMAGE_REPO + ":44.20261029.1"
SIGNED_DIGEST = "sha256:c984d651db4f15be5dac56fcd974d230bc248536fade4ceee29323abadfdecfd"
UNSIGNED_REF = sp.IMAGE_REPO + ":drill-unsigned"
# bootc's image proxy answers OpenImage with the policy's own reason, without skopeo's
# "Source image rejected: " (CI run 40933775613, repair 2).
BOOTC_REFUSED = "failed to invoke method OpenImage: " + sp.NO_SIGNATURE


# 5c.1: the control plane's two ports, forwarded to the CI machine's loopback only
# (docs/build-records/2026-11-06-5c1-control-plane-on-node.md).
HTTP_PORT = 8080
HTTPS_PORT = 8443
CP_USER = "rikuri-control"
SERVER_NAME = "localhost"
# 5c.2: the name mDNS answers and the certificate carries; the hostname behind it.
NODE_NAME = "rikurisetup.local"
NODE_HOSTNAME = "rikurisetup"
ALLOWED_PORTS = frozenset({22, 80, 443})
CP_REQUIRED = "/usr/lib/greenboot/check/required.d/50-rikuri-control-plane"
SHOW_CP = "systemctl show -p ActiveState -p SubState -p MainPID rikuri-control-plane.service"
SHOW_SCREEN = "systemctl show -p ActiveState -p SubState -p TTYPath -p User rikuri-claim-screen.service"
POLICY_INFO = "firewall-cmd --info-policy=rikuri-node"
RESTART_SCREEN = "systemctl restart rikuri-claim-screen.service"
# The route to TEST-NET-1, as console::lan_address asks for it: its source is the address the screen must show.
PROBE_ROUTE = "ip -4 route get 192.0.2.1"
TTY1_TEXT = "cat /dev/vcs1"
# Owner directive 11 (2026-12-11): the monitor shows tty1 by itself, and no login runs
# there (Fedora 45's kmscon, getty or autovt would each take it from the claim screen).
ACTIVE_VT = "cat /sys/class/tty/tty0/active"
# systemctl is-active exits non-zero unless a unit is active, and vm() drops the
# output of a non-zero exit, so the exit is added as a last line and the command
# exits 0 (as AUTOLOGIN does; repair 1, verifier finding 1).
TTY1_LOGINS = ("systemctl is-active getty@tty1.service autovt@tty1.service kmsconvt@tty1.service; "
               'echo "rc=$?"')
# The interface of the guest's global IPv4 address, the one PROBE_ROUTE_ADD routes on.
NIC = "ip -o -4 addr show scope global | awk '{print $2; exit}'"
# The drill's network (restrict=on) has no default route, as a node without its
# router: a host route to the probe, on the interface of the guest's address,
# lets the screen find that address. No gateway is assumed; nothing is sent.
PROBE_ROUTE_ADD = ("dev=$(" + NIC + ") && "
                   "ip route replace 192.0.2.1/32 dev \"$dev\"")
PROBE_ROUTE_DEL = "ip route del 192.0.2.1/32"
SCREEN_READS = 10
# The daemon looks at its address every 60 s (address::EVERY): the certificate
# names the guest's address within a minute of the probe's route, so 30 tries
# 5 s apart wait well past one look.
ADDRESS_TRIES = 30
HOSTNAME_CMD = "cat /proc/sys/kernel/hostname"   # the kernel's name now, runtime truth
MDNS_STATUS = "resolvectl mdns"
UDP_LISTEN = "ss -Huln"
# The guest's global IPv4 address with its prefix, read before the probe has a route.
GUEST_ADDRESS = "ip -o -4 addr show scope global | awk '{print $4; exit}'"
# The service's process and its restarts, compared around the follow.
SHOW_CP_RUN = "systemctl show -p MainPID -p NRestarts rikuri-control-plane.service"
MDNS_PORT = 5353
# PLAT-01 (docs/build-records/2026-11-10-plat01-mdns-allow-list.md): a container
# on podman's default network brings its bridge and a veth up; the allow-list's
# units must leave mDNS on the NIC only.
MDNS_CONTAINER = "drill-mdns"
MDNS_RUN = "podman run -d --rm --name " + MDNS_CONTAINER + " --read-only %s sleep 600 && echo started"
MDNS_STOP = "podman stop -t 1 " + MDNS_CONTAINER
BRIDGE = "podman0"
_ONESHOT = "systemctl show -p Result -p ExecMainStatus -p ExecMainStartTimestampMonotonic "
SHOW_MDNS_LINKS = _ONESHOT + "rikuri-mdns-links.service"
SHOW_MDNS_BRIDGE = _ONESHOT + "rikuri-mdns-links@" + BRIDGE + ".service"
MDNS_READS = 10
LLMNR_PORT = 5355
MAX_BYTES = 64 * 1024


class DrillFailure(Exception):
    pass


def qemu_argv(disk: str, vars_fd: str, serial_log: str, port: int, pidfile: str,
              tpm_sock=None, console=None, qmp=None) -> list:
    """The drill's VM. `tpm_sock`: its software TPM's socket (S5 step 3). `console`: a socket on
    which the drill can type at the serial console (the first boot's passphrase prompt); the
    console is logged to `serial_log` either way."""
    if console:
        serial = ["-chardev", "socket,id=con0,path=%s,server=on,wait=off,logfile=%s" % (console, serial_log),
                  "-serial", "chardev:con0"]
    else:
        serial = ["-serial", "file:" + serial_log]
    tpm = ["-chardev", "socket,id=chrtpm,path=" + tpm_sock, "-tpmdev", "emulator,id=tpm0,chardev=chrtpm",
           "-device", "tpm-tis,tpmdev=tpm0"] if tpm_sock else []
    # `qmp`: the monitor socket the drill presses keys through (the update drill's menu on tty1).
    monitor = ["-qmp", "unix:%s,server=on,wait=off" % qmp] if qmp else []
    return ["qemu-system-x86_64", "-enable-kvm", "-machine", "q35", "-cpu", "host",
            "-smp", "2", "-m", "4096",
            "-drive", "if=pflash,format=raw,unit=0,readonly=on,file=" + OVMF_CODE,
            "-drive", "if=pflash,format=raw,unit=1,file=" + vars_fd,
            "-drive", "if=virtio,format=raw,file=" + disk,
            # guestfwd's cmd: starts nc for each connection; a tcp: target would be
            # connected once, at QEMU's start, before the registry runs (CI run 40932208792).
            # 5c.1: and the control plane's 80 and 443, reached from the CI machine as a LAN browser would.
            "-netdev", "user,id=n0,restrict=on,hostfwd=tcp:127.0.0.1:%d-:22,hostfwd=tcp:127.0.0.1:%d-:80,"
            "hostfwd=tcp:127.0.0.1:%d-:443,guestfwd=tcp:%s-cmd:nc -N %s"
            % (port, HTTP_PORT, HTTPS_PORT, MIRROR_IN_VM, sp.REG.replace(":", " ")),
            "-device", "virtio-net-pci,netdev=n0"] + tpm + serial + monitor + [
            "-display", "none", "-daemonize", "-pidfile", pidfile]


# The node's filesystems and its LUKS volume are made by the node image's own tools, as on the
# stick (the runner may lack mkfs.fat and cryptsetup, and its mkfs.ext4 is not the node's); the
# table and the mounts by the runner's. --ipc=host: device-mapper's udev handshake needs the host's
# IPC namespace (bootc #2089: it deadlocks in a container's own).
IN_IMAGE = ("mkfs.fat", "mkfs.ext4", "cryptsetup")


def in_image(image: str, argv: list) -> list:
    # -i: the passphrase reaches cryptsetup on standard input, which podman passes only with it
    # (CI run 47771056226: luksFormat failed without it).
    return ["podman", "run", "--rm", "-i", "--privileged", "--network=none", "--ipc=host",
            "--security-opt", "label=type:unconfined_t", "-v", "/dev:/dev", image] + argv


def prepare_steps(image: str, loop: str, target: str, volume: str, key: str) -> list:
    """The installer's own steps (rikuri_install.prepare_steps) on the drill's loop device, so the
    drill's node has the layout an installed node has: a separate /boot (S5 step 2) and the root
    filesystem in a LUKS2 volume (S5 step 3). All but the seal to the TPM: the runner has none, so
    the drill seals the volume inside its VM, to the VM's software TPM (Drill.seal; owner,
    2026-12-07, option 1)."""
    steps = []
    for argv, stdin in ri.prepare_steps(loop, volume, key, target):
        if argv == ri.seal_argv(ri.partition(loop, 4)):
            continue
        if argv[0] in IN_IMAGE:
            argv = in_image(image, argv)
        steps.append((argv, stdin))
    return steps


def layout_of(text: str):
    """[(name, TYPE)] of each partition in sfdisk -J's output, types in capitals; None if it is
    not a GPT table it can read."""
    try:
        table = json.loads(text)["partitiontable"]
        if table["label"] != "gpt":
            return None
        return [(p["name"], p["type"].upper()) for p in table["partitions"]]
    except (ValueError, KeyError, TypeError, AttributeError):
        return None


def install_argv(image: str, workdir: str, target: str, volume: str) -> list:
    return ["podman", "run", "--rm", "--privileged", "--pid=host",
            "--security-opt", "label=type:unconfined_t",
            "-v", "/var/lib/containers:/var/lib/containers", "-v", "/dev:/dev",
            "-v", workdir + ":/output", "-v", target + ":/target",
            image, "bootc", "install", "to-filesystem", "--generic-image",
            "--skip-fetch-check",
            "--root-ssh-authorized-keys", "/output/key.pub",
            "--karg", "console=ttyS0", "--karg", "systemd.wants=sshd.service"] + [
        word for karg in ri.luks_kargs(volume) for word in ("--karg", karg)] + ["/target"]


# Keys on the VM's keyboard for the update drill's menu (QMP send-key qcodes): the drill presses
# them as the owner would at the N150, so they reach tty1, where the menu reads, never the serial
# port. A character with no key here is refused, never dropped.
QMP_KEYS = {".": ["dot"], "-": ["minus"], "_": ["shift", "minus"], " ": ["spc"], "\n": ["ret"]}


def qmp_keys(text: str) -> list:
    """One key press (a list of qcodes held together) for each character of text."""
    keys = []
    for c in text:
        if c in QMP_KEYS:
            keys.append(list(QMP_KEYS[c]))
        elif c.isascii() and (c.islower() or c.isdigit()):
            keys.append([c])
        elif c.isascii() and c.isupper():
            keys.append(["shift", c.lower()])
        else:
            raise DrillFailure("no key for %r on the VM's keyboard" % c)
    return keys


def qmp_send_key(keys) -> dict:
    return {"execute": "send-key", "arguments": {"keys": [{"type": "qcode", "data": k} for k in keys]}}


def drill_reports(screen: str, cause: str, digest) -> bool:
    """tty1 shows the update drill's menu with the cause the node recorded for its last
    restart and the booted image's digest, as update-drill's report() writes them."""
    if not digest:
        return False
    text = " ".join(screen.split())
    return ("UPDATE DRILL (stage 1)" in text and ("Why the node last restarted: %s " % cause) in text + " "
            and re.search(r"booted: \S+ \(%s\)" % re.escape(digest[:19]), text) is not None)


def drill_left(screen: str, drill_state: str, claim_state: str, journal: str) -> bool:
    """The owner left the update drill with EXIT: tty1 shows the claim screen again and not
    the menu, the drill's unit has stopped without failing, the claim screen's unit runs,
    and update-drill logged that it left with nothing changed. The unit's TTYVTDisallocate
    clears tty1 as the menu ends, so the menu's own goodbye is not left on the screen
    (repair 1, verifier r1 I1)."""
    text = " ".join((screen or "").split())
    return ("Rikuri Node" in text and "UPDATE DRILL" not in text
            and drill_state.strip() == "inactive" and claim_state.strip() == "active"
            and "update-drill: left the drill; nothing changed" in (journal or ""))


def ssh_argv(key: str, port: int, command: str) -> list:
    # The VM is the one this run just started, reached on loopback; its host
    # key is new every run, so there is nothing to pin it against.
    return ["ssh", "-i", key, "-p", str(port),
            "-o", "BatchMode=yes", "-o", "IdentitiesOnly=yes", "-o", "PasswordAuthentication=no",
            "-o", "StrictHostKeyChecking=no", "-o", "UserKnownHostsFile=/dev/null",
            "-o", "ConnectTimeout=5", "-o", "LogLevel=ERROR",
            "root@127.0.0.1", command]


def _deployment(text: str, which: str):
    try:
        image = json.loads(text)["status"][which]["image"]
        ref, digest = image["image"]["image"], image["imageDigest"]
    except (ValueError, KeyError, TypeError):
        return None
    if not (isinstance(ref, str) and ref and isinstance(digest, str) and digest):
        return None
    return ref, digest


def booted(text: str):
    """(image reference, digest) of the booted deployment, or None."""
    return _deployment(text, "booted")


def rollback(text: str):
    return _deployment(text, "rollback")


def staged(text: str):
    """(image reference, digest) of the staged deployment, or None."""
    return _deployment(text, "staged")


def staged_download_only(text: str) -> bool:
    """True when bootc status --json says the staged deployment is locked for
    finalization (bootc 1.17.1, status.staged.downloadOnly)."""
    try:
        return json.loads(text)["status"]["staged"]["downloadOnly"] is True
    except (ValueError, KeyError, TypeError):
        return False


def case1_outcome(text: str, installed_digest: str):
    """Case 1 after its switch to the broken image: "rolled back" (greenboot
    did, and the installed image is booted), "never applied" (the installed
    image is booted with nothing staged and no rollback: the update was
    dropped at shutdown), or None while there is still something to wait for."""
    now = booted(text)
    if not now or now[1] != installed_digest:
        return None
    back = rollback(text)
    if back and back[0] == BROKEN:
        return "rolled back"
    if back is None and staged(text) is None:
        return "never applied"
    return None


def boot_automount_masked(show, fstypes) -> bool:
    """boot.automount is masked and not running, and /boot is one ext4 mount:
    the installer's boot partition (rikuri_install.prepare_steps, S5 step 2), with no autofs
    and no EFI partition there."""
    if show is None or fstypes is None:
        return False
    props = dict(line.split("=", 1) for line in show.splitlines() if "=" in line)
    return (props.get("LoadState") == "masked" and props.get("ActiveState") == "inactive"
            and fstypes.split() == ["ext4"])


def _key(line: str):
    """An authorized_keys line's key type and blob, or None for a blank line or a comment."""
    fields = line.split()
    if not fields or fields[0].startswith("#"):
        return None
    # A line may start with options; the key is the first field that names a key type.
    for i, field in enumerate(fields[:-1]):
        if field.startswith(("ssh-", "ecdsa-", "sk-")):
            return (field, fields[i + 1])
    return ("unreadable", line.strip())


def _karg_name(arg: str) -> str:
    """A kernel argument with each - in its name read as _, as systemd reads it."""
    name, sep, value = arg.partition("=")
    return name.replace("-", "_") + sep + value


def shell_login_closed(sshd, accounts, passwords, keys, autologin, cmdline, credentials, links, drill_key):
    """No shell login is enabled on the node but the drill's own: sshd's
    service and socket, and debug-shell.service, are disabled, masked or not
    installed, except sshd.service enabled at run time by the drill's own
    kernel argument alone (DRILL_LINK its only link, none for the socket);
    every account's password is locked, none empty, and none is a
    human's (HUMAN_UIDS); every authorized key found is the drill's, and one
    is found; no systemd unit or drop-in starts agetty with --autologin or -a;
    no kernel argument but the drill's gives a shell or a credential; no
    agetty or login credential is stored or imported. Any reading that is
    None (its command failed) fails. Returns (ok, detail)."""
    parts, ok = [], True
    readings = (("sshd", sshd), ("accounts", accounts), ("passwords", passwords), ("keys", keys),
                ("autologin", autologin), ("cmdline", cmdline), ("credentials", credentials),
                ("links", links), ("the drill's key", drill_key))
    missing = [name for name, value in readings if value is None]
    if missing:
        return False, "not read: %s" % ", ".join(missing)
    link_lines = [line.strip() for line in links.splitlines() if line.strip()]
    searched = bool(link_lines) and link_lines[-1] == "rc=0"
    found_links = link_lines[:-1] if searched else []
    elsewhere = [path for path in found_links if path != DRILL_LINK]
    drill_start = DRILL_WANTS in cmdline.split() and bool(found_links) and not elsewhere
    units = {}
    for block in sshd.strip().split("\n\n"):
        props = dict(line.split("=", 1) for line in block.splitlines() if "=" in line)
        if "Id" in props:
            units[props["Id"]] = props
    for unit in CLOSED_UNITS:
        props = units.get(unit)
        if props is None:
            state, closed = "not reported", False
        elif props.get("LoadState") == "not-found":
            state, closed = "not installed", True
        else:
            state = props.get("UnitFileState") or "no state"
            closed = state in ("disabled", "masked")
            if unit == "sshd.service" and state == "enabled-runtime" and drill_start:
                state, closed = "enabled-runtime, by the drill's kernel argument", True
        ok = ok and closed
        parts.append("%s: %s" % (unit, state))
    ok = ok and searched and not elsewhere
    parts.append("enablement links: %s" % ((", ".join(found_links) or "none") if searched else "not searched"))
    open_pw, humans, names = [], [], set()
    for line in accounts.splitlines():
        fields = line.split(":")
        if len(fields) != 4 or not fields[2].isdigit() or not fields[3].isdigit():
            open_pw.append("unreadable %r" % line)
            continue
        name, first, length, uid = fields[0], fields[1], int(fields[2]), int(fields[3])
        names.add(name)
        if not ((first == "x" and length == 1) or first in ("!", "*")):
            open_pw.append(name)
        if uid in HUMAN_UIDS:
            humans.append(name)
    shadowed = set()
    for line in passwords.splitlines():
        fields = line.split(":")
        if len(fields) != 3 or not fields[2].isdigit():
            open_pw.append("unreadable %r" % line)
            continue
        name, first, length = fields[0], fields[1], int(fields[2])
        shadowed.add(name)
        if length == 0 or first not in ("!", "*"):
            open_pw.append(name)
    if "root" not in names or "root" not in shadowed:
        open_pw.append("root not listed")
    ok = ok and not open_pw and not humans
    parts.append("accounts with a password: %s" % (", ".join(open_pw) or "none"))
    parts.append("human accounts: %s" % (", ".join(humans) or "none"))
    want = _key(drill_key)
    found, others, where = 0, [], []
    for line in keys.splitlines():
        if line.startswith("file="):
            where.append(line[len("file="):])
            continue
        key = _key(line)
        if key is None:
            continue
        found += 1
        if key != want:
            others.append(key[0])
    ok = ok and found > 0 and not others and want is not None
    parts.append("authorized keys: %d, the drill's only: %s (%s)"
                 % (found, found > 0 and not others, ", ".join(where) or "no file"))
    lines = [line for line in autologin.splitlines() if line.strip()]
    quiet = lines == ["rc=1"]
    ok = ok and quiet
    parts.append("autologin: %s" % ("none" if quiet else "; ".join(lines) or "no answer"))
    kargs = [a for a in cmdline.split()
             if a not in DRILL_KARGS and _karg_name(a).startswith(SHELL_KARGS)]
    ok = ok and bool(cmdline.split()) and not kargs
    parts.append("kernel arguments for a shell: %s" % (", ".join(kargs) or ("none" if cmdline.split() else "no answer")))
    names_found = [line.strip() for line in credentials.splitlines() if line.strip()]
    done = bool(names_found) and names_found[-1] == "rc=done"
    creds = [n for n in names_found[:-1] if n.startswith(LOGIN_CREDENTIALS)] if done else []
    ok = ok and done and not creds
    parts.append("login credentials: %s" % (", ".join(creds) or ("none" if done else "not searched")))
    return ok, "; ".join(parts)


def finalize_error(journal: str) -> str:
    """ostree's own error lines in a journal, or "" when it has none."""
    return "; ".join(OSTREE_ERROR.findall(journal))


def spec_image(text: str):
    """The image bootc's spec names (what the node follows), or None."""
    try:
        ref = json.loads(text)["spec"]["image"]["image"]
    except (ValueError, KeyError, TypeError):
        return None
    return ref if isinstance(ref, str) and ref else None


def sig_tag(digest: str) -> str:
    """The tag cosign's older format keeps a digest's signature under."""
    return digest.replace(":", "-") + ".sig"


def mirror_conf() -> str:
    """The VM reads the image's name from the drill's registry: a rewrite, never a mirror."""
    return '[[registry]]\nprefix = "%s"\nlocation = "%s"\ninsecure = true\n' % (sp.IMAGE_REPO, MIRROR_REPO)


def seed_argvs(image: str) -> list:
    """Fill the drill's registry: the signed image and its signature, by digest and with no login,
    and the image under test, unsigned. The copies only carry bytes (digests kept); the VM checks."""
    def copy(src, dst):
        return sp.podman_run(image, [], "skopeo", "copy", "-q", "--insecure-policy", "--remove-signatures",
                             "--preserve-digests", "--dest-tls-verify=false", src, dst)
    sig = sig_tag(SIGNED_DIGEST)
    return [copy("docker://%s@%s" % (sp.IMAGE_REPO, SIGNED_DIGEST),
                 "docker://%s:%s" % (sp.LOCAL_REPO, SIGNED_REF.rsplit(":", 1)[1])),
            copy("docker://%s:%s" % (sp.IMAGE_REPO, sig), "docker://%s:%s" % (sp.LOCAL_REPO, sig)),
            ["sudo", "podman", "push", "-q", "--tls-verify=false", image,
             "docker://%s:%s" % (sp.LOCAL_REPO, UNSIGNED_REF.rsplit(":", 1)[1])]]


def unsigned_refused(returncode: int, output: str, status: str) -> bool:
    """Refused for the policy's reason, as the proxy's answer to opening the image,
    and nothing staged in a status that reads."""
    return (returncode != 0 and BOOTC_REFUSED in output and booted(status) is not None
            and staged(status) is None)


def signed_staged(returncode: int, status: str) -> bool:
    """Staged with exactly the published digest, under the name the spec follows."""
    return returncode == 0 and staged(status) == (SIGNED_REF, SIGNED_DIGEST) and spec_image(status) == SIGNED_REF


def trigger_stopped(serial: str, offset: int) -> bool:
    """True once the serial console, after `offset` (its length before this
    reboot), shows greenboot's rollback trigger stopped: the trigger has run,
    and finalize, ordered after it, is next. Colour codes may sit inside the
    line; the pattern spans them."""
    return bool(TRIGGER_STOPPED.search(serial[offset:]))


def first_boot_checks(journal: str) -> dict:
    """What the first-boot check requires of greenboot's journal, by name, in the
    order the check reports them; the boot passes only if each is True."""
    return {"greenboot passed": "health-check passed" in journal,
            "DNS check skipped": DNS_SKIPPED in journal,
            "update-platforms check skipped": PLATFORMS_SKIPPED in journal,
            "the check ran": "rikuri-unapplied-update:" in journal}


def subid_once(text: str) -> bool:
    """True if a subuid or subgid file names Podman's containers range exactly once."""
    return text.splitlines().count(SUBID_LINE) == 1


def subid_added(journal: str) -> bool:
    """True if rikuri-containers-subid's journal says it added the range to both
    files, each on a line of its own (an "added ..., but syncing its folder
    failed" line does not count)."""
    return all(re.search(r"%s: added %s$" % (re.escape(f), re.escape(SUBID_LINE)), journal, re.M)
               for f in SUBID_FILES)


def wanted_passed(journal: str) -> bool:
    """True if greenboot's journal says the image's wanted check of the range succeeded."""
    return ("wanted script %s success!" % SUBID_WANTED) in journal


def subid_unchanged(first: list, now: list) -> bool:
    """True if both files read now as they did at the first boot, with the range once."""
    return len(now) == len(first) == len(SUBID_FILES) and now == first and all(subid_once(t) for t in now)


def unit_ran(show: str) -> bool:
    """`systemctl show -p ActiveState -p Result` of a RemainAfterExit oneshot:
    True only if it ran and succeeded (Result=success alone is also a unit
    that never ran; verifier round 1, nit 3)."""
    lines = show.splitlines()
    return "ActiveState=active" in lines and "Result=success" in lines


def exposed_ports(ss: str) -> set:
    """The TCP ports `ss -Htln` shows listening on anything but loopback."""
    ports = set()
    for line in ss.splitlines():
        fields = line.split()
        if len(fields) < 4:
            continue
        host, _, port = fields[3].rpartition(":")
        host = host.split("%", 1)[0].strip("[]")
        if not port.isdigit() or host.startswith("127.") or host == "::1":
            continue
        ports.add(int(port))
    return ports


def ports_ok(ports: set) -> bool:
    """True if SSH, 80 and 443 listen outside loopback, and nothing else does."""
    return ports == ALLOWED_PORTS


def _show(text: str) -> dict:
    return dict(line.split("=", 1) for line in text.splitlines() if "=" in line)


def main_pid(show: str):
    pid = _show(show).get("MainPID", "")
    return int(pid) if pid.isdigit() and int(pid) > 0 else None


def service_ok(show: str, owner: str) -> bool:
    """The service runs, and its process belongs to the control plane's user."""
    v = _show(show)
    return v.get("ActiveState") == "active" and v.get("SubState") == "running" and owner == CP_USER


def screen_ok(show: str) -> bool:
    """The claim screen runs on tty1 as the control plane's user."""
    v = _show(show)
    return (v.get("ActiveState") == "active" and v.get("SubState") == "running"
            and v.get("TTYPath") == "/dev/tty1" and v.get("User") == CP_USER)


def screen_is_the_monitors(active, logins) -> bool:
    """The console the monitor shows is tty1 (ACTIVE_VT), and each of the three
    login services TTY1_LOGINS names is inactive (masked units read inactive),
    with systemctl's exit saying none is active (non-zero)."""
    lines = (logins or "").splitlines()
    return ((active or "").strip() == "tty1"
            and len(lines) == 4 and lines[:3] == ["inactive"] * 3
            and re.fullmatch(r"rc=[1-9][0-9]*", lines[3]) is not None)


def route_source(route: str):
    """The source address of `ip -4 route get`, or None if it names none."""
    m = re.search(r"\bsrc (\d{1,3}(?:\.\d{1,3}){3})(?!\S)", route or "")
    return m.group(1) if m else None


def shows_address(screen: str, address) -> bool:
    """tty1's text shows `Address:  http://<address>` and nothing longer, for an address not on loopback."""
    if not address or address.startswith("127."):
        return False
    return re.search(r"\bAddress:  http://%s(?!\S)" % re.escape(address), screen or "") is not None


def policy_active(info: str) -> bool:
    """`firewall-cmd --info-policy=rikuri-node`: active, with exactly http, https and mdns."""
    lines = [line.strip() for line in info.splitlines()]
    return bool(lines) and lines[0] == "rikuri-node (active)" and "services: http https mdns" in lines


def mdns_on(status: str, nic: str) -> bool:
    """`resolvectl mdns`: on globally and on the guest's interface, and on no
    loopback link (resolved lists none)."""
    lines = [line.strip() for line in (status or "").splitlines()]
    nic = (nic or "").strip()
    return (bool(nic) and "Global: yes" in lines
            and any(re.fullmatch(r"Link \d+ \(%s\): yes" % re.escape(nic), line) for line in lines)
            and not any(re.fullmatch(r"Link \d+ \(lo\): .*", line) and not line.endswith(": no")
                        for line in lines))


def guest_address(text):
    """The address of `ip -o -4 addr` 's `10.0.2.15/24`, or None if it is not one, or is loopback."""
    m = re.fullmatch(r"(\d{1,3}(?:\.\d{1,3}){3})/\d{1,2}", (text or "").strip())
    return m.group(1) if m and not m.group(1).startswith("127.") else None


def same_run(before: str, after: str) -> bool:
    """The same running process, with the same restart count, in both `systemctl show`s."""
    b, a = _show(before), _show(after)
    return (main_pid(before) is not None and main_pid(before) == main_pid(after)
            and b.get("NRestarts", "").isdigit() and b.get("NRestarts") == a.get("NRestarts"))


def mdns_only(status: str, nic: str) -> bool:
    """`resolvectl mdns` with the bridge up: on globally, `yes` on the NIC and on
    no other link, and the bridge listed and off."""
    lines = [line.strip() for line in (status or "").splitlines()]
    nic = (nic or "").strip()
    links = dict(m.groups() for m in (re.fullmatch(r"Link \d+ \((\S+)\): (\S+)", line) for line in lines) if m)
    return (bool(nic) and "Global: yes" in lines and links.get(nic) == "yes"
            and links.get(BRIDGE) == "no" and [n for n, v in links.items() if v == "yes"] == [nic])


def oneshot_ran(show: str) -> bool:
    """A oneshot unit started in this boot and exited 0 (Result is `success`
    by default, so the start time must be set too)."""
    v = _show(show)
    return (v.get("Result") == "success" and v.get("ExecMainStatus") == "0"
            and v.get("ExecMainStartTimestampMonotonic", "0") not in ("", "0"))


def mdns_listens(ports: set) -> bool:
    """UDP: mDNS's 5353 bound outside loopback, LLMNR's 5355 not."""
    return MDNS_PORT in ports and LLMNR_PORT not in ports


def required_passed(journal: str) -> bool:
    """True if greenboot's journal says the control plane's required check succeeded."""
    return ("required script %s success!" % CP_REQUIRED) in journal


CODE_NOT_SHOWN = "claim code armed and not shown"
# A code as claim::Code::formatted() writes it: ten symbols of the alphabet, in groups of 4, 4 and 2.
CLAIM_CODE = re.compile(r"\b[A-HJKMNP-Z2-9]{4}-[A-HJKMNP-Z2-9]{4}-[A-HJKMNP-Z2-9]{2}\b")


def code_kept_out(journal: str) -> bool:
    """The control plane's journal of this boot: it armed a code at its first
    start and wrote no code there (the journal is kept on disk)."""
    return CODE_NOT_SHOWN in journal and not CLAIM_CODE.search(journal) and "claim_code" not in journal


def parse_http(raw: bytes):
    """(status, body) of an HTTP/1.1 response, or (None, b"") if it is not one."""
    head, _, body = raw.partition(b"\r\n\r\n")
    status = head.split(b"\r\n", 1)[0].split(b" ")
    if len(status) < 2 or not status[0].startswith(b"HTTP/") or not status[1].isdigit():
        return None, b""
    return int(status[1]), body


# 5c.3a: the setup pages' policy, as the control plane sends it (src/ui.rs).
PAGE_CSP = ("default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; font-src 'self'; "
            "connect-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'")
SETUP_REDIRECT = "https://127.0.0.1/setup"   # the plain listener's answer to /setup, as fetch_plain asks
# 5c.3b: the owner's pages, and a claim code no node can show: a real code
# draws only from claim::ALPHABET, which has no 0, 1, I, L or O.
OWNER_PAGES = ("/claim", "/signin")
# 5c.4a, repair 1: the node's name as the hub reads it, as the service's user
# inside the service's own mount namespace (its sandbox: ProtectSystem=strict,
# ProcSubset=pid). A file the service cannot see there would fail this.
NAME_IN_SANDBOX = ('pid="$(systemctl show -p MainPID --value rikuri-control-plane.service)" && '
                   'nsenter --target "$pid" --mount --setuid "$(id -u %s)" --setgid "$(id -g %s)" '
                   'cat /etc/hostname' % (CP_USER, CP_USER))
WRONG_CODE = "0000-0000-00"
# 5c.4b-1: renaming the node (docs/build-records/2026-11-13-5c4b1-rename-engine.md).
# Last, after every check that reaches the node as rikurisetup.local.
RENAMED = "rikuri01"
RENAMED_NAME = RENAMED + ".local"
STATIC_NAME = "cat /etc/hostname"   # the static name hostnamed keeps
_AS_USER = "setpriv --reuid=%s --regid=%s --clear-groups "
# Another user than the service's asks hostnamed itself, never interactively:
# polkit must refuse it. Its status is the last line.
RENAME_AS_OTHER = (_AS_USER % ("nobody", "nobody")
                   + "busctl --allow-interactive-authorization=no call org.freedesktop.hostname1 "
                   "/org/freedesktop/hostname1 org.freedesktop.hostname1 SetStaticHostname sb rikuri99 false"
                   " 2>&1; echo \"exit=$?\"")
# A claim code armed at the console as the service's user, as the runbook's
# rearm is, for the drill's own claim. The code is kept in memory only.
REARM_AS_CP = (_AS_USER % (CP_USER, CP_USER)
               + "env RIKURI_STATE_DIR=/var/lib/rikuri/control-plane /usr/bin/rikuri-control-plane rearm-claim")
RESTART_CP = "systemctl restart rikuri-control-plane.service"
# After its restart the service answers within seconds; 12 tries 5 s apart.
RENAME_TRIES = 12
# 5c.4b-2 (docs/build-records/2026-11-13-5c4b2-naming-page.md): the daemon's
# own lookup, made by another user for a name no node has, so the evidence
# shows the error resolved gives for a name nothing answers (and that no
# polkit rule stands in the way). Kept, never judged: the suggestion is.
LOOKUP_UNUSED = (_AS_USER % ("nobody", "nobody")
                 + "busctl call org.freedesktop.resolve1 /org/freedesktop/resolve1 "
                 "org.freedesktop.resolve1.Manager ResolveHostname isit 0 rikuri98.local 0 6168"
                 " 2>&1; echo \"exit=$?\"")
ALREADY_NAMED = "the node already has a name"

# Household task 4, part (g) (docs/build-records/2026-12-13-household-t4b-election.md;
# option B, P8): once claimed, the node is a household of one and its own
# responder answers rikuri.local beside systemd-resolved, which holds 5353 too.
# Asked from the node itself by multicast from an ephemeral port (a legacy
# query, RFC 6762 §6.7): the responder answers it by unicast, so the answer
# does not depend on resolved taking a response from its own machine.
MDNS_ASK_PY = r'''
import socket, struct, sys
q = struct.pack(">HHHHHH", 0x1234, 0, 1, 0, 0, 0)
for label in ("rikuri", "local"):
    q += bytes([len(label)]) + label.encode()
q += b"\x00" + struct.pack(">HH", 1, 1)
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_TTL, 255)
# Out by the node's own address: the VM has no default route at this step.
s.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_IF, socket.inet_aton(sys.argv[1]))
s.settimeout(3.0)
s.sendto(q, ("224.0.0.251", 5353))
got = False
try:
    while True:
        data, src = s.recvfrom(9000)
        if data[:2] == b"\x12\x34" and struct.unpack(">H", data[6:8])[0] >= 1:
            print("answer from %s: rikuri.local A %s" % (src[0], socket.inet_ntoa(data[-4:])))
            got = True
except socket.timeout:
    pass
if not got:
    print("no answer for rikuri.local")
'''
MDNS_ASK = ("A=$(%s); echo %s | base64 -d | python3 -I - \"${A%%/*}\" 2>&1; echo \"exit=$?\""
            % (GUEST_ADDRESS, base64.b64encode(MDNS_ASK_PY.encode()).decode()))
RESOLVED_ACTIVE = "systemctl is-active systemd-resolved.service"
# The service's own lines about the name, for the case's detail (this boot).
FRONT_DOOR_LOG = ("journalctl -b -u rikuri-control-plane.service --no-pager -o cat"
                  " | grep -E 'rikuri\\.local(: | problem=)' | tail -n 5")
# Asked for at least a minute: host_loop looks for an address every TICK (5 s),
# then probes the name for about 1 s.
FRONT_DOOR_TRIES = 13


def mdns_answers(text: str) -> list:
    """The addresses the ask printed for rikuri.local, in order."""
    return [m.group(1) for m in re.finditer(r"^answer from \S+: rikuri\.local A (\d{1,3}(?:\.\d{1,3}){3})$",
                                            text or "", re.M)]


def front_door_answered(answers: list, guest, resolved: str) -> bool:
    """rikuri.local answered, only with the node's own address, and resolved still running."""
    return bool(answers) and guest is not None and all(a == guest for a in answers) \
        and (resolved or "").strip() == "active"


def again_refused(status, body: bytes) -> bool:
    """A second rename refused as the node words it: 409, the node's error."""
    try:
        reply = json.loads(body)
    except ValueError:
        return False
    return status == 409 and reply == {"error": ALREADY_NAMED}



def http_header(raw: bytes, name: str):
    """The value of header `name` (any case) in an HTTP/1.1 response, or None."""
    head, sep, _ = raw.partition(b"\r\n\r\n")
    if not sep:
        return None
    for line in head.split(b"\r\n")[1:]:
        key, colon, value = line.partition(b":")
        if colon and key.strip().lower() == name.lower().encode():
            return value.strip().decode("latin-1")
    return None


def page_ok(raw: bytes, page: str):
    """(ok, detail): `raw` is the setup page `page` ("certificate" or "secure"),
    as HTML, under the pages' policy, with nosniff, and every script a file of
    the node's own build (no inline or outside script)."""
    status, body = parse_http(raw)
    problems = []
    if status != 200:
        problems.append("status %s" % status)
    ctype = http_header(raw, "content-type")
    if ctype != "text/html; charset=utf-8":
        problems.append("content-type %r" % ctype)
    csp = http_header(raw, "content-security-policy")
    if csp != PAGE_CSP:
        problems.append("policy %r" % csp)
    if http_header(raw, "x-content-type-options") != "nosniff":
        problems.append("no nosniff")
    text = body.decode("utf-8", "replace")
    if '<meta name="rikuri-page" content="%s">' % page not in text:
        problems.append("not the %s page" % page)
    for script in re.findall(r"<script\b[^>]*>", text):
        if ' src="/assets/' not in script:
            problems.append("a script that is not the node's file: %s" % script)
    return not problems, ("%s page: %s" % (page, "; ".join(problems) if problems else "200, policy, nosniff, "
                                           "scripts from /assets/ only"))


def pem_fingerprint(pem: str) -> str:
    """The certificate's SHA-256 as the control plane reports it: colon-separated upper-case hex."""
    return ":".join("%02X" % b for b in hashlib.sha256(ssl.PEM_cert_to_DER_cert(pem)).digest())


def exit_status(out):
    """The status a command run as `...; echo "exit=$?"` ended with, or None."""
    found = re.findall(r"^exit=(\d+)$", out or "", re.M)
    return int(found[-1]) if found else None


# What hostnamed answers when polkit says no to a call that may not ask anyone
# (systemd's bus-polkit: a challenge it may not put, or a refusal), as busctl prints it.
POLKIT_REFUSALS = ("Interactive authentication required", "Access denied")


def polkit_refused(out) -> bool:
    """Whether a busctl call ended in polkit's refusal: a failed status and its
    words, not merely a failure (a missing busctl fails too)."""
    return exit_status(out) not in (None, 0) and any(words in (out or "") for words in POLKIT_REFUSALS)


def armed_code(out):
    """The code `rearm-claim` printed, or None. Never kept, never logged."""
    found = re.search(r"^claim code: ([A-Z0-9]{4}-[A-Z0-9]{4}-[A-Z0-9]{2})$", out or "", re.M)
    return found.group(1) if found else None


def first_name(text):
    """A hostname file's name line: its first that is neither blank nor a comment."""
    return next((line.strip() for line in (text or "").splitlines()
                 if line.strip() and not line.strip().startswith("#")), None)


def session_cookie(set_cookie):
    """The session id a `Set-Cookie` header opens, or None."""
    found = re.match(r"rikuri_session=([0-9a-f]{64});", set_cookie or "")
    return found.group(1) if found else None


def renamed_ok(body: bytes, fingerprint: str) -> bool:
    """The setup report after the drill's claim and rename: claimed, this CA,
    and the names in force are the new one and localhost, nothing else."""
    try:
        report = json.loads(body)
    except ValueError:
        return False
    return (isinstance(report, dict) and report.get("claimed") is True
            and report.get("ca_fingerprint_sha256") == fingerprint
            and report.get("names") == ["localhost", RENAMED_NAME])


def setup_ok(body: bytes, fingerprint: str) -> bool:
    """The first boot's setup report: not claimed, a code armed at the first start, and this CA."""
    try:
        report = json.loads(body)
    except ValueError:
        return False
    return (isinstance(report, dict) and report.get("claimed") is False and report.get("claim") == "armed"
            and report.get("ca_fingerprint_sha256") == fingerprint)


def _read_all(conn) -> bytes:
    chunks, size = [], 0
    while size < MAX_BYTES:
        chunk = conn.recv(4096)
        if not chunk:
            break
        chunks.append(chunk)
        size += len(chunk)
    return b"".join(chunks)


def container_started(output: str) -> bool:
    return "started" in output.splitlines()


def containerfile_broken(base: str) -> str:
    return ("FROM %s\n"
            "RUN printf '#!/bin/bash\\necho \"drill: deliberate required-check failure\" >&2\\nexit 1\\n' "
            "> /etc/greenboot/check/required.d/99-drill-fail.sh "
            "&& chmod 0755 /etc/greenboot/check/required.d/99-drill-fail.sh\n"
            "LABEL rikuri.drill=broken\n" % base)


def containerfile_label(base: str, label: str) -> str:
    return "FROM %s\nLABEL rikuri.drill=%s\n" % (base, label)


def wait_until(predicate, timeout: float, interval: float = 5, clock=time.monotonic,
               sleep=time.sleep, what: str = "the condition"):
    start = clock()
    while True:
        value = predicate()
        if value:
            return value
        if clock() - start >= timeout:
            raise DrillFailure("timed out after %ds waiting for %s" % (timeout, what))
        sleep(interval)


# Every check main runs; the drill passes only if each of them passed.
def boot_causes(text: str) -> list:
    """The boot-cause record's entries in order; a line that does not read is skipped."""
    entries = []
    for line in (text or "").splitlines():
        try:
            entry = json.loads(line)
        except ValueError:
            continue
        if isinstance(entry, dict) and isinstance(entry.get("cause"), str):
            entries.append(entry)
    return entries


def causes(entries) -> list:
    return [e["cause"] for e in entries]


def boot_counter(grubenv: str):
    """boot_counter's value in grub2-editenv's list, or None when it is not set."""
    for line in (grubenv or "").splitlines():
        if line.startswith("boot_counter="):
            return line.split("=", 1)[1]
    return None


def journal_search(out):
    """The matches in CASE3B_SEARCH's output ("" for none), or None when the search did
    not run, which case3b_result fails on: searched only when it ends with journalctl's
    rc=0 or rc=1 and nothing on its standard error; the matches are the lines before
    that rc= line. No output, no rc= line, another code, or a stderr line after it: None."""
    lines = (out or "").splitlines()
    ends = [i for i, line in enumerate(lines) if re.fullmatch(r"rc=[0-9]+", line)]
    if not ends:
        return None
    last = ends[-1]
    if int(lines[last][3:]) not in (0, 1) or lines[last + 1:]:
        return None
    return "\n".join(lines[:last])


def case3b_result(held: str, said: str, flush_state: str, failures, since) -> tuple:
    """(ok, detail) for case 3b: GRUB read the node's write and counted it (boot_counter
    2 at the held boot), the write returned 0 and said no FAILED line (edit_grubenv keeps
    the write's 0 when its flush fails, and says so on stdout, which over SSH is `said`,
    not the journal), greenboot's flush had run at the boot before the cut, no flush
    failure was logged, /boot was read-only again after every write (LEFT_WRITABLE, in
    `said` or the journal: the line holds no FAILED), the journal search ran (`failures`
    None, as journal_search returns it: it did not), and the cut came within CUT_WITHIN_S."""
    counter = boot_counter(held)
    counted = counter == "2"
    lines = (said or "").strip().splitlines()
    wrote = bool(lines) and lines[-1] == "rc=0"
    clean = not any("FAILED" in line for line in lines)
    ran = "ActiveState=active" in flush_state.split() and "Result=success" in flush_state.split()
    searched = failures is not None
    logged = [line for line in (failures or "").splitlines() if line.strip()]
    quiet = not any(LEFT_WRITABLE not in line for line in logged)
    kept_ro = not any(LEFT_WRITABLE in line for line in lines + logged)
    on_time = since is not None and 0 <= since <= CUT_WITHIN_S
    return (counted and wrote and clean and ran and searched and quiet and kept_ro and on_time,
            "GRUB read the node's write: %s (boot_counter %s at the held boot; 3: GRUB read grubenv as before "
            "the write); the write returned 0: %s; no FAILED line from the node's write: %s; greenboot's flush "
            "ran before the cut: %s; the journal searched: %s; no flush failure logged since the install: %s; "
            "/boot read-only again after every write: %s; cut %ss after the node's write: %s"
            % (counted, counter, wrote, clean, ran, searched, quiet, kept_ro, since, on_time))


def counted_from_first_boot(entries) -> bool:
    """Case 1's boots with the counter armed at the update's shutdown: three
    boots of the broken image (its first, then greenboot's two restarts), then
    the rollback; four when greenboot counts only from the first failure."""
    return causes(entries) == ["update-applied", "clean", "clean", "rolled-back"]


def power_cuts_counted(counters: list, given: str, entries) -> tuple:
    """(ok, detail) for case 1b: the counter at each held boot (armed 3, so 2 at
    the first; the first power cut given back, 2; the second in a row counted,
    1), one give-back recorded, and the broken image still rolled back. Its
    first boot is told `rolled-back`, not `update-applied`: case 1 booted the
    same broken image, and the boot service names a deployment booted before
    as one gone back to (boot-cause's `classify`)."""
    lines = [line for line in (given or "").splitlines() if line.strip()]
    try:
        recorded = [json.loads(line).get("boot_counter") for line in lines]
    except (ValueError, AttributeError):
        recorded = None
    ok = (counters == ["2", "2", "1"] and recorded == [[1, 2]]
          and causes(entries) == ["rolled-back", "power-cut", "power-cut", "clean", "rolled-back"])
    return ok, ("boot_counter at each held boot: %s; given back: %s; recorded: %s"
                % (counters, recorded, causes(entries)))


def update_then_rollback(entries) -> bool:
    """Case 1's boots: the update applied, and the last boot rolled back."""
    names = causes(entries)
    return len(names) >= 2 and names[-1] == "rolled-back" and "update-applied" in names[:-1]


def dated(entry, low: int, high: int) -> bool:
    t = entry.get("last_alive")
    return isinstance(t, int) and not isinstance(t, bool) and low <= t <= high


def restart_told(history: list, this_boot: str, status_body) -> tuple:
    """(ok, detail): after the power cut, this boot's file and /api/status's
    restart both say the history's last entry, and it is the power cut."""
    last = history[-1] if history else None
    try:
        file = json.loads(this_boot or "")
    except ValueError:
        file = None
    try:
        told = json.loads(status_body).get("restart") if status_body is not None else None
    except (ValueError, AttributeError):
        told = None
    if last is None:
        return False, "no entry in the history"
    want_file = {k: last.get(k) for k in ("boot_id", "at", "cause", "last_alive")}
    want_told = {"cause": last.get("cause"), "at_unix": last.get("at"), "last_alive_unix": last.get("last_alive")}
    ok = last.get("cause") == "power-cut" and file == want_file and told == want_told
    return ok, "the history's last: %s; this boot's file: %s; /api/status's restart: %s" % (
        json.dumps(want_file, sort_keys=True), json.dumps(file, sort_keys=True), json.dumps(told, sort_keys=True))


def fresh_heartbeat(text: str, now, within: int = HEARTBEAT_FRESH_S) -> bool:
    return (now is not None and re.fullmatch(r"[0-9]{1,12}\n?", text or "") is not None
            and abs(now - int(text)) <= within)


EXPECTED = frozenset({"first boot", "no shell login by default",
                      "the containers range at the first boot", "case 1, a failing update",
                      "case 2b, finalize fails", "case 2d, an update downloaded only",
                      "case 2e, an update cancelled during the shutdown",
                      "case 3, a power cut during the update",
                      "case 3b, a power cut seconds after the node's grubenv write",
                      "the containers range after reboots", "the containers range",
                      "case 4, an unsigned update refused", "case 5, a signed update staged",
                      "the control plane runs as its own user", "the CA certificate over HTTP",
                      "the API over HTTPS with only the node's CA", "a client without the node's CA is refused",
                      "the claim screen on tty1, with no login there", "the claim screen shows the node's address",
                      "only SSH, 80 and 443 listen outside", "the firewall opens 80, 443 and mDNS",
                      "greenboot's control plane check",
                      "HTTPS as rikurisetup.local with only the node's CA",
                      "the certificate follows the node's address without a restart", "the node is named rikurisetup",
                      "mDNS on the node's interface", "mDNS listens on 5353, LLMNR does not",
                      "mDNS only on the node's interface, with a container's bridge up",
                      "no claim code in the journal",
                      "the certificate screen over HTTP", "the secure page over HTTPS with only the node's CA",
                      "the secure page never over HTTP",
                      "the owner's pages over HTTPS with only the node's CA",
                      "a wrong claim code is refused and the node stays unclaimed",
                      "the owner's pages never over HTTP",
                      "the SetupHub over HTTPS only, with only the node's CA",
                      "the hub refuses a browser without a session",
                      "the control plane reads the node's name in its sandbox",
                      "the EFI partition's automount on /boot is masked",
                      "the owner renames the node, and no other user can",
                      "the new name only, at once and with no restart",
                      "the new name only, after a restart",
                      # docs/build-records/2026-12-13-household-t4b-election.md (option B):
                      "the claimed node answers rikuri.local beside systemd-resolved",
                      # 5c.4b-2:
                      "the node suggests the first free name",
                      "a named node is not renamed again",
                      # docs/build-records/2026-11-19-boot-cause-record.md:
                      "the boot cause at the first boot",
                      "the boot cause after an update and its rollback",
                      "the new image counted from its first boot", "case 1b, power cuts in a new image's trial",
                      "the boot cause after a clean shutdown, the update not applied",
                      "the boot cause after a power cut, with its time",
                      # docs/build-records/2026-11-19-boot-cause-sentence.md:
                      "the owner is told the power cut, with its time",
                      # docs/build-records/2026-12-18-n150-update-drill-menu.md:
                      "the update drill's menu opens when DRILL is typed at tty1",
                      "the update drill's FAIL-APPLY from the menu: never applied, cause clean",
                      "the update drill's menu shows the recorded cause and the booted image",
                      "the update drill's EXIT brings the claim screen back"})


def verdict(results, error) -> int:
    """0 only if nothing raised, every expected check passed, and no check failed."""
    passed = {case for case, ok, _ in results if ok}
    return 0 if error is None and EXPECTED <= passed and all(ok for _, ok, _ in results) else 1


class Drill:
    def __init__(self, image: str, workdir: str, artifacts: str):
        self.image, self.workdir, self.artifacts = image, workdir, artifacts
        self.key = os.path.join(workdir, "key")
        self.disk = os.path.join(workdir, "disk.raw")
        self.vars = os.path.join(workdir, "vars.fd")
        self.pidfile = os.path.join(workdir, "qemu.pid")
        self.starts = 0
        self.installed = None
        self.results = []
        self.first_subid = []
        self.registry = None
        self.screen_pause = 2   # seconds between reads of tty1, while the screen draws
        self.address_pause = 5  # seconds between tries as the guest's address, while the daemon looks again
        self.mdns_pause = 2     # seconds between reads of resolved's mDNS, while udev's unit runs
        self.case1_poll = 10    # seconds between reads of bootc's status, while case 1's boots run
        self.rename_pause = 5   # seconds between tries as the new name, while the service restarts
        # S5 step 3: the VM's software TPM (its state kept across the VM's starts), the drill disk's
        # throwaway recovery passphrase and LUKS volume, and the first start's console socket.
        self.tpm, self.tpms = None, []
        self.passphrase = self.volume = None
        self.console = os.path.join(workdir, "console.sock")
        self.qmp = None         # this start's monitor socket (start_vm), for the update drill's keys
        self.key_pause = 0.05   # seconds between key presses, as a person types
        self.prompt_wait = 600  # seconds the first boot may take to ask for the passphrase
        self.unlock_wait = 120  # seconds the volume may take to open once the passphrase is typed

    # --- plumbing ------------------------------------------------------------
    def log(self, message: str) -> None:
        print("vm-drill: " + message, flush=True)

    def run(self, argv, check=True, timeout=600, stdin=None, sudo=False, text_in=None):
        argv = (["sudo", "-n"] if sudo else []) + argv
        if text_in is not None:
            p = subprocess.run(argv, input=text_in, capture_output=True, text=True, errors="replace",
                               timeout=timeout, check=False)
        else:
            p = subprocess.run(argv, stdin=stdin, capture_output=True, text=True, errors="replace",
                               timeout=timeout, check=False)
        if check and p.returncode != 0:
            raise DrillFailure("%s exited %d: %s" % (argv[:4], p.returncode, (p.stderr or p.stdout)[-2000:]))
        return p

    def vm(self, command: str, check=True, timeout=300, stdin=None):
        p = self.run(ssh_argv(self.key, PORT, command), check=check, timeout=timeout, stdin=stdin)
        return p.stdout if p.returncode == 0 else None

    def keep(self, name: str, text: str) -> None:
        with open(os.path.join(self.artifacts, name), "w", encoding="utf-8") as f:
            f.write(text or "")

    def boot_id(self):
        try:
            out = self.vm("cat /proc/sys/kernel/random/boot_id", check=False, timeout=20)
        except subprocess.TimeoutExpired:
            return None
        return out.strip() if out else None

    def status(self) -> str:
        return self.vm("bootc status --format json") or ""

    def start_vm(self) -> None:
        self.starts += 1
        serial = os.path.join(self.workdir, "serial-%d.log" % self.starts)
        # Only the first start's console takes typing: its boot asks for the recovery passphrase,
        # since the volume is sealed to the TPM only once the VM runs (seal).
        console = self.console if self.starts == 1 else None
        self.qmp = os.path.join(self.workdir, "qmp-%d.sock" % self.starts)
        self.run(qemu_argv(self.disk, self.vars, serial, PORT, self.pidfile,
                           tpm_sock=self.start_tpm(), console=console, qmp=self.qmp), sudo=True)
        self.run(["chown", str(os.getuid()), self.qmp], sudo=True)   # QEMU runs as root
        if console:
            self.run(["chown", str(os.getuid()), console], sudo=True)   # QEMU runs as root
        self.log("VM started (%s)" % os.path.basename(serial))

    def start_tpm(self) -> str:
        """The VM's software TPM for this start (swtpm ends when QEMU does); its socket."""
        for proc in self.tpms:
            proc.wait(timeout=60)   # the last start's, ended with its QEMU: one swtpm per state
        if self.tpm is None:
            self.tpm = tempfile.mkdtemp(prefix="rikuri-drill-swtpm-", dir=it.SWTPM_ROOT)
        sock = os.path.join(self.tpm, "ctrl.sock")
        if os.path.exists(sock):
            os.unlink(sock)
        self.tpms.append(subprocess.Popen(it.swtpm_argv(self.tpm, sock)))
        wait_until(lambda: os.path.exists(sock), timeout=30, interval=0.2, what="the software TPM's socket")
        return sock

    def type_passphrase(self) -> None:
        """At the first boot's prompt, the recovery passphrase, as the owner would type it if the
        disk could not be sealed before its first boot; the drill types it nowhere else."""
        wait_until(lambda: PASSPHRASE_PROMPT.search(it.clean(self.serial_text())),
                   timeout=self.prompt_wait, what="the first boot to ask for the disk's passphrase")
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
            s.connect(self.console)
            s.sendall((self.passphrase + "\r").encode())
            # QEMU reads the socket only as fast as the serial port takes it, and drops what it has
            # not read when the connection closes (CI run 47777643583: 8 of 72 characters arrived).
            # Stay connected, draining what the console sends, until the volume is set up.
            s.settimeout(1)

            def opened():
                try:
                    s.recv(65536)
                except socket.timeout:
                    pass
                return UNLOCKED.search(it.clean(self.serial_text()))
            wait_until(opened, timeout=self.unlock_wait, interval=1,
                       what="the volume to open after the typed passphrase")
        self.log("typed the recovery passphrase at the first boot's prompt; the volume opened")

    def seal(self) -> None:
        """Seals the drill disk's volume to the VM's TPM, with the installer's own step (seal_argv)
        run inside the VM, the passphrase on its standard input; then reads the seals back."""
        part = "/dev/disk/by-uuid/" + self.volume
        p = self.run(ssh_argv(self.key, PORT, " ".join(ri.seal_argv(part))), check=False, timeout=120,
                     text_in=self.passphrase)
        dump = self.vm("cryptsetup luksDump --dump-json-metadata " + part, check=False) or ""
        seals = it.tpm2_seals(dump)
        self.keep("01-sealed.out", "rc=%d\n%s%s\n%s" % (p.returncode, p.stdout, p.stderr, dump))
        self.check("sealed in the VM", p.returncode == 0 and seals == [[]],
                   "systemd-cryptenroll exited %d; the volume's TPM seals' PCRs: %r (want one seal, no PCRs)"
                   % (p.returncode, seals))

    def kill_vm(self) -> None:
        pid = self.run(["cat", self.pidfile], sudo=True).stdout.strip()
        self.run(["kill", "-9", pid], sudo=True)
        wait_until(lambda: self.run(["kill", "-0", pid], check=False, sudo=True).returncode != 0,
                   timeout=60, interval=1, what="QEMU to die")
        self.log("VM killed: power cut")

    def wait_up(self, old_boot=None, timeout=600):
        """Wait for a boot other than old_boot to answer, then for greenboot to finish."""
        bid = wait_until(lambda: (lambda b: b if b and b != old_boot else None)(self.boot_id()),
                         timeout=timeout, what="the VM to boot and answer on SSH")
        wait_until(lambda: (self.vm("systemctl is-active greenboot-healthcheck.service", check=False)
                            or "").strip() == "active",
                   timeout=300, what="greenboot's health check to finish")
        return bid

    def reboot(self) -> str:
        old = self.boot_id()
        if not old:
            raise DrillFailure("cannot read the boot id before rebooting")
        self.vm("systemctl reboot", check=False, timeout=30)
        return old

    def journal(self, args: str) -> str:
        return self.vm("journalctl --no-pager -o short-monotonic " + args, check=False, timeout=120) or ""

    def check(self, case: str, ok: bool, detail: str) -> None:
        self.results.append((case, ok, detail))
        self.log("%s %s: %s" % ("PASS" if ok else "FAIL", case, detail))

    def booted_digest(self):
        b = booted(self.status())
        return b[1] if b else None

    # --- the drill -----------------------------------------------------------
    def install(self) -> None:
        self.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", "vm-drill", "-f", self.key])
        self.run(["truncate", "-s", DISK_SIZE, self.disk], sudo=True)
        self.log("installing %s with the installer's layout and bootc install to-filesystem" % self.image)
        target = os.path.join(self.workdir, "target")
        # A throwaway passphrase and volume for this run's disk, made as the installer makes them.
        key = ri.recovery_key(secrets.token_bytes(ri.RECOVERY_BYTES))
        volume = ri.luks_uuid(secrets.token_bytes(16))
        self.passphrase, self.volume = key, volume
        loop = self.run(["losetup", "-fP", "--show", self.disk], sudo=True).stdout.strip()
        out = []
        try:
            for argv, text_in in prepare_steps(self.image, loop, target, volume, key):
                p = self.run(argv, sudo=True, timeout=600, text_in=text_in)
                out.append("$ %s\n%s%s" % (" ".join(argv), p.stdout, p.stderr))
            p = self.run(install_argv(self.image, self.workdir, target, volume), sudo=True, timeout=1800)
            out.append(p.stdout + p.stderr)
            p = self.run(["sfdisk", "-J", loop], sudo=True)
            out.append(p.stdout)
            got = layout_of(p.stdout)
            self.check("install layout", got == list(ri.PARTITIONS),
                       "partitions %r; the installer's are %r" % (got, list(ri.PARTITIONS)))
        finally:
            self.run(["umount", "--recursive", target], sudo=True, check=False)
            self.run(in_image(self.image, ["cryptsetup", "close", "luks-" + volume]), sudo=True, check=False)
            self.run(["losetup", "-d", loop], sudo=True, check=False)
            self.keep("00-install.out", "\n".join(out))
        self.run(["cp", OVMF_VARS, self.vars], sudo=True)
        self.start_vm()
        self.type_passphrase()

    def first_boot(self) -> None:
        self.wait_up(timeout=900)
        self.seal()
        status = self.status()
        self.installed = booted(status)
        self.keep("01-first-boot.out", "\n".join([
            status, self.vm("getenforce", check=False) or "", self.vm("grub2-editenv /boot/grub2/grubenv list",
                                                                      check=False) or "",
            self.journal("-b -u greenboot-healthcheck")]))
        journal = self.journal("-b -u greenboot-healthcheck")
        checks = first_boot_checks(journal)
        self.check("first boot", self.installed is not None and all(checks.values()),
                   "booted %s; %s" % (self.installed, "; ".join("%s: %s" % kv for kv in checks.items())))
        self.vm("echo 'vm-drill marker' > %s && sync" % MARKER)
        self.subid_first_boot()

    def boot_causes_now(self) -> list:
        return boot_causes(self.vm("cat %s" % BOOT_CAUSES, check=False) or "")

    def status_now(self, tries: int = STATUS_TRIES, pause: float = STATUS_PAUSE_S):
        """/api/status's body from the node's loopback, or None if it never answered 200."""
        for i in range(tries):
            # vm() reads as text: universal newlines have turned the reply's
            # CRLF into LF (CI run 44665429544). Read either ending.
            out = (self.vm(STATUS_COMMAND, check=False, timeout=60) or "").replace("\r\n", "\n")
            status, body = parse_http(out.replace("\n", "\r\n").encode("utf-8", "replace"))
            if status == 200:
                return body.decode("utf-8", "replace")
            if i + 1 < tries:
                time.sleep(pause)
        return None

    def boot_cause_told(self, pause: float = STATUS_PAUSE_S) -> None:
        """In case 3, before its clean reboot: what the owner is told is the power cut, dated."""
        history = self.boot_causes_now()
        this_boot = self.vm("cat %s" % THIS_BOOT, check=False) or ""
        body = self.status_now(pause=pause)
        self.keep("04-case3-told.out", "\n".join([this_boot, body or "(no answer)"]))
        ok, detail = restart_told(history, this_boot, body)
        self.check("the owner is told the power cut, with its time", ok,
                   detail if body is not None else "GET /api/status never answered 200; " + detail)

    def vm_time(self):
        out = (self.vm("date +%s", check=False) or "").strip()
        return int(out) if re.fullmatch(r"[0-9]{1,12}", out) else None

    def boot_cause_first_boot(self) -> None:
        entries = self.boot_causes_now()
        active = (self.vm("systemctl is-active rikuri-boot-cause.service", check=False) or "").strip() == "active"
        now = self.vm_time()
        beat = self.vm("cat %s" % HEARTBEAT, check=False) or ""
        fresh = fresh_heartbeat(beat, now)
        self.keep("01-boot-cause.out", "\n".join([json.dumps(entries, indent=1), beat, str(now)]))
        self.check("the boot cause at the first boot", causes(entries) == ["first-boot"] and active and fresh,
                   "recorded: %s; the unit active: %s; the heartbeat fresh: %s (%r at %s)"
                   % (causes(entries), active, fresh, beat.strip(), now))

    def boot_automount(self) -> None:
        """The image's mask holds on the running node: systemd loads
        boot.automount as masked and never starts it, and /boot is ostree's
        alone, so no automount can go before ostree finalizes an update."""
        show = self.vm(SHOW_BOOT_AUTOMOUNT, check=False)
        fstypes = self.vm(BOOT_FSTYPES, check=False)
        self.keep("01d-boot-automount.out", "\n".join([show or "(no answer)", fstypes or "(no answer)"]))
        props = dict(line.split("=", 1) for line in (show or "").splitlines() if "=" in line)
        self.check("the EFI partition's automount on /boot is masked", boot_automount_masked(show, fstypes),
                   "boot.automount: LoadState=%s; ActiveState=%s; /boot: %s"
                   % (props.get("LoadState"), props.get("ActiveState"), ", ".join((fstypes or "").split())))

    def shell_login(self) -> None:
        """Stage 1: no shell login by default. After its first boot the node
        enables no sshd and no debug shell, no account has a usable password
        or is a human's, the only authorized key is the drill's own, and no
        console logs in by itself (agetty's options, a kernel argument, a
        credential). The drill's key and kernel argument start sshd for the
        drill only: the argument enables it for one boot, through the debug
        generator's DRILL_LINK, which alone is allowed for; every other
        enablement fails. Not covered: docs/build-records/2026-11-24-no-shell-login.md."""
        readings = [self.vm(command, check=False)
                    for command in (SHOW_SSHD, ACCOUNTS, PASSWORDS, KEY_FILES, AUTOLOGIN, CMDLINE, CREDENTIALS,
                                    SSHD_LINKS)]
        try:
            with open(self.key + ".pub", encoding="ascii") as f:
                drill_key = f.read()
        except OSError:
            drill_key = None
        self.keep("01e-shell-login.out", "\n\n".join(r if r is not None else "(no answer)" for r in readings))
        ok, detail = shell_login_closed(*readings, drill_key)
        self.check("no shell login by default", ok, detail)

    def subid_first_boot(self) -> None:
        """A fresh install gets the range at its first boot: the unit added it to
        both files in this boot, each file names it once, and greenboot's
        wanted check of it succeeded."""
        self.first_subid = self.subid_files()
        journal = self.journal("-b -u rikuri-containers-subid")
        greenboot = self.journal("-b -u greenboot-healthcheck")
        self.keep("01a-subid-first-boot.out", "\n".join(
            SUBID_FILES[i] + ":\n" + self.first_subid[i] for i in range(2)) + "\n" + journal + "\n" + greenboot)
        once = all(subid_once(text) for text in self.first_subid)
        self.check("the containers range at the first boot", once and subid_added(journal) and wanted_passed(greenboot),
                   "added in boot 1 to both files: %s; the range once in both: %s; greenboot's wanted check "
                   "passed: %s" % (subid_added(journal), once, wanted_passed(greenboot)))

    def fetch_plain(self, path: str) -> bytes:
        """One plain HTTP request to the VM's 80, through its forward."""
        with socket.create_connection(("127.0.0.1", HTTP_PORT), timeout=10) as conn:
            conn.sendall(b"GET %s HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n" % path.encode())
            return _read_all(conn)

    def fetch_tls(self, path: str, cafile, name: str = SERVER_NAME, host=None):
        """One HTTPS request to the VM's 443, through its forward, as `name`
        (a host name, or an IP address that must be in the certificate as
        one): trusting only `cafile`, or with None the system's CAs alone.
        `host`, if given, is the `Host` header instead of `name` (5c.4b-1)."""
        context = ssl.create_default_context(cafile=cafile) if cafile else ssl.create_default_context()
        with socket.create_connection(("127.0.0.1", HTTPS_PORT), timeout=10) as raw:
            with context.wrap_socket(raw, server_hostname=name) as conn:
                conn.sendall(b"GET %s HTTP/1.1\r\nHost: %s\r\nConnection: close\r\n\r\n"
                             % (path.encode(), (host or name).encode()))
                return _read_all(conn)

    def post_tls(self, path: str, body: bytes, cafile, name: str = SERVER_NAME):
        """One HTTPS POST of a JSON `body` to the VM's 443, as `name`, with
        the Origin a browser on the node's page sends, trusting only `cafile`."""
        context = ssl.create_default_context(cafile=cafile)
        raw = socket.create_connection(("127.0.0.1", HTTPS_PORT), timeout=10)
        # wrap_socket takes the socket over (it detaches `raw`, and closes it
        # if the handshake fails), so only the TLS socket needs closing.
        with context.wrap_socket(raw, server_hostname=name) as conn:
            conn.sendall(b"POST %s HTTP/1.1\r\nHost: %s\r\nOrigin: https://%s\r\n"
                         b"Content-Type: application/json\r\nContent-Length: %d\r\nConnection: close\r\n\r\n"
                         % (path.encode(), name.encode(), name.encode(), len(body)) + body)
            return _read_all(conn)

    def send_tls(self, method: str, path: str, body: bytes, cafile, headers=()):
        """One HTTPS request with a JSON `body` to the VM's 443 as localhost,
        with the Origin the node's page sends and `headers`, trusting only
        `cafile` (5c.4b-1: the drill's claim and rename)."""
        context = ssl.create_default_context(cafile=cafile)
        raw = socket.create_connection(("127.0.0.1", HTTPS_PORT), timeout=30)
        extra = b"".join(b"%s: %s\r\n" % (k.encode(), v.encode()) for k, v in headers)
        with context.wrap_socket(raw, server_hostname=SERVER_NAME) as conn:
            conn.sendall(b"%s %s HTTP/1.1\r\nHost: %s\r\nOrigin: https://%s\r\n%s"
                         b"Content-Type: application/json\r\nContent-Length: %d\r\nConnection: close\r\n\r\n"
                         % (method.encode(), path.encode(), SERVER_NAME.encode(), SERVER_NAME.encode(), extra,
                            len(body)) + body)
            return _read_all(conn)

    def refused_as(self, cafile, name: str):
        """Whether HTTPS as `name`, trusting only the node's CA, is refused for
        its certificate (not merely unanswered), and what happened."""
        try:
            answer = self.fetch_tls("/api/setup", cafile, name)
            return False, "as %s, answered: %r" % (name, answer[:60])
        except ssl.SSLCertVerificationError as e:
            return True, "as %s, refused: %s" % (name, e)
        except OSError as e:
            return False, "as %s, no answer, so no refusal seen (%s)" % (name, e)

    def setup_as(self, cafile, fingerprint, name: str):
        """Whether /api/setup answers as `name`, trusting only the node's CA, and what it said."""
        try:
            status, body = parse_http(self.fetch_tls("/api/setup", cafile, name))
        except OSError as e:     # ssl's errors, a refused certificate among them, are OSErrors
            return False, "no answer as %s (%s)" % (name, e)
        return (status == 200 and setup_ok(body, fingerprint),
                "as %s: %s %s" % (name, status, body[:120].decode("utf-8", "replace")))

    def node_cafile(self, name: str):
        """The node's CA, fetched in the clear from /ca.crt and written to
        `name` in the workdir, so each check that trusts it stands alone:
        (the file's path, or None, and what /ca.crt answered)."""
        try:
            status, body = parse_http(self.fetch_plain("/ca.crt"))
            if status == 200:
                pem = body.decode("ascii")
                pem_fingerprint(pem)   # refuses what is not a certificate
                cafile = os.path.join(self.workdir, name)
                with open(cafile, "w", encoding="ascii") as f:
                    f.write(pem)
                return cafile, status
        except (OSError, ValueError) as e:
            return None, "no answer (%s)" % e
        return None, status

    def setup_pages(self) -> None:
        """5c.3a, from outside the VM: the certificate screen in the clear at /,
        the secure page over HTTPS at /setup trusting only the node's CA (read
        from /ca.crt here, so this check stands alone), and /setup in the clear
        only a redirect to HTTPS."""
        lines = []
        try:
            ok, detail = page_ok(self.fetch_plain("/"), "certificate")
        except OSError as e:
            ok, detail = False, "no answer (%s)" % e
        self.check("the certificate screen over HTTP", ok, "GET http://127.0.0.1:%d/: %s" % (HTTP_PORT, detail))
        lines.append("GET / (plain): %s" % detail)

        cafile, status = self.node_cafile("node-ca-pages.crt")
        if cafile:
            try:
                ok, detail = page_ok(self.fetch_tls("/setup", cafile), "secure")
            except OSError as e:     # a refused certificate among them
                ok, detail = False, "no answer (%s)" % e
        else:
            ok, detail = False, "no CA certificate to trust (/ca.crt: %s)" % status
        self.check("the secure page over HTTPS with only the node's CA", ok,
                   "GET https://localhost:%d/setup: %s" % (HTTPS_PORT, detail))
        lines.append("GET /setup (TLS): %s" % detail)

        try:
            raw = self.fetch_plain("/setup")
            status, _ = parse_http(raw)
            location = http_header(raw, "location")
            ok = status == 308 and location == SETUP_REDIRECT
            detail = "%s to %s" % (status, location)
        except OSError as e:
            ok, detail = False, "no answer (%s)" % e
        self.check("the secure page never over HTTP", ok,
                   "GET http://127.0.0.1:%d/setup: %s (wanted 308 to %s)" % (HTTP_PORT, detail, SETUP_REDIRECT))
        lines.append("GET /setup (plain): %s" % detail)
        self.keep("02b-setup-pages.out", "\n".join(lines))

    def owner_pages(self) -> None:
        """5c.3b, from outside the VM: the claim and sign-in pages over HTTPS
        trusting only the node's CA, and in the clear only a redirect to it; one
        claim with a code no node can show, refused, and the node still
        unclaimed after it. The password it sends is random and never kept."""
        lines = []
        cafile, status = self.node_cafile("node-ca-owner.crt")
        no_ca = "no CA certificate to trust (/ca.crt: %s)" % status

        details = []
        ok = cafile is not None
        for path in OWNER_PAGES if cafile else ():
            try:
                good, detail = page_ok(self.fetch_tls(path, cafile), "secure")
            except OSError as e:     # a refused certificate among them
                good, detail = False, "no answer (%s)" % e
            ok = ok and good
            details.append("%s: %s" % (path, detail))
        detail = "; ".join(details) if cafile else no_ca
        self.check("the owner's pages over HTTPS with only the node's CA", ok,
                   "GET https://localhost:%d%s: %s" % (HTTPS_PORT, "|".join(OWNER_PAGES), detail))
        lines.append("GET %s (TLS): %s" % (" ".join(OWNER_PAGES), detail))

        if cafile:
            password = secrets.token_urlsafe(24)
            request = json.dumps({"code": WRONG_CODE, "password": password}).encode()
            try:
                status, body = parse_http(self.post_tls("/api/claim", request, cafile))
                try:
                    reply = json.loads(body)
                except ValueError:
                    reply = None
                refused = status == 401 and reply == {"error": "claim refused"}
                answer = "%s %s" % (status, body[:120].decode("utf-8", "replace"))
                status, body = parse_http(self.fetch_tls("/api/setup", cafile))
                try:
                    claimed = json.loads(body).get("claimed") if status == 200 else None
                except (ValueError, AttributeError):
                    claimed = None
                ok = refused and claimed is False
                detail = "POST /api/claim with %s: %s %s; then /api/setup claimed: %s" % (
                    WRONG_CODE, "refused" if refused else "not refused as wanted", answer, claimed)
            except OSError as e:
                ok, detail = False, "no answer (%s)" % e
            del password, request
        else:
            ok, detail = False, no_ca
        self.check("a wrong claim code is refused and the node stays unclaimed", ok, detail)
        lines.append(detail)

        details = []
        ok = True
        for path in OWNER_PAGES:
            want = "https://127.0.0.1" + path
            try:
                raw = self.fetch_plain(path)
                status, _ = parse_http(raw)
                location = http_header(raw, "location")
                good = status == 308 and location == want
                details.append("%s: %s to %s" % (path, status, location))
            except OSError as e:
                good = False
                details.append("%s: no answer (%s)" % (path, e))
            ok = ok and good
        detail = "; ".join(details)
        self.check("the owner's pages never over HTTP", ok,
                   "GET http://127.0.0.1:%d: %s (wanted 308 to https://127.0.0.1 and the same path)" % (HTTP_PORT, detail))
        lines.append("GET %s (plain): %s" % (" ".join(OWNER_PAGES), detail))
        self.keep("02c-owner-pages.out", "\n".join(lines))

    def setup_hub(self) -> None:
        """5c.4a, changing nothing: /home is the secure page over HTTPS
        trusting only the node's CA, and in the clear only a redirect to it
        (the page's shell, served since 5c.3b); GET /api/hub without a session
        is refused as the API refuses one; and, in the VM, the service can read
        the name the hub reports inside its sandbox. What the hub lists needs
        a claim, which the drill cannot make (it would have to press Enter on
        tty1): the tests cover that."""
        lines = []
        cafile, status = self.node_cafile("node-ca-hub.crt")
        no_ca = "no CA certificate to trust (/ca.crt: %s)" % status

        if cafile:
            try:
                ok, detail = page_ok(self.fetch_tls("/home", cafile), "secure")
            except OSError as e:     # a refused certificate among them
                ok, detail = False, "no answer (%s)" % e
            detail = "GET https://localhost:%d/home: %s" % (HTTPS_PORT, detail)
        else:
            ok, detail = False, no_ca
        try:
            raw = self.fetch_plain("/home")
            location = http_header(raw, "location")
            status, _ = parse_http(raw)
            plain_ok = status == 308 and location == "https://127.0.0.1/home"
            plain = "%s to %s" % (status, location)
        except OSError as e:
            plain_ok, plain = False, "no answer (%s)" % e
        detail += "; GET http://127.0.0.1:%d/home: %s (wanted 308 to https://127.0.0.1/home)" % (HTTP_PORT, plain)
        self.check("the SetupHub over HTTPS only, with only the node's CA", ok and plain_ok, detail)
        lines.append(detail)

        if cafile:
            try:
                status, body = parse_http(self.fetch_tls("/api/hub", cafile))
                ok = status == 401 and body == b'{"error":"sign-in required"}'
                detail = "GET /api/hub without a session: %s %s" % (status, body[:120].decode("utf-8", "replace"))
            except OSError as e:
                ok, detail = False, "no answer (%s)" % e
        else:
            ok, detail = False, no_ca
        self.check("the hub refuses a browser without a session", ok, detail)
        lines.append(detail)

        name = self.vm(NAME_IN_SANDBOX, check=False)
        first = next((line.strip() for line in (name or "").splitlines()
                      if line.strip() and not line.strip().startswith("#")), None)
        detail = "/etc/hostname as %s in the service's mount namespace: %s" % (
            CP_USER, repr(first) if name is not None else "not read")
        self.check("the control plane reads the node's name in its sandbox", first == "rikurisetup", detail)
        lines.append(detail)
        self.keep("02d-setup-hub.out", "\n".join(lines))

    def control_plane(self) -> None:
        """5c.1, at the first boot: the service runs as its own user; from outside
        the VM, the CA certificate comes over HTTP and the API answers over HTTPS
        trusting only that CA, while a client without it is refused; the claim
        screen holds tty1, the console the monitor shows, with no login service
        started there, and, drawn again now that the network is up, shows
        the address the route to TEST-NET-1 leaves from (what
        console::lan_address asks); only SSH, 80 and 443 listen outside
        loopback; the firewall policy is active; greenboot's required check
        passed. 5c.2: the node is named rikurisetup and resolved answers mDNS
        on its interface, on UDP 5353 (LLMNR's 5355 stays closed); HTTPS is
        verified by the node's CA as rikurisetup.local; as the guest's address
        it is refused before the probe's route and verified after it, with the
        same service process and no restart between."""
        show = self.vm(SHOW_CP, check=False) or ""
        pid = main_pid(show)
        owner = (self.vm("stat -c %%U /proc/%d" % pid, check=False) or "").strip() if pid else ""
        self.check("the control plane runs as its own user", service_ok(show, owner),
                   "%s; its process's user: %s" % ("; ".join(show.split()), owner or "none"))

        try:
            status, body = parse_http(self.fetch_plain("/ca.crt"))
            pem = body.decode("ascii")
            fingerprint = pem_fingerprint(pem) if status == 200 else None
        except (OSError, ValueError) as e:
            status, pem, fingerprint = "no answer (%s)" % e, "", None
        self.check("the CA certificate over HTTP", fingerprint is not None,
                   "GET http://127.0.0.1:%d/ca.crt: %s; fingerprint %s" % (HTTP_PORT, status, fingerprint))

        setup = None
        if fingerprint:
            cafile = os.path.join(self.workdir, "node-ca.crt")   # kept: the drill's workdir is the run's own
            with open(cafile, "w", encoding="ascii") as f:
                f.write(pem)
            try:
                status, setup = parse_http(self.fetch_tls("/api/setup", cafile))
                detail = "%s %s" % (status, setup[:300].decode("utf-8", "replace"))
            except OSError as e:
                status, detail = None, "no answer (%s)" % e
        else:
            status, detail = None, "no CA certificate to trust"
        self.check("the API over HTTPS with only the node's CA",
                   status == 200 and setup_ok(setup, fingerprint),
                   "GET https://localhost:%d/api/setup: %s" % (HTTPS_PORT, detail))

        try:
            answer = self.fetch_tls("/api/setup", None)
            refused, detail = False, "answered: %r" % answer[:60]
        except ssl.SSLCertVerificationError as e:
            refused, detail = True, "refused: %s" % e
        except OSError as e:
            refused, detail = False, "no answer, so no refusal seen (%s)" % e
        self.check("a client without the node's CA is refused", refused, detail)
        by_name, detail = self.setup_as(cafile, fingerprint, NODE_NAME) if fingerprint else (False, "no CA certificate")
        self.check("HTTPS as rikurisetup.local with only the node's CA", by_name, detail)

        screen = self.vm(SHOW_SCREEN, check=False) or ""
        active = self.vm(ACTIVE_VT, check=False)
        logins = self.vm(TTY1_LOGINS, check=False)
        self.check("the claim screen on tty1, with no login there",
                   screen_ok(screen) and screen_is_the_monitors(active, logins),
                   "%s; the monitor's console: %r; getty, autovt, kmscon on tty1: %r"
                   % ("; ".join(screen.split()), (active or "").strip(), " ".join((logins or "").split())))
        # The unit is not ordered after the network: drawn at boot, the screen may
        # say "none yet" (the runbook's "press Enter to look again"). This SSH
        # session proves the network is up; with the probe's route in place,
        # draw it again, then read it.
        # Before the route the daemon has found no address, so its certificate
        # names none: HTTPS as the guest's address is refused. The same process,
        # never restarted, must serve the certificate that names it.
        guest = guest_address(self.vm(GUEST_ADDRESS, check=False))
        run_before = self.vm(SHOW_CP_RUN, check=False) or ""
        if fingerprint and guest:
            refused_before, before_detail = self.refused_as(cafile, guest)
        else:
            refused_before, before_detail = False, "no CA certificate, or no guest address: %s" % guest
        self.vm(PROBE_ROUTE_ADD, check=False)
        try:
            self.vm(RESTART_SCREEN, check=False)
            source = route_source(self.vm(PROBE_ROUTE, check=False))
            tty1 = ""
            for read in range(SCREEN_READS):
                if read:
                    time.sleep(self.screen_pause)
                tty1 = self.vm(TTY1_TEXT, check=False) or ""
                if shows_address(tty1, source):
                    break
            by_address, address_detail = False, "no CA certificate, or no address: %s" % source
            if fingerprint and source:
                for attempt in range(ADDRESS_TRIES):
                    if attempt:
                        time.sleep(self.address_pause)
                    by_address, address_detail = self.setup_as(cafile, fingerprint, source)
                    if by_address:
                        break
        finally:
            self.vm(PROBE_ROUTE_DEL, check=False)
        shown = re.search(r"Address:  .*?(?=\s{2,}|$)", tty1)
        self.check("the claim screen shows the node's address", shows_address(tty1, source),
                   "tty1 shows %r; the route's source: %s" % (shown.group(0) if shown else "no address line", source))
        run_after = self.vm(SHOW_CP_RUN, check=False) or ""
        follows = refused_before and by_address and source == guest and same_run(run_before, run_after)
        address_detail = "before the route %s; the route's source %s, the guest's %s; after: %s; the service %s -> %s" % (
            before_detail, source, guest, address_detail, "; ".join(run_before.split()), "; ".join(run_after.split()))
        self.check("the certificate follows the node's address without a restart", follows, address_detail)
        hostname = (self.vm(HOSTNAME_CMD, check=False) or "").strip()
        self.check("the node is named rikurisetup", hostname == NODE_HOSTNAME, "hostname: %r" % hostname)
        nic = (self.vm(NIC, check=False) or "").strip()
        mdns = self.vm(MDNS_STATUS, check=False) or ""
        self.check("mDNS on the node's interface", mdns_on(mdns, nic),
                   "interface %r; %s" % (nic, "; ".join(line.strip() for line in mdns.splitlines()[:8])))
        udp = self.vm(UDP_LISTEN, check=False) or ""
        udp_ports = exposed_ports(udp)
        self.check("mDNS listens on 5353, LLMNR does not", mdns_listens(udp_ports),
                   "UDP bound outside loopback: %s" % sorted(udp_ports))
        ss = self.vm("ss -Htln", check=False) or ""
        exposed = exposed_ports(ss)
        self.check("only SSH, 80 and 443 listen outside", ports_ok(exposed),
                   "listening outside loopback: %s" % sorted(exposed))
        policy = self.vm(POLICY_INFO, check=False) or ""
        self.check("the firewall opens 80, 443 and mDNS", policy_active(policy),
                   "; ".join(line.strip() for line in policy.splitlines()[:6]) or "no policy reported")
        greenboot = self.journal("-b -u greenboot-healthcheck")
        self.check("greenboot's control plane check", required_passed(greenboot),
                   "required script %s success!: %s" % (CP_REQUIRED, required_passed(greenboot)))
        journal = self.journal("-b -u rikuri-control-plane")
        self.check("no claim code in the journal", code_kept_out(journal),
                   "%r in the service's journal: %s; a code there: %s"
                   % (CODE_NOT_SHOWN, CODE_NOT_SHOWN in journal, bool(CLAIM_CODE.search(journal))))
        self.keep("02-control-plane.out", "\n\n".join([show, screen, active or "", logins or "", tty1, address_detail,
                                                       hostname, nic, mdns, udp,
                                                       ss, policy, pem, greenboot, journal]))

    def load_variants(self) -> None:
        archive = os.path.join(self.workdir, "image.tar")
        self.run(["podman", "save", "--format", "oci-archive", "-o", archive, self.image], sudo=True, timeout=1800)
        self.run(["chmod", "0644", archive], sudo=True)
        with open(archive, "rb") as f:
            self.vm("podman load", stdin=f, timeout=1800)
        for name, text in (("broken", containerfile_broken(self.image)),
                           ("a", containerfile_label(self.image, "a")),
                           ("b", containerfile_label(self.image, "b"))):
            self.write_in_vm("/root/drill/%s/Containerfile" % name, text)
            self.vm("podman build --network=none -t localhost/rikuri-os:%s /root/drill/%s" % (name, name),
                    timeout=1800)
        self.log("variants built in the VM: broken, a, b")

    def subid_files(self) -> list:
        return [self.vm("cat %s" % f, check=False) or "" for f in SUBID_FILES]

    def userns_auto(self) -> None:
        """The containers range is in place (added at the first boot), the
        unit ran and succeeded in this boot, and a container with its own
        range of user IDs starts."""
        files = self.subid_files()
        unit = self.vm("systemctl show -p ActiveState -p Result rikuri-containers-subid.service", check=False) or ""
        journal = self.journal("-u rikuri-containers-subid")    # every boot: "added" is the first one's
        run = self.vm("podman run --rm --userns=auto --network=none --read-only %s /usr/bin/true && echo started"
                      % self.image, check=False) or ""
        self.keep("01b-userns-auto.out", "\n".join(SUBID_FILES[i] + ":\n" + files[i] for i in range(2))
                  + "\n" + unit + "\n" + journal + "\n" + run)
        once = all(subid_once(text) for text in files)
        self.check("the containers range", once and unit_ran(unit) and container_started(run),
                   "the range once in both files: %s; the unit ran and succeeded: %s; a --userns=auto container "
                   "started: %s" % (once, unit_ran(unit), container_started(run)))

    def rename(self) -> None:
        """5c.4b-1, last: every earlier check reaches the node as
        rikurisetup.local. Polkit refuses the rename to another user (nobody,
        through busctl, never interactive). The drill claims the node with a
        code armed at the console as the service's user (the code stays in
        memory, never in the evidence) and renames it to rikuri01 through
        PUT /api/node/name: the daemon's own D-Bus client, polkit's rule and
        hostnamed, as the owner's browser will. Then, with the same service
        process, HTTPS answers as rikuri01.local trusting only the node's CA
        and lists only that name, and refuses rikurisetup.local by its
        certificate and by its Host check; and the same after the service
        restarts, reading the name from /etc/hostname."""
        lines = []
        cafile, status = self.node_cafile("node-ca-rename.crt")
        fingerprint = None
        if cafile:
            with open(cafile, encoding="ascii") as f:
                fingerprint = pem_fingerprint(f.read())
        run_before = self.vm(SHOW_CP_RUN, check=False) or ""

        other = self.vm(RENAME_AS_OTHER, check=False)
        kept = first_name(self.vm(STATIC_NAME, check=False))
        renamed, detail = False, "no CA certificate to trust (/ca.crt: %s)" % status
        suggested, suggested_detail = False, detail
        again, again_detail = False, detail
        if cafile:
            (renamed, detail, suggested, suggested_detail,
             again, again_detail) = self.rename_as_owner(cafile)
        static = first_name(self.vm(STATIC_NAME, check=False))
        kernel = (self.vm(HOSTNAME_CMD, check=False) or "").strip()
        ok = polkit_refused(other) and kept == NODE_HOSTNAME and renamed and static == RENAMED and kernel == RENAMED
        detail = "as nobody: exit %s, %r; /etc/hostname then %r; %s; then /etc/hostname %r, the kernel's name %r" % (
            exit_status(other), " ".join((other or "").split())[:160], kept, detail, static, kernel)
        self.check("the owner renames the node, and no other user can", ok, detail)
        lines.append(detail)

        unused = self.vm(LOOKUP_UNUSED, check=False)
        suggested_detail += "; resolved, for a name nothing answers (as nobody): %r" % " ".join(
            (unused or "").split())[:200]
        self.check("the node suggests the first free name", suggested, suggested_detail)
        lines.append(suggested_detail)
        static_after = first_name(self.vm(STATIC_NAME, check=False))
        again_detail += "; then /etc/hostname %r" % static_after
        self.check("a named node is not renamed again", again and static_after == RENAMED, again_detail)
        lines.append(again_detail)

        served, detail = self.named_only(cafile, fingerprint)
        run_after = self.vm(SHOW_CP_RUN, check=False) or ""
        detail += "; the service %s -> %s" % ("; ".join(run_before.split()), "; ".join(run_after.split()))
        self.check("the new name only, at once and with no restart", served and same_run(run_before, run_after),
                   detail)
        lines.append(detail)

        self.vm(RESTART_CP, check=False)
        for attempt in range(RENAME_TRIES):
            if attempt:
                time.sleep(self.rename_pause)
            served, detail = self.named_only(cafile, fingerprint)
            if served:
                break
        run_restarted = self.vm(SHOW_CP_RUN, check=False) or ""
        restarted = main_pid(run_restarted) is not None and main_pid(run_restarted) != main_pid(run_after)
        detail += "; the service %s -> %s" % ("; ".join(run_after.split()), "; ".join(run_restarted.split()))
        self.check("the new name only, after a restart", served and restarted, detail)
        lines.append(detail)

        # Household task 4 (option B): the claimed node answers rikuri.local
        # itself, beside resolved, after the restart above too. The VM has no
        # default route at this step, so the daemon finds no LAN address and
        # rightly does not host (CI run 49163818510). As the address case does,
        # the drill adds a temporary route for the asks and removes it after
        # (owner 2026-12-13, option 1); the node's code is unchanged.
        guest = guest_address(self.vm(GUEST_ADDRESS, check=False))
        asked = ""
        self.vm(PROBE_ROUTE_ADD, check=False)
        try:
            for attempt in range(FRONT_DOOR_TRIES):
                if attempt:
                    time.sleep(self.rename_pause)
                asked = self.vm(MDNS_ASK, check=False) or ""
                if mdns_answers(asked):
                    break
        finally:
            self.vm(PROBE_ROUTE_DEL, check=False)
        resolved = self.vm(RESOLVED_ACTIVE, check=False) or ""
        logged = self.vm(FRONT_DOOR_LOG, check=False) or ""
        detail = ("asked rikuri.local A from the node: %r; the node's address %s; systemd-resolved %r;"
                  " the service logged: %r") % (
            " ".join(asked.split())[:400], guest, resolved.strip(), " | ".join(logged.splitlines())[:1200])
        self.check("the claimed node answers rikuri.local beside systemd-resolved",
                   front_door_answered(mdns_answers(asked), guest, resolved), detail)
        lines.append(detail)
        self.keep("05-rename.out", "\n".join(lines) + "\n")

    def rename_as_owner(self, cafile):
        """Claims the node with a code armed at the console, asks it for a
        name (5c.4b-2), renames it through the API, and asks again: (whether
        the rename answered as it should, what happened; whether the
        suggestion was rikuri01, what it was; whether the second rename was
        refused, what happened). Neither the code nor the password is in what
        it returns."""
        none = (False, "not claimed")
        code = armed_code(self.vm(REARM_AS_CP, check=False))
        if code is None:
            return (False, "no claim code armed at the console") + none + none
        password = secrets.token_urlsafe(24)
        try:
            raw = self.send_tls("POST", "/api/claim", json.dumps({"code": code, "password": password}).encode(),
                                cafile)
            status, body = parse_http(raw)
            cookie = session_cookie(http_header(raw, "set-cookie"))
            reply = json.loads(body) if status == 201 else {}
            csrf = reply.get("csrf_token") if isinstance(reply, dict) else None
        except (OSError, ValueError) as e:
            return (False, "the claim: no answer (%s)" % e) + none + none
        if status != 201 or not cookie or not isinstance(csrf, str):
            return (False, "the claim: %s, a session %s" % (status, "opened" if cookie else "not opened")) + none + none
        session = ("Cookie", "rikuri_session=" + cookie)
        try:
            status, body = parse_http(self.send_tls("GET", "/api/node/name/suggestion", b"", cafile,
                                                    headers=(session,)))
            suggested = status == 200 and json.loads(body) == {"name": RENAMED}
            suggested_detail = "GET /api/node/name/suggestion: %s %s" % (
                status, body[:120].decode("utf-8", "replace"))
        except (OSError, ValueError) as e:
            suggested, suggested_detail = False, "GET /api/node/name/suggestion: no answer (%s)" % e

        def put(name):
            return parse_http(self.send_tls("PUT", "/api/node/name", json.dumps({"name": name}).encode(), cafile,
                                            headers=(session, ("X-CSRF-Token", csrf))))
        try:
            status, body = put(RENAMED)
            reply = json.loads(body)
        except (OSError, ValueError) as e:
            return (False, "claimed; the rename: no answer (%s)" % e, suggested, suggested_detail) + none
        ok = status == 200 and reply == {"name": RENAMED, "host": RENAMED_NAME}
        detail = "claimed; PUT /api/node/name: %s %s" % (status, body[:120].decode("utf-8", "replace"))
        # The same name again: a node that let it through would change
        # nothing, so no later check is spoiled by it.
        try:
            status, body = put(RENAMED)
            again = again_refused(status, body)
            again_detail = "PUT /api/node/name again (%s): %s %s" % (RENAMED,
                       status, body[:120].decode("utf-8", "replace"))
        except OSError as e:
            again, again_detail = False, "PUT /api/node/name again: no answer (%s)" % e
        return ok, detail, suggested, suggested_detail, again, again_detail

    def named_only(self, cafile, fingerprint):
        """Whether HTTPS answers as the new name only, and what happened:
        /api/setup as rikuri01.local, trusting only the node's CA, lists only
        that name; rikurisetup.local is refused by the certificate; and on a
        connection verified as rikuri01.local, `Host: rikurisetup.local` is
        refused (421)."""
        if not cafile:
            return False, "no CA certificate to trust"
        try:
            status, body = parse_http(self.fetch_tls("/api/setup", cafile, RENAMED_NAME))
            new = status == 200 and renamed_ok(body, fingerprint)
            new_detail = "as %s: %s %s" % (RENAMED_NAME, status, body[:160].decode("utf-8", "replace"))
        except OSError as e:     # a refused certificate among them
            new, new_detail = False, "no answer as %s (%s)" % (RENAMED_NAME, e)
        old, old_detail = self.refused_as(cafile, NODE_NAME)
        try:
            host, _ = parse_http(self.fetch_tls("/api/setup", cafile, RENAMED_NAME, host=NODE_NAME))
        except OSError as e:
            host = "no answer (%s)" % e
        return (new and old and host == 421,
                "%s; %s; Host: %s on a connection as %s: %s" % (new_detail, old_detail, NODE_NAME, RENAMED_NAME, host))

    def mdns_links(self) -> None:
        """PLAT-01: with a container's bridge and veth up, resolved answers
        mDNS on the NIC only; the unit run when resolved started and the one
        udev started for the bridge both succeeded."""
        run = self.vm(MDNS_RUN % self.image, check=False) or ""
        status = unit = bridge = nic = ""
        try:
            nic = (self.vm(NIC, check=False) or "").strip()
            for read in range(MDNS_READS):
                if read:
                    time.sleep(self.mdns_pause)
                status = self.vm(MDNS_STATUS, check=False) or ""
                if mdns_only(status, nic):
                    break
            unit = self.vm(SHOW_MDNS_LINKS, check=False) or ""
            bridge = self.vm(SHOW_MDNS_BRIDGE, check=False) or ""
        finally:
            self.vm(MDNS_STOP, check=False)
        self.keep("01c-mdns-links.out", "\n".join([run, nic, status, unit, bridge]))
        self.check("mDNS only on the node's interface, with a container's bridge up",
                   container_started(run) and mdns_only(status, nic) and oneshot_ran(unit) and oneshot_ran(bridge),
                   "a container started: %s; interface %r; %s; at resolved's start: %s; for %s: %s"
                   % (container_started(run), nic, "; ".join(line.strip() for line in status.splitlines()[:8]),
                      "; ".join(unit.split()), BRIDGE, "; ".join(bridge.split())))

    def subid_after_reboots(self) -> None:
        """Every boot since the first left the files as they were then."""
        files = self.subid_files()
        self.keep("05-subid-after-reboots.out", "\n".join(files))
        same = subid_unchanged(self.first_subid, files)
        self.check("the containers range after reboots", same,
                   "both files as at the first boot, with the range once, after every case's reboots: %s" % same)

    def switch(self, name: str, download_only: bool = False) -> None:
        self.vm("bootc switch %s--transport containers-storage localhost/rikuri-os:%s"
                % ("--download-only " if download_only else "", name), timeout=900)

    def boot_cause_case1(self, before: int) -> None:
        """After case1, which ends on the boot it waited for: the record since `before`."""
        entries = self.boot_causes_now()[before:]
        self.keep("02-case1-boot-cause.out", json.dumps(entries, indent=1))
        self.check("the boot cause after an update and its rollback", update_then_rollback(entries),
                   "recorded since the update was staged: %s" % causes(entries))
        self.check("the new image counted from its first boot", counted_from_first_boot(entries),
                   "three boots of the broken image, then the rollback: %s" % causes(entries))

    def held_boot(self, old_boot) -> str:
        """The next boot, held before greenboot's check: the node's pre-check
        has decided and the control plane has written a heartbeat. Returns
        boot_counter as the pre-check left it."""
        bid = wait_until(lambda: (lambda b: b if b and b != old_boot else None)(self.boot_id()),
                         timeout=600, what="the VM to boot and answer on SSH")
        wait_until(lambda: RULE_DECIDED.search(self.journal("-b -u greenboot-healthcheck")),
                   timeout=300, what="the node's pre-check to decide this boot")
        wait_until(lambda: (self.vm("cat %s" % HEARTBEAT, check=False) or "").strip(),
                   timeout=180, what="the control plane's heartbeat")
        self.held.append(bid)
        return boot_counter(self.vm("grub2-editenv /boot/grub2/grubenv list", check=False) or "")

    def case1_power_cuts(self) -> None:
        """Case 1b: the broken update again, its greenboot check held; two
        power cuts in its trial; the first given back, the second counted."""
        before = len(self.boot_causes_now())
        given_before = len((self.vm("cat %s" % GIVEN_BACK, check=False) or "").splitlines())
        self.write_in_vm(HOLD_FLAG, "")
        self.write_in_vm(HOLD_DROPIN, GREENBOOT_HOLDS)
        self.vm("systemctl daemon-reload")
        self.held = []
        self.switch("broken")
        counters = [self.held_boot(self.reboot())]
        for _ in range(2):
            self.kill_vm()
            self.start_vm()
            counters.append(self.held_boot(self.held[-1]))
        self.vm("rm -f %s" % HOLD_FLAG)
        outcome = wait_until(lambda: case1_outcome(self.status_quiet(), self.installed[1]),
                             timeout=900, interval=self.case1_poll, what="the broken update to roll back")
        self.wait_up(old_boot=self.held[-1])
        self.vm("rm -f %s && systemctl daemon-reload" % HOLD_DROPIN)
        entries = self.boot_causes_now()[before:]
        given = "\n".join((self.vm("cat %s" % GIVEN_BACK, check=False) or "").splitlines()[given_before:])
        self.keep("02-case1b.out", "\n".join([json.dumps(entries, indent=1), given, str(counters),
                                              self.journal("--grep 'greenboot|rikuri-unapplied-update'")]))
        ok, detail = power_cuts_counted(counters, given, entries)
        self.check("case 1b, power cuts in a new image's trial", ok and outcome == "rolled back",
                   "%s; %s" % (outcome, detail))

    def case1(self) -> None:
        self.switch("broken")
        old = self.reboot()
        # Three boots of the broken image, counted from its first (D22's rule,
        # 2026-11-20), then greenboot's rollback and a boot of the installed
        # image; or, when finalize fails at the shutdown, the installed image
        # at once with the update dropped.
        outcome = wait_until(lambda: case1_outcome(self.status_quiet(), self.installed[1]),
                             timeout=600, interval=self.case1_poll, what="the broken update to roll back or be dropped")
        self.wait_up(old_boot=old)
        everything = self.journal("--grep 'greenboot|rikuri-unapplied-update|bootc'")
        if outcome == "never applied":
            finalize = self.journal(FINALIZE_JOURNAL)
            self.keep("02-case1.out", "\n".join([self.journal("--list-boots"), everything, finalize, self.status()]))
            self.check("case 1, a failing update", False,
                       "never applied: the update was dropped at shutdown, not rolled back; "
                       "'never applied' logged: %s; ostree-finalize-staged: %s"
                       % (NEVER_APPLIED in everything, finalize_error(finalize) or "no error line kept"))
            return
        self.keep("02-case1.out", self.journal("--list-boots") + "\n" + everything + "\n" + self.status())
        marker = (self.vm("cat %s" % MARKER, check=False) or "").strip()
        self.check("case 1, a failing update", ROLLED_BACK in everything and marker == "vm-drill marker",
                   "rolled back: %s; marker intact: %s" % (ROLLED_BACK in everything, marker == "vm-drill marker"))

    def status_quiet(self) -> str:
        try:
            return self.vm("bootc status --format json", check=False, timeout=30) or ""
        except subprocess.TimeoutExpired:
            return ""

    def record_lines(self) -> int:
        return len((self.vm("cat /var/lib/rikuri/update-not-applied", check=False) or "").splitlines())

    def hold_first(self) -> None:
        """Hold greenboot's check at the next boot, before the node's pre-check."""
        self.write_in_vm(HOLD_FLAG, "")
        self.write_in_vm(HOLD_FIRST_DROPIN, GREENBOOT_HOLDS)
        self.vm("systemctl daemon-reload")
        # Case 3b cuts the power moments later: on the LUKS root the unsynced hold was
        # lost (CI run 47785956761). syncfs of the root only, never /boot's, whose
        # durability case 3b tests through the node's own flush.
        self.vm("sync -f %s %s" % (HOLD_FLAG, HOLD_FIRST_DROPIN))

    def counter_held_first(self, old_boot):
        """At the boot after old_boot, held before the node's pre-check: boot_counter
        as GRUB left it (None: unset), then the hold released."""
        return boot_counter(self.grubenv_held(old_boot))

    def grubenv_held(self, old_boot) -> str:
        """At the boot after old_boot, held before the node's pre-check: grubenv as GRUB
        left it (grub2-editenv's list), then the hold released."""
        wait_until(lambda: (lambda b: b if b and b != old_boot else None)(self.boot_id()),
                   timeout=900, what="the VM to boot and answer on SSH")
        wait_until(lambda: (self.vm("systemctl show -p ActiveState --value greenboot-healthcheck.service",
                                    check=False) or "").strip() == "activating",
                   timeout=300, what="greenboot's check to start, held before the node's pre-check")
        grubenv = self.vm("grub2-editenv /boot/grub2/grubenv list", check=False) or ""
        self.vm("rm -f %s" % HOLD_FLAG)
        return grubenv

    def release_first(self) -> None:
        self.vm("rm -f %s && systemctl daemon-reload" % HOLD_FIRST_DROPIN)

    def never_applied(self, case: str, name: str, lines_before: int, first=None) -> None:
        digest = self.booted_digest()
        journal = self.journal("-b")
        grubenv = self.vm("grub2-editenv /boot/grub2/grubenv list", check=False) or ""
        record = self.vm("cat /var/lib/rikuri/update-not-applied", check=False) or ""
        stays = digest is not None and digest == self.installed[1]
        new_line = len(record.splitlines()) > lines_before
        self.keep("%s-boot.out" % name, "\n".join([self.status(), grubenv, record, journal]))
        old = self.reboot()
        self.wait_up(old_boot=old)
        after = self.booted_digest()
        still = after is not None and after == self.installed[1]
        no_counter = boot_counter(grubenv) is None
        # N1: never armed, so GRUB never counted the image the node kept.
        never_armed = first is None
        self.check(case, stays and still and NEVER_APPLIED in journal
                   and "greenboot_next_deployment_id" not in grubenv and no_counter and never_armed and new_line,
                   "on the installed image: %s, after one more reboot: %s; 'never applied' logged: %s; "
                   "trigger cleared: %s; no boot counter at its first boot: %s (%s); no boot counter left: %s; "
                   "a new record line: %s"
                   % (stays, still, NEVER_APPLIED in journal, "greenboot_next_deployment_id" not in grubenv,
                      never_armed, first, no_counter, new_line))

    def write_in_vm(self, path: str, text: str) -> None:
        p = subprocess.run(ssh_argv(self.key, PORT, "mkdir -p %s && cat > %s" % (os.path.dirname(path), path)),
                           input=text, capture_output=True, text=True, errors="replace", timeout=60, check=False)
        if p.returncode != 0:
            raise DrillFailure("writing %s in the VM: %s" % (path, p.stderr))

    def set_dropin(self, text: str) -> None:
        self.write_in_vm(DROPIN, text)
        self.vm("systemctl daemon-reload")

    def case2b(self) -> None:
        lines = self.record_lines()
        before = len(self.boot_causes_now())
        self.switch("a")
        self.set_dropin(FINALIZE_FAILS)
        self.hold_first()
        old = self.reboot()
        first = self.counter_held_first(old)
        self.wait_up(old_boot=old)
        self.release_first()
        entries = self.boot_causes_now()[before:]
        self.keep("03-case2b-boot-cause.out", json.dumps(entries, indent=1))
        self.check("the boot cause after a clean shutdown, the update not applied", causes(entries) == ["clean"],
                   "recorded for the shutdown whose finalize failed: %s" % causes(entries))
        self.never_applied("case 2b, finalize fails", "03-case2b", lines, first)

    def case2d(self) -> None:
        """An update staged download-only: ostree's finalize keeps it, and
        returns success; the image the node kept is never counted (N1,
        docs/build-records/2026-11-20-boot-counter-download-only.md)."""
        lines = self.record_lines()
        self.switch("a", download_only=True)
        status = self.status_quiet()
        self.keep("03-case2d-staged.out", status)
        if not staged_download_only(status):
            raise DrillFailure("case 2d: bootc did not stage the update download-only")
        self.hold_first()
        old = self.reboot()
        first = self.counter_held_first(old)
        self.wait_up(old_boot=old)
        self.release_first()
        self.never_applied("case 2d, an update downloaded only", "03-case2d", lines, first)

    def case2e(self) -> None:
        """A staged update cancelled in the shutdown, after the node noted it:
        ostree removes its staged state and its deployment, and finalize has
        nothing to do; the image the node kept is never counted (N1,
        docs/build-records/2026-11-20-boot-counter-cancelled.md)."""
        lines = self.record_lines()
        self.switch("a")
        self.write_in_vm(CANCEL_DROPIN, CANCELS)
        self.vm("systemctl daemon-reload")
        self.hold_first()
        old = self.reboot()
        first = self.counter_held_first(old)
        self.wait_up(old_boot=old)
        self.release_first()
        self.never_applied("case 2e, an update cancelled during the shutdown", "03-case2e", lines, first)

    def serial_text(self) -> str:
        serial = os.path.join(self.workdir, "serial-%d.log" % self.starts)
        return self.run(["cat", serial], check=False, sudo=True).stdout or ""

    def case3b(self) -> None:
        """A power cut seconds after the node's own grubenv write: GRUB must read it
        (docs/build-records/2026-11-22-grubenv-flush-node-write.md)."""
        state = self.vm("systemctl show -p ActiveState -p Result %s" % FLUSH_UNIT, check=False) or ""
        self.hold_first()
        self.vm(BASELINE_3B)
        self.vm(FREEZE)
        before = self.vm(FILEFRAG, check=False) or ""
        bid = self.boot_id()
        said = self.vm(NODE_WRITE, check=False) or ""
        written = time.monotonic()
        moved = self.vm(FILEFRAG, check=False) or ""
        since = round(time.monotonic() - written, 1)
        self.kill_vm()
        self.log("the node's write was made %ss before the power was cut" % since)
        self.start_vm()
        held = self.grubenv_held(bid)
        self.release_first()
        searched_out = self.vm(CASE3B_SEARCH, check=False)
        failures = journal_search(searched_out)
        self.keep("04-case3b.out", "\n".join([
            "cut %ss after the node's write" % since, "--- %s at the boot before the cut" % FLUSH_UNIT, state,
            "--- grubenv's blocks before the write", before, "--- the node's write", said,
            "--- grubenv's blocks after it", moved, "--- grubenv at the held boot", held,
            "--- the journal search (matches, rc=, stderr:)", searched_out or "(no output: the search did not run)",
            self.journal("-b -u greenboot-healthcheck")]))
        ok, detail = case3b_result(held, said, state, failures, since)
        self.check("case 3b, a power cut seconds after the node's grubenv write", ok, detail)

    def case3(self) -> None:
        lines = self.record_lines()
        before = len(self.boot_causes_now())
        self.switch("b")
        self.set_dropin(FINALIZE_HOLDS)
        self.hold_first()
        offset = len(self.serial_text())
        asked = self.vm_time()
        old = self.reboot()
        # Deterministic: the trigger has stopped in this shutdown, and finalize,
        # ordered after it, is held by the drop-in's sleep; cut within the hold.
        wait_until(lambda: trigger_stopped(self.serial_text(), offset), timeout=POWER_CUT_AFTER_S * 4,
                   interval=1, what="greenboot's rollback trigger to stop in this shutdown")
        time.sleep(2)
        self.log("the rollback trigger stopped in this shutdown (serial console); finalize is held; "
                 "cutting the power")
        self.kill_vm()
        self.start_vm()
        first = self.counter_held_first(old)
        self.wait_up(timeout=900)
        self.release_first()
        entries = self.boot_causes_now()[before:]
        self.keep("04-case3-boot-cause.out", json.dumps(entries, indent=1) + "\nreboot asked at %s\n" % asked)
        on_time = (asked is not None and len(entries) == 1
                   and dated(entries[0], asked - POWER_CUT_BEFORE_S, asked + POWER_CUT_AFTER_REBOOT_S))
        self.check("the boot cause after a power cut, with its time", causes(entries) == ["power-cut"] and on_time,
                   "recorded: %s; last alive %s, the reboot asked for at %s"
                   % (causes(entries), entries[0].get("last_alive") if entries else None, asked))
        # Here, while the power cut is still the last restart: never_applied
        # reboots cleanly (CI run 44665429544).
        self.boot_cause_told()
        self.never_applied("case 3, a power cut during the update", "04-case3", lines, first)

    # --- 2c: the node's own update command and the signature policy --------
    def serve_registry(self, binary: str) -> None:
        try:
            self.registry = sp.start_registry(binary, os.path.join(self.workdir, "registry"))
        except RuntimeError as e:
            raise DrillFailure(str(e))
        for argv in seed_argvs(self.image):
            self.run(argv, timeout=1800)
        self.log("the drill's registry holds %s, its signature, and %s" % (SIGNED_REF, UNSIGNED_REF))

    def stop_registry(self) -> None:
        if self.registry is not None:
            self.registry.terminate()
            self.registry.wait(timeout=30)

    def configure_mirror(self) -> None:
        try:
            registries_d = sp.ci_registries_d(self.vm("cat " + sp.REGISTRIES_D_FILE) or "", MIRROR_REPO)
        except ValueError as e:
            raise DrillFailure(str(e))
        self.write_in_vm(MIRROR_CONF, mirror_conf())
        self.write_in_vm(MIRROR_REGISTRIES_D, registries_d)

    def bootc_switch(self, ref: str):
        p = self.run(ssh_argv(self.key, PORT, "bootc switch " + ref), check=False, timeout=1800)
        return p.returncode, p.stdout + p.stderr

    def case4(self) -> None:
        rc, out = self.bootc_switch(UNSIGNED_REF)
        status = self.status()
        self.keep("06-case4.out", "bootc switch %s: exit %d\n%s\n%s" % (UNSIGNED_REF, rc, out, status))
        last = (out.strip().splitlines() or [""])[-1].replace("|", "/")
        self.check("case 4, an unsigned update refused", unsigned_refused(rc, out, status),
                   "bootc switch exit %d: %s; staged: %s" % (rc, last[-300:], staged(status)))

    def case5(self) -> None:
        rc, out = self.bootc_switch(SIGNED_REF)
        status = self.status()
        self.keep("07-case5.out", "bootc switch %s: exit %d\n%s\n%s" % (SIGNED_REF, rc, out, status))
        self.check("case 5, a signed update staged", signed_staged(rc, status),
                   "bootc switch exit %d; staged: %s; the spec follows: %s" % (rc, staged(status), spec_image(status)))

    # --- the N150 update drill's menu, typed at tty1 -----------------------------
    def press(self, text: str) -> None:
        """Press the keys for text on the VM's keyboard (QMP send-key): they reach tty1, the
        console the monitor shows, as the owner's keyboard does at the N150."""
        keys = qmp_keys(text)
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
            s.settimeout(30)
            s.connect(self.qmp)
            replies = s.makefile("r", encoding="utf-8", errors="replace")

            def ask(command) -> None:
                s.sendall((json.dumps(command) + "\n").encode("ascii"))
                while True:
                    line = replies.readline()
                    if not line:
                        raise DrillFailure("QEMU's monitor closed while pressing keys")
                    reply = json.loads(line)
                    if "error" in reply:
                        raise DrillFailure("QEMU refused %s: %s" % (command["execute"], reply["error"]))
                    if "return" in reply:
                        return
            replies.readline()   # QEMU's greeting
            ask({"execute": "qmp_capabilities"})
            for k in keys:
                ask(qmp_send_key(k))
                time.sleep(self.key_pause)

    def tty1_shows(self, text: str, what: str, timeout: float = 120) -> str:
        """Wait until tty1 holds text; tty1's whole screen."""
        seen = [""]

        def shows():
            seen[0] = self.vm(TTY1_TEXT, check=False) or ""
            return text in " ".join(seen[0].split())
        try:
            wait_until(shows, timeout=timeout, interval=self.screen_pause, what=what)
        except DrillFailure:
            self.keep("12-update-drill-tty1.out", seen[0])
            raise
        return seen[0]

    def exit_seen(self) -> list:
        """What drill_left judges after EXIT: tty1's screen, the drill unit's and the claim
        screen's states, and this boot's journal of the drill unit. `systemctl show` answers
        with exit 0 for a stopped unit; `is-active` exits 3, which vm() reads as no answer
        (repair 2)."""
        return [self.vm(TTY1_TEXT, check=False) or "",
                self.vm("systemctl show -p ActiveState --value rikuri-update-drill.service", check=False) or "",
                self.vm("systemctl show -p ActiveState --value rikuri-claim-screen.service", check=False) or "",
                self.journal("-b -u rikuri-update-drill.service")]

    def update_drill(self) -> None:
        """FAIL-APPLY run through the update drill's menu, as the runbook tells the owner:
        DRILL typed on the claim screen, the case, the release name, START; then, after the
        boot, DRILL again shows the recorded cause and the booted image. The release is the
        signed image case 5 staged (a release the node's policy admits); its finalize fails,
        so the node stays on the installed image (docs/runbooks/n150-update-drill.md)."""
        lines = self.record_lines()
        before = len(self.boot_causes_now())
        self.press("DRILL\n")
        menu = self.tty1_shows("UPDATE DRILL (stage 1)", "the update drill's menu on tty1")
        unit = self.vm("systemctl show -p ActiveState -p User rikuri-update-drill.service", check=False) or ""
        self.check("the update drill's menu opens when DRILL is typed at tty1",
                   "ActiveState=active" in unit, "tty1 shows the menu; the unit: %s" % " ".join(unit.split()))
        self.press("FAIL-APPLY\n")
        self.tty1_shows("Type the release name", "the menu to ask for the release name")
        self.press(SIGNED_REF.rsplit(":", 1)[1] + "\n")
        self.tty1_shows("Type START", "the menu to ask for START")
        old = self.boot_id()
        self.press("START\n")
        self.wait_up(old_boot=old, timeout=1800)
        entries = self.boot_causes_now()[before:]
        digest = self.booted_digest()
        journal = self.journal("-b")
        record = self.vm("cat /var/lib/rikuri/update-not-applied", check=False) or ""
        stays = digest is not None and digest == self.installed[1]
        new_line = len(record.splitlines()) > lines
        self.keep("12-update-drill-boot.out", "\n".join([menu, json.dumps(entries, indent=1), self.status(), record]))
        self.check("the update drill's FAIL-APPLY from the menu: never applied, cause clean",
                   stays and causes(entries) == ["clean"] and NEVER_APPLIED in journal and new_line,
                   "on the installed image: %s; causes recorded: %s; 'never applied' logged: %s; a new record "
                   "line: %s" % (stays, causes(entries), NEVER_APPLIED in journal, new_line))
        self.press("DRILL\n")
        shown = self.tty1_shows("UPDATE DRILL (stage 1)", "the update drill's menu after the boot")
        self.keep("12-update-drill-after.out", shown)
        self.check("the update drill's menu shows the recorded cause and the booted image",
                   drill_reports(shown, "clean", digest), " ".join(shown.split())[:300])
        self.press("EXIT\n")
        seen = ["", "", "", ""]

        def left():
            seen[:] = self.exit_seen()
            return drill_left(*seen)
        try:
            wait_until(left, timeout=120, interval=self.screen_pause, what="the claim screen after EXIT")
            ok = True
        except DrillFailure:
            ok = False
        self.keep("12-update-drill-exit.out", "\n".join(seen))
        self.check("the update drill's EXIT brings the claim screen back", ok,
                   "tty1: %s; drill unit: %s; claim screen: %s; journal: %s"
                   % (" ".join(seen[0].split())[:120], seen[1].strip(), seen[2].strip(),
                      " ".join(seen[3].split())[-160:]))

    def post_mortem(self) -> None:
        """What the VM can still say after a failure: every boot's greenboot and check lines."""
        try:
            text = "\n".join([self.journal("--list-boots"), self.status_quiet(),
                              self.vm("grub2-editenv /boot/grub2/grubenv list", check=False, timeout=30) or "",
                              self.vm("findmnt /boot; lsblk -f", check=False, timeout=30) or "",
                              self.journal("--grep 'greenboot|rikuri-unapplied-update|bootc|finalize'"),
                              # ostree's own lines name why finalizing failed (they lack "finalize").
                              self.journal("-u ostree-finalize-staged.service -u ostree-finalize-staged-hold.service")])
        except (DrillFailure, subprocess.TimeoutExpired, OSError) as e:
            text = "the VM did not answer: %s" % e
        self.keep("99-post-mortem.out", text)

    def collect(self) -> None:
        for i in range(1, self.starts + 1):
            serial = os.path.join(self.workdir, "serial-%d.log" % i)
            self.keep("serial-%d.log" % i, self.run(["cat", serial], check=False, sudo=True).stdout)
        if self.tpm and os.path.exists(os.path.join(self.tpm, "swtpm.log")):
            with open(os.path.join(self.tpm, "swtpm.log"), encoding="utf-8", errors="replace") as f:
                self.keep("swtpm.log", f.read())

    def summary(self) -> str:
        lines = ["### Rollback drill (x86_64, KVM)", "", "| Case | Result | Detail |", "|---|---|---|"]
        for case, ok, detail in self.results:
            lines.append("| %s | %s | %s |" % (case, "Pass" if ok else "**Fail**", detail))
        return "\n".join(lines) + "\n"


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--image", required=True)
    ap.add_argument("--workdir", required=True)
    ap.add_argument("--artifacts", required=True)
    ap.add_argument("--registry", required=True)
    a = ap.parse_args(argv)
    os.makedirs(a.artifacts, exist_ok=True)
    drill = Drill(a.image, a.workdir, a.artifacts)
    error = None
    try:
        drill.install()
        drill.first_boot()
        drill.boot_cause_first_boot()
        drill.boot_automount()
        drill.shell_login()
        drill.control_plane()
        drill.setup_pages()
        drill.owner_pages()
        drill.setup_hub()
        drill.load_variants()
        before = len(drill.boot_causes_now())
        drill.case1()
        drill.boot_cause_case1(before)
        drill.case1_power_cuts()
        drill.case2b()
        drill.case2d()
        drill.case2e()
        drill.case3()
        drill.case3b()
        # After the cases, so that a --userns=auto run (which may add ID-mapped
        # layers to the storage bootc switch reads) cannot touch them; run 2
        # (40057729110) saw case 1's update fail to finalize with it before.
        drill.subid_after_reboots()
        drill.userns_auto()
        drill.mdns_links()
        # Last: the signed update stays staged, and no reboot follows.
        drill.serve_registry(a.registry)
        drill.configure_mirror()
        drill.case4()
        drill.case5()
        drill.rename()
        # Last of all: the update drill's menu, typed at tty1, reboots the node once.
        drill.update_drill()
    except (DrillFailure, subprocess.TimeoutExpired) as e:
        error = str(e)
        drill.check("drill", False, error)
        drill.post_mortem()
    finally:
        drill.stop_registry()
        try:
            drill.collect()
        except (DrillFailure, subprocess.TimeoutExpired, OSError) as e:
            drill.log("collecting the serial logs failed: %s" % e)
    text = drill.summary()
    print(text)
    path = os.environ.get("GITHUB_STEP_SUMMARY")
    if path:
        with open(path, "a", encoding="utf-8") as f:
            f.write(text)
    return verdict(drill.results, error)


if __name__ == "__main__":
    sys.exit(main())
