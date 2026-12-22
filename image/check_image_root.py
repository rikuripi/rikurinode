#!/usr/bin/env python3
"""Check an OS image's root filesystem against what the node relies on.

    check_image_root.py <root> --fedora <release>

<root> is the image's filesystem, mounted read-only (.github/workflows/image.yml
runs this on every build). Every finding is printed; any finding fails (exit 1).
Lessons register PLAT-01: the host is defined by the image, and an image test
asserts the shipped host configuration. Its tests (tests/test_check_image_root.py)
run in the full gate on fixture roots, so no image or container runs on this
machine. Record: docs/build-records/2026-10-12-stage1-os-image.md

Paths are always read inside <root>, and a link in any component of a path ends
the read: an absolute link would point into the machine running the check, not
into the image. The key scan prints what it read per tree and which trees it
skipped (a link, absent), so an empty scan is visible in the CI log; an `etc`
with nothing read is a finding. In the image, `opt`, `usr/local` and `root`
should be links into `var` (ostree's layout) and show as skipped, their files
reached under `var`: CI's log on the real root shows whether they do.

greenboot.conf is accepted in one form only, the one greenboot's INI reader
(rust-ini, through the config crate) and this check read alike: printable ASCII
and newlines; a comment is `#` in column 0; a blank line is empty; a key line is
exactly `GREENBOOT_MAX_BOOT_ATTEMPTS=<digits>` or
`DISABLED_HEALTHCHECKS=("name" "name")` (or `=()`), one space between the quoted
names and no other whitespace. Anything else is a finding: greenboot reads an
indented comment, a control byte or a stray space differently (verifier round 1:
with the DNS check left on) and falls back to its defaults silently.

The key scan refuses, in etc, root, var, usr/local, opt, tmp and boot (regular
files up to SECRET_MAX_BYTES; a link is never read): a PEM private key
(`-----BEGIN … PRIVATE KEY-----`, PGP's `PRIVATE KEY BLOCK` included); an SSH
host key under etc/ssh, by name; a Tor onion service key by name
(`hs_ed25519_secret_key`) or any file with Tor's `== ed25519v1-secret` header;
an age secret key (`AGE-SECRET-KEY-1…`); a `PrivateKey =` line in a file under
etc/wireguard. Not scanned: Fedora's own files under /usr (they ship test keys);
the project's additions there are covered by the gate's secret scan.

A Quadlet HealthCmd= or HealthStartupCmd= is accepted in one form only, the exec
form: a JSON array of two or more items, each of plain characters (no space,
quote, backslash, % or $, which Quadlet or systemd would change), the first an
absolute path. Podman runs any other form through /bin/sh -c, which a shell-less
image lacks, so the unit never becomes ready and nothing says why. Every file in
the unit folders is read and must be printable ASCII; a link, a continuation
line, or a PodmanArgs= that names health or holds a character Quadlet unescapes
or systemd expands is a finding. Not covered: a .kube unit's YAML probes, a
systemd drop-in for the generated service, and an image's own HEALTHCHECK
(docs/build-records/2026-10-25-healthcmd-exec-form.md).

The node accepts its OS image, ghcr.io/rikuripi/rikurinode, only signed by the
main or the spare key (ADR 0004, D6 and D7): etc/containers/policy.json, parsed
as JSON with no key twice, must equal POLICY_EXPECTED; the registries.d file that
makes containers/image look for cosign's signature must be exactly its three
lines (comments in column 0 and blank lines aside); no other registries.d file
may name the image, nor be a link; the two public keys must be the owner's, by
SHA-256; and root's own containers config, which containers/image reads instead
of /etc's, must not be in the image. The policy is ASCII; the registries.d file
printable ASCII. The policy's
behaviour is proven in CI (.github/workflows/image.yml) and was probed in
docs/build-records/evidence/2026-10-25-signature-policy/ (03, 04).
"""
from __future__ import annotations

import argparse
import fnmatch
import hashlib
import json
import os
import re
import stat
import sys

GREENBOOT_BIN = "usr/libexec/greenboot/greenboot"
GREENBOOT_CONF = "etc/greenboot/greenboot.conf"
CHECK_DIRS = ("usr/lib/greenboot/check/required.d", "usr/lib/greenboot/check/wanted.d",
              "etc/greenboot/check/required.d", "etc/greenboot/check/wanted.d")

# The values the node relies on (owner, 2026-10-12). greenboot reads the file
# as INI and uses its defaults, silently, when it cannot; so the file is
# closed-world: only these keys, once each, outside any [section].
GREENBOOT_EXPECTED = {
    "GREENBOOT_MAX_BOOT_ATTEMPTS": "3",
    "DISABLED_HEALTHCHECKS": ["01_repository_dns_check.sh", "01_update_platforms_check.sh"],
}
# D22 against greenboot-rs #219: before greenboot reads its rollback trigger, a
# check clears it when the update it names was never applied. The drop-in must
# run it with "-", so a failure of the check leaves greenboot's own behaviour.
# Record: docs/build-records/2026-10-22-d22-unapplied-update.md
UNAPPLIED_CHECK = "usr/libexec/rikuri/greenboot-unapplied-update"
UNAPPLIED_DROPIN = "usr/lib/systemd/system/greenboot-healthcheck.service.d/50-rikuri-unapplied-update.conf"
UNAPPLIED_EXEC = "ExecStartPre=-/" + UNAPPLIED_CHECK
# greenboot-rs #218: the rollback trigger runs at every shutdown only when its
# unit conflicts with and precedes final.target, whatever the /boot layout.
# Record: docs/build-records/2026-10-22-greenboot-218.md
TRIGGER_DROPIN = "usr/lib/systemd/system/greenboot-set-rollback-trigger.service.d/50-rikuri-run-at-shutdown.conf"
TRIGGER_LINES = ("Conflicts=final.target", "Before=final.target")
# D22's rollback rule: after greenboot's own ExecStop, arm boot_counter for the
# staged update, so every boot of a new image counts from its first; with "-",
# so a failure leaves greenboot's own behaviour.
# Record: docs/build-records/2026-11-20-boot-cause-rollback-rule.md
TRIGGER_NOTE_EXEC = "ExecStop=-/" + UNAPPLIED_CHECK + " note"
TRIGGER_ARM_EXEC = "ExecStop=-/" + UNAPPLIED_CHECK + " arm"
# bootc #2402: since ostree 2026.3, systemd-gpt-auto-generator's boot.automount
# for the EFI partition sits in front of ostree's /boot; when it goes first at a
# shutdown, ostree cannot finalize and the staged update is dropped. Masked in
# /usr/lib (above the generator's late folder, and gone with an image rollback);
# nothing in a folder above it may override the mask. Remove both once a
# Fedora ostree finalizes without the /boot path (ostree #3690).
# Record: docs/build-records/2026-11-11-boot-automount-mask.md
BOOT_AUTOMOUNT = "usr/lib/systemd/system/boot.automount"
BOOT_AUTOMOUNT_OVERRIDES = ("etc/systemd/system.control/boot.automount", "etc/systemd/system/boot.automount",
                            "etc/systemd/system.attached/boot.automount",
                            "usr/local/lib/systemd/system/boot.automount")
# sshd off by default (ADR 0011; docs/build-records/2026-11-24-sshd-off-by-default.md):
# the image's preset comes before Fedora's, and nothing in the image enables it.
# Not a mask: the drill's systemd.wants=sshd.service must still start it.
SSHD_PRESET = "usr/lib/systemd/system-preset/10-rikuri-node.preset"
SSHD_PRESET_LINES = ["disable sshd.service", "disable sshd.socket"]
SSHD_UNITS = ("sshd.service", "sshd.socket")
PRESET_DIRS = ("etc/systemd/system-preset", "usr/lib/systemd/system-preset")
UNIT_DIRS = ("etc/systemd/system", "usr/lib/systemd/system")
ENABLE_DIR_SUFFIXES = (".wants", ".requires", ".upholds")
# Podman's containers range for UserNS=auto, kept at every boot
# (docs/build-records/2026-10-23-containers-subid.md).
SUBID_CHECK = "usr/libexec/rikuri/containers-subid"
SUBID_UNIT = "usr/lib/systemd/system/rikuri-containers-subid.service"
SUBID_WANTS = "usr/lib/systemd/system/sysinit.target.wants/rikuri-containers-subid.service"
# The unit as a closed world: systemd lets a later line replace a value, add a
# command or reset a list, so each key appears once, with this value (None: any),
# in its section, and nothing else does
# (docs/build-records/2026-10-24-subid-unit-checker-gaps.md).
SUBID_KEYS = {"[Unit]": {"Description": None, "DefaultDependencies": "no", "After": "local-fs.target",
                         "Before": "sysinit.target shutdown.target", "Conflicts": "shutdown.target"},
              "[Service]": {"Type": "oneshot", "RemainAfterExit": "yes", "ExecStart": "/" + SUBID_CHECK},
              "[Install]": {"WantedBy": "sysinit.target"}}
UNIT_KEY_LINE = re.compile(r"^([A-Za-z][A-Za-z0-9]*)=(.*)$")
# Each would override the unit on a node. systemd.unit(5), probed in systemd 259
# (docs/build-records/evidence/2026-10-24-subid-unit-checker-gaps/05-*): every unit
# folder an image can ship, a drop-in folder for the name and for each of its dash
# prefixes, and, outside /usr/lib (where the unit and Fedora's own every-service
# drop-ins live), the unit itself (a copy, or a link to /dev/null that masks it)
# and service.d.
SUBID_UNIT_DIRS = ("etc/systemd/system.control", "etc/systemd/system", "etc/systemd/system.attached",
                   "usr/local/lib/systemd/system", "usr/lib/systemd/system")


def unit_overrides(unit: str) -> tuple:
    """Every path an image could ship that would override `unit` on a node."""
    name = os.path.basename(unit)
    words = name[:-len(".service")].split("-")
    dropins = [name + ".d"] + ["-".join(words[:n]) + "-.service.d" for n in range(len(words) - 1, 0, -1)]
    paths = []
    for d in SUBID_UNIT_DIRS:
        paths += [d + "/" + x for x in dropins]
        if d != os.path.dirname(unit):
            paths += [d + "/" + name, d + "/service.d"]
    return tuple(paths)


SUBID_OVERRIDES = unit_overrides(SUBID_UNIT)
SUBID_TARGETS = ("../rikuri-containers-subid.service", "/" + SUBID_UNIT)
# greenboot's wanted check of it: logged at every boot, never a rollback, since
# no image can repair /etc (docs/build-records/2026-10-24-greenboot-subid-wanted.md).
SUBID_WANTED = "usr/lib/greenboot/check/wanted.d/50-rikuri-containers-subid"
# Why the node restarted (D22): one cause for each boot that ended, recorded at
# the next boot, and a mark at the end of each clean shutdown, after ostree's
# finalize and before /var is unmounted. A closed world like SUBID_KEYS.
# Record: docs/build-records/2026-11-19-boot-cause-record.md
BOOT_CAUSE_CHECK = "usr/libexec/rikuri/boot-cause"
BOOT_CAUSE_UNIT = "usr/lib/systemd/system/rikuri-boot-cause.service"
BOOT_CAUSE_WANTS = "usr/lib/systemd/system/sysinit.target.wants/rikuri-boot-cause.service"
BOOT_CAUSE_KEYS = {"[Unit]": {"Description": None, "DefaultDependencies": "no",
                              "RequiresMountsFor": "/var/lib/rikuri",
                              "After": "local-fs.target systemd-pstore.service",
                              "Before": "sysinit.target final.target ostree-finalize-staged.service",
                              "Conflicts": "final.target"},
                   "[Service]": {"Type": "oneshot", "RemainAfterExit": "yes",
                                 "ExecStart": "/" + BOOT_CAUSE_CHECK + " boot",
                                 "ExecStop": "/" + BOOT_CAUSE_CHECK + " shutdown"},
                   "[Install]": {"WantedBy": "sysinit.target"}}
BOOT_CAUSE_TARGETS = ("../rikuri-boot-cause.service", "/" + BOOT_CAUSE_UNIT)
BOOT_CAUSE_OVERRIDES = unit_overrides(BOOT_CAUSE_UNIT)
# greenboot's counter armed at the shutdown's end, after ostree's finalize, only
# for an update applied (D22, N1). A closed world like SUBID_KEYS; ordered on
# /boot's mount without requiring it (a Requires= could pull in the EFI
# partition's generated mount, bootc #2402).
# Record: docs/build-records/2026-11-20-boot-counter-armed-after-finalize.md
BOOT_COUNTER_UNIT = "usr/lib/systemd/system/rikuri-boot-counter.service"
BOOT_COUNTER_WANTS = "usr/lib/systemd/system/sysinit.target.wants/rikuri-boot-counter.service"
BOOT_COUNTER_KEYS = {"[Unit]": {"Description": None, "DefaultDependencies": "no",
                                "After": "local-fs.target boot.mount sysroot.mount",
                                "Before": "final.target ostree-finalize-staged.service",
                                "Conflicts": "final.target"},
                     "[Service]": {"Type": "oneshot", "RemainAfterExit": "yes", "PrivateMounts": "yes",
                                   "ExecStart": "/usr/bin/true",
                                   "ExecStop": "-/" + UNAPPLIED_CHECK + " arm"},
                     "[Install]": {"WantedBy": "sysinit.target"}}
BOOT_COUNTER_TARGETS = ("../rikuri-boot-counter.service", "/" + BOOT_COUNTER_UNIT)
BOOT_COUNTER_OVERRIDES = unit_overrides(BOOT_COUNTER_UNIT)
# grubenv's journal written home once greenboot's check has ended: GRUB ignores
# ext4's journal, so after a power cut within some 30 s of greenboot's write it
# would read grubenv as it was before it (D22, N1). An order on the check, never
# a dependency; a closed world like BOOT_COUNTER_KEYS.
# Record: docs/build-records/2026-11-21-grubenv-flush.md
GRUBENV_FLUSH = "usr/libexec/rikuri/grubenv-flush"
GRUBENV_FLUSH_UNIT = "usr/lib/systemd/system/rikuri-grubenv-flush.service"
GRUBENV_FLUSH_WANTS = "usr/lib/systemd/system/multi-user.target.wants/rikuri-grubenv-flush.service"
GRUBENV_FLUSH_KEYS = {"[Unit]": {"Description": None, "After": "greenboot-healthcheck.service"},
                      "[Service]": {"Type": "oneshot", "RemainAfterExit": "yes",
                                    "ExecStart": "/" + GRUBENV_FLUSH},
                      "[Install]": {"WantedBy": "multi-user.target"}}
GRUBENV_FLUSH_TARGETS = ("../rikuri-grubenv-flush.service", "/" + GRUBENV_FLUSH_UNIT)
GRUBENV_FLUSH_OVERRIDES = unit_overrides(GRUBENV_FLUSH_UNIT)
# shadow-utils 4.20 (Fedora 45) finds no subuid range for a name that is not a user, so
# Podman's `containers` range needs a user of that name: one locked system user, made by
# systemd-sysusers at boot, no password, shell or home of its own (probe f45-podman,
# docs/build-records/2026-11-03-fedora-45.md). Exactly this entry, never one in /etc.
CONTAINERS_USER = "usr/lib/sysusers.d/rikuri-containers.conf"
CONTAINERS_USER_LINES = ['u! containers - "Podman\'s range of container user IDs; no login" - -']
CONTAINERS_USER_OVERRIDES = ("etc/sysusers.d/rikuri-containers.conf", "run/sysusers.d/rikuri-containers.conf")
# The control plane on the node (stage 1 change 5c.1): its program, built in the image's first
# stage; its service and the claim screen, each a closed world like the subid unit; their user;
# the masks that keep any login off the claim screen's tty1 (and tty2); the firewalld policy that opens 80
# and 443 to the node; greenboot's required check of the API
# (docs/build-records/2026-11-06-5c1-control-plane-on-node.md).
CP_BIN = "usr/bin/rikuri-control-plane"
ELF64_LE = b"\x7fELF\x02\x01"
CP_UNIT = "usr/lib/systemd/system/rikuri-control-plane.service"
CP_WANTS = "usr/lib/systemd/system/multi-user.target.wants/rikuri-control-plane.service"
SCREEN_UNIT = "usr/lib/systemd/system/rikuri-claim-screen.service"
SCREEN_WANTS = "usr/lib/systemd/system/multi-user.target.wants/rikuri-claim-screen.service"
_HARDENING = {"NoNewPrivileges": "yes", "ProtectSystem": "strict", "ProtectHome": "yes", "PrivateTmp": "yes",
              "ProtectKernelTunables": "yes", "ProtectKernelModules": "yes", "ProtectKernelLogs": "yes",
              "ProtectControlGroups": "yes", "ProtectClock": "yes", "ProtectHostname": "yes",
              "ProtectProc": "invisible", "ProcSubset": "pid",
              "RestrictAddressFamilies": "AF_INET AF_INET6 AF_UNIX", "RestrictNamespaces": "yes",
              "RestrictRealtime": "yes", "RestrictSUIDSGID": "yes", "LockPersonality": "yes",
              "MemoryDenyWriteExecute": "yes", "SystemCallArchitectures": "native",
              "SystemCallFilter": "@system-service"}
_AS_ITS_USER = {"User": "rikuri-control", "Group": "rikuri-control",
                "StateDirectory": "rikuri/control-plane", "StateDirectoryMode": "0700", "UMask": "0077"}
CP_KEYS = {"[Unit]": {"Description": None, "After": "network.target"},
           "[Service]": {"Type": "exec", **_AS_ITS_USER, "ExecStart": "/" + CP_BIN,
                         "Environment": "RIKURI_LISTEN=0.0.0.0:443 RIKURI_HTTP_LISTEN=0.0.0.0:80 "
                                        "RIKURI_STATE_DIR=/var/lib/rikuri/control-plane",
                         "AmbientCapabilities": "CAP_NET_BIND_SERVICE",
                         # #232: above the listeners' cap of 256 connections (serve.rs).
                         "LimitNOFILE": "4096",
                         "CapabilityBoundingSet": "CAP_NET_BIND_SERVICE", "PrivateDevices": "yes",
                         **_HARDENING, "Restart": "on-failure", "RestartSec": "5"},
           "[Install]": {"WantedBy": "multi-user.target"}}
SCREEN_KEYS = {"[Unit]": {"Description": None, "After": "rikuri-control-plane.service systemd-user-sessions.service"},
               "[Service]": {"Type": "idle", **_AS_ITS_USER, "ExecStart": "/" + CP_BIN + " claim-screen",
                             "Environment": "RIKURI_STATE_DIR=/var/lib/rikuri/control-plane",
                             "StandardInput": "tty", "StandardOutput": "tty", "StandardError": "journal",
                             "TTYPath": "/dev/tty1", "TTYReset": "yes", "TTYVHangup": "yes",
                             "TTYVTDisallocate": "yes", "CapabilityBoundingSet": "", "IPAddressDeny": "any",
                             **_HARDENING, "Restart": "always", "RestartSec": "1"},
               "[Install]": {"WantedBy": "multi-user.target"}}
# The weekly smoke run (B1, docs/build-records/2026-12-08-node-smoke.md): the
# control plane's program probes its daemon as its user (to read the CA), with
# no state directory (so it writes nothing), no capability and loopback
# traffic only, started by an enabled weekly timer.
SMOKE_UNIT = "usr/lib/systemd/system/rikuri-smoke.service"
SMOKE_TIMER = "usr/lib/systemd/system/rikuri-smoke.timer"
SMOKE_TIMER_WANTS = "usr/lib/systemd/system/timers.target.wants/rikuri-smoke.timer"
SMOKE_KEYS = {"[Unit]": {"Description": None, "After": "rikuri-control-plane.service"},
              "[Service]": {"Type": "oneshot", "User": "rikuri-control", "Group": "rikuri-control",
                            "ExecStart": "/" + CP_BIN + " smoke",
                            "Environment": CP_KEYS["[Service]"]["Environment"],
                            "CapabilityBoundingSet": "", "PrivateDevices": "yes",
                            "IPAddressAllow": "localhost", "IPAddressDeny": "any", **_HARDENING}}
SMOKE_TIMER_KEYS = {"[Unit]": {"Description": None},
                    "[Timer]": {"OnCalendar": "weekly", "Persistent": "yes", "RandomizedDelaySec": "1h"},
                    "[Install]": {"WantedBy": "timers.target"}}
CP_USER = "usr/lib/sysusers.d/rikuri-control-plane.conf"
CP_USER_LINES = ['u! rikuri-control - "Rikuri Node control plane; no login" - -']
CP_USER_OVERRIDES = ("etc/sysusers.d/rikuri-control-plane.conf", "run/sysusers.d/rikuri-control-plane.conf")
# No login on the claim screen's console, tty1, the one the monitor shows by itself (owner
# directive 11, 2026-12-11), nor on tty2, where the screen used to be.
SCREEN_TTY_MASKS = tuple("usr/lib/systemd/system/%s@%s.service" % (unit, tty)
                         for tty in ("tty1", "tty2") for unit in ("getty", "autovt", "kmsconvt"))
FIREWALL_POLICY = "usr/lib/firewalld/policies/rikuri-node.xml"
FIREWALL_POLICY_LINES = [
    '<?xml version="1.0" encoding="utf-8"?>',
    '<policy target="CONTINUE" priority="-100">',
    "  <short>Rikuri Node</short>",
    "  <description>The control plane: the CA certificate and a redirect on 80, the API on 443; "
    "the node's name over mDNS on 5353.</description>",
    '  <ingress-zone name="ANY"/>',
    '  <egress-zone name="HOST"/>',
    '  <service name="http"/>',
    '  <service name="https"/>',
    '  <service name="mdns"/>',
    "</policy>"]
FIREWALL_POLICY_OVERRIDES = ("etc/firewalld/policies/rikuri-node.xml",)
# systemd-resolved answers LLMNR on 5355 by default; the node turns it off (owner, 2026-11-06).
NO_LLMNR = "usr/lib/systemd/resolved.conf.d/90-rikuri-no-llmnr.conf"
NO_LLMNR_LINES = ["[Resolve]", "LLMNR=no"]
NO_LLMNR_OVERRIDES = ("etc/systemd/resolved.conf.d/90-rikuri-no-llmnr.conf",
                      "run/systemd/resolved.conf.d/90-rikuri-no-llmnr.conf")
# mDNS on, in its own file: resolved answers the node's name on each link with
# that link's addresses (docs/build-records/2026-11-10-5c2-names-and-mdns.md).
MDNS = "usr/lib/systemd/resolved.conf.d/90-rikuri-mdns.conf"
MDNS_LINES = ["[Resolve]", "MulticastDNS=yes"]
MDNS_OVERRIDES = ("etc/systemd/resolved.conf.d/90-rikuri-mdns.conf",
                  "run/systemd/resolved.conf.d/90-rikuri-mdns.conf")
# The name until naming (5c.4) gives the node its own. In /etc, so an update's
# three-way merge keeps a name the node has since been given.
HOSTNAME = "etc/hostname"
HOSTNAME_LINES = ["rikurisetup"]
# 5c.4b-1: polkit lets the control plane's user, and only it, ask hostnamed to
# set the static name; the rule answers nothing for anyone or anything else
# (docs/build-records/2026-11-13-5c4b1-rename-engine.md).
HOSTNAME_RULE = "usr/share/polkit-1/rules.d/50-rikuri-hostname.rules"
HOSTNAME_RULE_LINES = [
    'polkit.addRule(function (action, subject) {',
    '    if (action.id == "org.freedesktop.hostname1.set-static-hostname" &&',
    '            subject.user == "rikuri-control") {',
    '        return polkit.Result.YES;',
    '    }',
    '});',
]
HOSTNAME_RULE_OVERRIDES = ("etc/polkit-1/rules.d/50-rikuri-hostname.rules",)
CP_REQUIRED = "usr/lib/greenboot/check/required.d/50-rikuri-control-plane"
# mDNS only on links with hardware behind them, the lessons register's PLAT-01
# (docs/build-records/2026-11-10-plat01-mdns-allow-list.md): the program, the
# unit run whenever resolved starts, the template udev starts for each new
# link, and the rule. Root with no capability; no network but D-Bus and the
# netlink resolvectl opens to find a link by name (verifier I-1, evidence
# 06-shipped-units.out: with AF_UNIX alone every call failed).
MDNS_LINKS = "usr/libexec/rikuri/mdns-links"
MDNS_LINKS_UNIT = "usr/lib/systemd/system/rikuri-mdns-links.service"
MDNS_LINKS_TEMPLATE = "usr/lib/systemd/system/rikuri-mdns-links@.service"
MDNS_LINKS_WANTS = "usr/lib/systemd/system/systemd-resolved.service.wants/rikuri-mdns-links.service"
_MDNS_LINKS_SERVICE = {"Type": "oneshot", "ExecStart": "/" + MDNS_LINKS, **_HARDENING,
                       "RestrictAddressFamilies": "AF_UNIX AF_NETLINK", "PrivateDevices": "yes",
                       "CapabilityBoundingSet": "", "IPAddressDeny": "any", "UMask": "0077"}
MDNS_LINKS_KEYS = {"[Unit]": {"Description": None, "After": "systemd-resolved.service"},
                   "[Service]": _MDNS_LINKS_SERVICE,
                   "[Install]": {"WantedBy": "systemd-resolved.service"}}
MDNS_LINKS_TEMPLATE_KEYS = {"[Unit]": {"Description": None, "After": "systemd-resolved.service"},
                            "[Service]": {**_MDNS_LINKS_SERVICE, "ExecStart": "/" + MDNS_LINKS + " %i"}}
MDNS_LINKS_RULE = "usr/lib/udev/rules.d/90-rikuri-mdns-links.rules"
MDNS_LINKS_RULE_LINES = ['ACTION=="add", SUBSYSTEM=="net", KERNEL!="lo", TAG+="systemd", '
                         'ENV{SYSTEMD_WANTS}+="rikuri-mdns-links@%k.service"']
# udev(7): a rule of the same name in /etc, /run or /usr/local/lib replaces it.
MDNS_LINKS_RULE_OVERRIDES = ("etc/udev/rules.d/90-rikuri-mdns-links.rules",
                             "run/udev/rules.d/90-rikuri-mdns-links.rules",
                             "usr/local/lib/udev/rules.d/90-rikuri-mdns-links.rules")
# One instance's own unit or drop-in, in any unit folder, overrides the template for that link.
MDNS_LINKS_INSTANCE = re.compile(r"^rikuri-mdns-links@[^/]+\.service(\.d)?$")
# The one form of a line read alike by greenboot and this check (the docstring).
PRINTABLE_LINE = re.compile(rb"^[\x20-\x7e]*$")
# Quadlet's rootful unit folders an image can ship (podman-systemd.unit(5); /run is not in one).
QUADLET_DIRS = ("etc/containers/systemd", "usr/share/containers/systemd")
QUADLET_KEY_LINE = re.compile(r"^\s*([A-Za-z]+)\s*=(.*)$")
QUADLET_HEALTH_KEYS = ("healthcmd", "healthstartupcmd")
QUADLET_ARG = re.compile(r"^[A-Za-z0-9_./:=,+@-]+$")
QUADLET_ARGS_UNSAFE = re.compile(r"""health|["'\\%$]""", re.IGNORECASE)
# The node's OS image is accepted only signed by the main or the spare key
# (ADR 0004, D6 and D7; docs/build-records/2026-10-25-signature-policy.md). The
# keys' SHA-256 are the owner's (that record, owner steps of 2026-10-28).
IMAGE_REPO = "ghcr.io/rikuripi/rikurinode"
POLICY = "etc/containers/policy.json"
SIGNING_KEYS = {"usr/share/rikuri/signing/rikuri-main.pub":
                "605548bfcc3a4d6f0a85b17ef7ccb8af20507ddbd22d1473b84a769d4a990c0d",
                "usr/share/rikuri/signing/rikuri-spare.pub":
                "49dc526a92bceec51a81fda2e99b17546d1f142f1d4ccc84e76c513424fc0ba8"}
# Fedora's own policy, plus the image's scope. Any other image keeps Fedora's default.
POLICY_EXPECTED = {
    "default": [{"type": "insecureAcceptAnything"}],
    "transports": {
        "docker": {IMAGE_REPO: [{"type": "sigstoreSigned", "keyPaths": ["/" + k for k in SIGNING_KEYS],
                                 "signedIdentity": {"type": "matchRepository"}}]},
        "docker-daemon": {"": [{"type": "insecureAcceptAnything"}]}}}
REGISTRIES_D = "etc/containers/registries.d"
REGISTRIES_D_FILE = REGISTRIES_D + "/rikuri.yaml"
REGISTRIES_D_LINES = ["docker:", "  " + IMAGE_REPO + ":", "    use-sigstore-attachments: true"]
# containers/image reads $HOME/.config/containers/policy.json instead of /etc's
# (evidence 04, case 10); bootc runs as root, whose home is /root, a link into var.
ROOT_HOMES = ("var/roothome", "root")
ROOT_HOME_LINKS = ("var/roothome", "/var/roothome")
KEY_LINE = re.compile(rb"^([A-Za-z_][A-Za-z0-9_]*)=(.*)$")
ATTEMPTS_VALUE = re.compile(rb"^[0-9]+$")
DISABLED_VALUE = re.compile(rb'^\((?:"[A-Za-z0-9_.-]+"(?: "[A-Za-z0-9_.-]+")*)?\)$')

# Where a secret must never be: the image is published, so anything in it is
# public. Only regular files up to this size are read; the forms refused are
# in the docstring.
SECRET_DIRS = ("etc", "root", "var", "usr/local", "opt", "tmp", "boot")
SECRET_MAX_BYTES = 1 << 20
PRIVATE_KEY = re.compile(rb"-----BEGIN [A-Z0-9 ]*PRIVATE KEY( BLOCK)?-----")
SSH_HOST_KEY = re.compile(r"^ssh_host_.*_key$")
TOR_HS_KEY_NAME = "hs_ed25519_secret_key"
TOR_SECRET_HEADER = b"== ed25519v1-secret"
AGE_SECRET_KEY = re.compile(rb"AGE-SECRET-KEY-1[A-Z0-9]+")
WIREGUARD_PRIVATE_KEY = re.compile(rb"(?m)^[ \t]*PrivateKey[ \t]*=[ \t]*\S")


def _lstat_in(root: str, rel: str):
    """(path, lstat) of <root>/<rel> if no component of rel is a link, else None."""
    path = root
    for part in rel.split("/"):
        path = os.path.join(path, part)
        try:
            st = os.lstat(path)
        except OSError:
            return None
        if stat.S_ISLNK(st.st_mode):
            return None
    return path, st


def _regular(root: str, rel: str):
    """The full path if <root>/<rel> is a regular file reached without links, else None."""
    hit = _lstat_in(root, rel)
    return hit[0] if hit and stat.S_ISREG(hit[1].st_mode) else None


def _dir(root: str, rel: str):
    """The full path if <root>/<rel> is a folder reached without links, else None."""
    hit = _lstat_in(root, rel)
    return hit[0] if hit and stat.S_ISDIR(hit[1].st_mode) else None


def _why_not_a_dir(root: str, rel: str) -> str:
    """Why _dir(root, rel) is None: absent, a link on the way, or not a folder."""
    path, done = root, []
    for part in rel.split("/"):
        path = os.path.join(path, part)
        done.append(part)
        try:
            st = os.lstat(path)
        except OSError:
            return "absent"
        if stat.S_ISLNK(st.st_mode):
            return "%s is a link to %s" % ("/".join(done), os.readlink(path))
    return "%s is not a folder" % rel


def _read_bytes(root: str, rel: str):
    path = _regular(root, rel)
    if path is None:
        return None
    with open(path, "rb") as f:
        return f.read()


def _read(root: str, rel: str):
    data = _read_bytes(root, rel)
    return None if data is None else data.decode("utf-8", errors="replace")


def check_os_release(root: str, release: str) -> list:
    text = _read(root, "usr/lib/os-release")
    if text is None:
        return ["usr/lib/os-release: missing, or not a regular file"]
    fields = {}
    for line in text.splitlines():
        m = re.match(r"^([A-Z_]+)=(.*)$", line.strip())
        if m:
            fields[m.group(1)] = m.group(2).strip().strip('"')
    found = []
    for key, want in (("ID", "fedora"), ("VARIANT_ID", "iot"), ("VERSION_ID", release)):
        if fields.get(key) != want:
            found.append("usr/lib/os-release: %s is %r, expected %r"
                         % (key, fields.get(key), want))
    return found


def parse_greenboot_conf(data: bytes):
    """(values, problems): the file read in the one form greenboot and this
    check read alike (the docstring); every other line is a problem."""
    values, problems = {}, []
    lines = data.split(b"\n")
    if lines and lines[-1] == b"":
        lines.pop()  # the final newline
    for n, line in enumerate(lines, 1):
        if not PRINTABLE_LINE.match(line):
            seen = []
            for b in line:
                if not 0x20 <= b <= 0x7e and b not in seen:
                    seen.append(b)
            problems.append("line %d: %s %s outside printable ASCII; greenboot's INI reader "
                            "does not read such a line as this check does"
                            % (n, "byte" if len(seen) == 1 else "bytes",
                               " ".join("0x%02x" % b for b in seen)))
            continue
        if line == b"" or line.startswith(b"#"):
            continue  # a blank line is empty; a comment starts in column 0
        text = line.decode("ascii")
        if text.startswith("["):
            problems.append("line %d: a [section] header moves the keys after it "
                            "out of greenboot's reach" % n)
            continue
        m = KEY_LINE.match(line)
        if not m:
            problems.append("line %d: not KEY=VALUE (%r); greenboot reads only an empty line, "
                            "a comment from column 0 and KEY=VALUE as this check does" % (n, text))
            continue
        key, value = m.group(1).decode("ascii"), m.group(2)
        if key not in GREENBOOT_EXPECTED:
            problems.append("line %d: unknown key %s" % (n, key))
            continue
        if key in values:
            problems.append("line %d: %s set twice" % (n, key))
            continue
        if key == "DISABLED_HEALTHCHECKS":
            if not DISABLED_VALUE.match(value):
                problems.append('line %d: DISABLED_HEALTHCHECKS is not exactly ("name" "name" ...) '
                                "or () (%r); greenboot would disable nothing, or not what this "
                                "check reads" % (n, value.decode("ascii")))
                continue
            values[key] = [s.strip('"') for s in value[1:-1].decode("ascii").split()]
        else:
            if not ATTEMPTS_VALUE.match(value):
                problems.append("line %d: GREENBOOT_MAX_BOOT_ATTEMPTS is not digits only (%r)"
                                % (n, value.decode("ascii")))
                continue
            values[key] = value.decode("ascii")
    return values, problems


def check_greenboot(root: str) -> list:
    found = []
    if _regular(root, GREENBOOT_BIN) is None:
        found.append("%s: missing (greenboot is not installed)" % GREENBOOT_BIN)
    data = _read_bytes(root, GREENBOOT_CONF)
    if data is None:
        return found + ["%s: missing, or not a regular file" % GREENBOOT_CONF]
    values, problems = parse_greenboot_conf(data)
    found += ["%s: %s" % (GREENBOOT_CONF, p) for p in problems]
    for key, want in GREENBOOT_EXPECTED.items():
        if key in values and values[key] != want:
            found.append("%s: %s is %r, expected %r" % (GREENBOOT_CONF, key, values[key], want))
        elif key not in values and not problems:
            found.append("%s: %s is not set" % (GREENBOOT_CONF, key))
    # greenboot only warns about a disabled name it cannot find: a typo would
    # leave the check running. Each name must be a check the image has.
    for name in values.get("DISABLED_HEALTHCHECKS") or []:
        if not any(_regular(root, d + "/" + name) for d in CHECK_DIRS):
            found.append("%s: disabled check %r is in none of %s"
                         % (GREENBOOT_CONF, name, ", ".join(CHECK_DIRS)))
    return found


def check_unapplied_update(root: str) -> list:
    found = []
    path = _regular(root, UNAPPLIED_CHECK)
    if path is None:
        found.append("%s: missing, or not a regular file (an update never applied would roll "
                     "the node back, greenboot-rs #219)" % UNAPPLIED_CHECK)
    elif not os.lstat(path).st_mode & 0o111:
        found.append("%s: not executable" % UNAPPLIED_CHECK)
    text = _read(root, UNAPPLIED_DROPIN)
    if text is None:
        return found + ["%s: missing, or not a regular file" % UNAPPLIED_DROPIN]
    section, runs = None, False
    for line in text.splitlines():
        line = line.strip()
        if line.startswith("[") and line.endswith("]"):
            section = line
        elif section == "[Service]" and line == UNAPPLIED_EXEC:
            runs = True
    if not runs:
        found.append("%s: does not run the check as greenboot's pre-step (expected the line %r "
                     "under [Service])" % (UNAPPLIED_DROPIN, UNAPPLIED_EXEC))
    return found


def check_trigger_at_shutdown(root: str) -> list:
    text = _read(root, TRIGGER_DROPIN)
    if text is None:
        return ["%s: missing, or not a regular file (on a layout without a /boot partition a broken "
                "update would never roll back, greenboot-rs #218)" % TRIGGER_DROPIN]
    section, seen, notes, arms = None, set(), False, False
    for line in text.splitlines():
        line = line.strip()
        if line.startswith("[") and line.endswith("]"):
            section = line
        elif section == "[Unit]" and line in TRIGGER_LINES:
            seen.add(line)
        elif section == "[Service]" and line == TRIGGER_NOTE_EXEC:
            notes = True
        elif line.split("#")[0].strip() == TRIGGER_ARM_EXEC:
            arms = True
    found = []
    missing = [line for line in TRIGGER_LINES if line not in seen]
    if missing:
        found.append("%s: does not order greenboot's rollback trigger against shutdown (missing under "
                     "[Unit]: %s)" % (TRIGGER_DROPIN, ", ".join(missing)))
    if not notes:
        found.append("%s: does not note the staged update after the trigger (expected the line %r under "
                     "[Service]; a new image that never reaches its checks would never roll back)"
                     % (TRIGGER_DROPIN, TRIGGER_NOTE_EXEC))
    if arms:
        found.append("%s: arms the boot counter before ostree's finalize (%r): an update never applied would "
                     "count the image the node keeps (N1); %s arms it after finalize"
                     % (TRIGGER_DROPIN, TRIGGER_ARM_EXEC, BOOT_COUNTER_UNIT))
    return found


def subid_unit_problems(data: bytes) -> list:
    """Why the unit is not exactly SUBID_KEYS, in the one line form read alike by
    systemd and this check; [] when it is."""
    return unit_problems(data, SUBID_KEYS, "does not run the check once, before sysinit.target, and stay active")


def unit_problems(data: bytes, expected: dict, purpose: str) -> list:
    """Why a unit is not exactly `expected` ({section: {key: value or None}}),
    in the one line form read alike by systemd and this check; [] when it is.
    `purpose` says what a unit missing a key fails to do."""
    problems, sections, seen, section = [], set(), set(), None
    for n, raw in enumerate(data.split(b"\n"), 1):
        if not PRINTABLE_LINE.match(raw):
            problems.append("line %d: outside printable ASCII" % n)
            continue
        line = raw.decode("ascii")
        if line == "" or line[0] in "#;":
            continue
        if line.endswith("\\"):
            problems.append("line %d: a continuation line" % n)
            continue
        if line in expected:
            if line in sections:
                problems.append("line %d: %s a second time" % (n, line))
            sections.add(line)
            section = line
            continue
        m = UNIT_KEY_LINE.match(line)
        if not m:
            problems.append("line %d: not a section, a comment in column 0, or KEY=VALUE (%r)" % (n, line))
            continue
        key, value = m.groups()
        keys = expected.get(section, {})
        if key not in keys:
            problems.append("line %d: %s= does not belong in %s" % (n, key, section or "no section"))
        elif (section, key) in seen:
            problems.append("line %d: %s= a second time; systemd would replace, add to or reset it" % (n, key))
        elif keys[key] is not None and value != keys[key]:
            problems.append("line %d: %s=%s, expected %s=%s" % (n, key, value, key, keys[key]))
        elif keys[key] is None and not value:
            problems.append("line %d: %s= is empty" % (n, key))
        seen.add((section, key))
    missing = ["%s=%s under %s" % (key, value or "...", section) for section, keys in expected.items()
               for key, value in keys.items() if (section, key) not in seen]
    if missing:
        problems.append("%s (missing: %s)" % (purpose, "; ".join(missing)))
    return problems


def _override_problem(root: str, rel: str, effect="overrides the unit on every node"):
    """Why <root>/<rel> would override the unit, or None when nothing is there.
    A link on the way is a finding itself: on a node it may lead to a folder
    the checker's machine does not have (lexists alone would follow it here)."""
    path, parts = root, rel.split("/")
    for n, part in enumerate(parts, 1):
        path = os.path.join(path, part)
        if not os.path.lexists(path):
            return None
        if n < len(parts) and os.path.islink(path):
            return "reached through a link at %s; the image must not ship it" % "/".join(parts[:n])
    return effect + "; the image must not ship it"


def check_containers_subid(root: str) -> list:
    found = []
    path = _regular(root, SUBID_CHECK)
    if path is None:
        found.append("%s: missing, or not a regular file (containers with UserNS=auto would not "
                     "start)" % SUBID_CHECK)
    elif not os.lstat(path).st_mode & 0o111:
        found.append("%s: not executable" % SUBID_CHECK)
    data = _read_bytes(root, SUBID_UNIT)
    if data is None:
        found.append("%s: missing, or not a regular file" % SUBID_UNIT)
    else:
        found += ["%s: %s" % (SUBID_UNIT, p) for p in subid_unit_problems(data)]
    for rel in SUBID_OVERRIDES:
        problem = _override_problem(root, rel)
        if problem:
            found.append("%s: %s" % (rel, problem))
    wants = os.path.join(root, SUBID_WANTS)
    hit = _lstat_in(root, os.path.dirname(SUBID_WANTS))
    if hit is None or not os.path.islink(wants):
        found.append("%s: not a link, so the unit is not enabled" % SUBID_WANTS)
    elif os.readlink(wants) not in SUBID_TARGETS:
        found.append("%s: points to %s, not to the unit" % (SUBID_WANTS, os.readlink(wants)))
    return found


def check_boot_cause(root: str) -> list:
    found = []
    path = _regular(root, BOOT_CAUSE_CHECK)
    if path is None:
        found.append("%s: missing, or not a regular file (no boot's cause would be recorded)" % BOOT_CAUSE_CHECK)
    elif not os.lstat(path).st_mode & 0o111:
        found.append("%s: not executable" % BOOT_CAUSE_CHECK)
    data = _read_bytes(root, BOOT_CAUSE_UNIT)
    if data is None:
        found.append("%s: missing, or not a regular file" % BOOT_CAUSE_UNIT)
    else:
        found += ["%s: %s" % (BOOT_CAUSE_UNIT, p) for p in unit_problems(
            data, BOOT_CAUSE_KEYS, "does not record each boot's cause before sysinit.target and mark each clean "
                                   "shutdown after ostree's finalize")]
    for rel in BOOT_CAUSE_OVERRIDES:
        problem = _override_problem(root, rel)
        if problem:
            found.append("%s: %s" % (rel, problem))
    wants = os.path.join(root, BOOT_CAUSE_WANTS)
    hit = _lstat_in(root, os.path.dirname(BOOT_CAUSE_WANTS))
    if hit is None or not os.path.islink(wants):
        found.append("%s: not a link, so the unit is not enabled" % BOOT_CAUSE_WANTS)
    elif os.readlink(wants) not in BOOT_CAUSE_TARGETS:
        found.append("%s: points to %s, not to the unit" % (BOOT_CAUSE_WANTS, os.readlink(wants)))
    return found


def check_boot_counter(root: str) -> list:
    data = _read_bytes(root, BOOT_COUNTER_UNIT)
    if data is None:
        found = ["%s: missing, or not a regular file (a new image would be counted only from its first "
                 "failed check)" % BOOT_COUNTER_UNIT]
    else:
        found = ["%s: %s" % (BOOT_COUNTER_UNIT, p) for p in unit_problems(
            data, BOOT_COUNTER_KEYS, "does not arm the boot counter after ostree's finalize, only for an update "
                                     "applied")]
    for rel in BOOT_COUNTER_OVERRIDES:
        problem = _override_problem(root, rel)
        if problem:
            found.append("%s: %s" % (rel, problem))
    wants = os.path.join(root, BOOT_COUNTER_WANTS)
    hit = _lstat_in(root, os.path.dirname(BOOT_COUNTER_WANTS))
    if hit is None or not os.path.islink(wants):
        found.append("%s: not a link, so the unit is not enabled" % BOOT_COUNTER_WANTS)
    elif os.readlink(wants) not in BOOT_COUNTER_TARGETS:
        found.append("%s: points to %s, not to the unit" % (BOOT_COUNTER_WANTS, os.readlink(wants)))
    return found


def check_grubenv_flush(root: str) -> list:
    found = []
    path = _regular(root, GRUBENV_FLUSH)
    if path is None:
        found.append("%s: missing, or not a regular file (GRUB could read an old grubenv after a power cut)"
                     % GRUBENV_FLUSH)
    elif not os.lstat(path).st_mode & 0o111:
        found.append("%s: not executable" % GRUBENV_FLUSH)
    data = _read_bytes(root, GRUBENV_FLUSH_UNIT)
    if data is None:
        found.append("%s: missing, or not a regular file" % GRUBENV_FLUSH_UNIT)
    else:
        found += ["%s: %s" % (GRUBENV_FLUSH_UNIT, p) for p in unit_problems(
            data, GRUBENV_FLUSH_KEYS, "does not write grubenv's journal home once greenboot's check has ended")]
    for rel in GRUBENV_FLUSH_OVERRIDES:
        problem = _override_problem(root, rel)
        if problem:
            found.append("%s: %s" % (rel, problem))
    wants = os.path.join(root, GRUBENV_FLUSH_WANTS)
    hit = _lstat_in(root, os.path.dirname(GRUBENV_FLUSH_WANTS))
    if hit is None or not os.path.islink(wants):
        found.append("%s: not a link, so the unit is not enabled" % GRUBENV_FLUSH_WANTS)
    elif os.readlink(wants) not in GRUBENV_FLUSH_TARGETS:
        found.append("%s: points to %s, not to the unit" % (GRUBENV_FLUSH_WANTS, os.readlink(wants)))
    return found


def check_containers_user(root: str) -> list:
    data = _read_bytes(root, CONTAINERS_USER)
    if data is None:
        return ["%s: missing, or not a regular file (no UserNS=auto container would start on "
                "Fedora 45)" % CONTAINERS_USER]
    found = []
    lines = [line for line in data.decode("utf-8", "replace").splitlines()
             if line.strip() and not line.startswith("#")]
    if lines != CONTAINERS_USER_LINES:
        found.append("%s: not exactly %r (comments in column 0 and blank lines aside)"
                     % (CONTAINERS_USER, CONTAINERS_USER_LINES))
    for rel in CONTAINERS_USER_OVERRIDES:
        problem = _override_problem(root, rel, "overrides the user's entry on every node")
        if problem:
            found.append("%s: %s" % (rel, problem))
    return found


def secret_forms(rel: str, data: bytes) -> list:
    """Why a file's contents may not be in a public image, if they may not."""
    found = []
    if PRIVATE_KEY.search(data):
        found.append("%s: holds a private key (the image is public)" % rel)
    if AGE_SECRET_KEY.search(data):
        found.append("%s: holds an age secret key" % rel)
    if data.startswith(TOR_SECRET_HEADER):
        found.append("%s: a Tor ed25519 secret key (by its header)" % rel)
    if rel.startswith("etc/wireguard/") and WIREGUARD_PRIVATE_KEY.search(data):
        found.append("%s: holds a WireGuard private key" % rel)
    return found


def check_no_private_keys(root: str, note=lambda line: None) -> list:
    """Findings; `note` gets one line per tree: what was read, or why it was skipped."""
    found = []
    for top in SECRET_DIRS:
        base = _dir(root, top)
        if base is None:
            why = _why_not_a_dir(root, top)
            note("scan %s: skipped (%s)" % (top, why))
            if top == "etc":
                found.append("etc: skipped (%s); the key scan is vacuous" % why)
            continue
        read = over = 0
        for dirpath, dirnames, filenames in os.walk(base):
            dirnames[:] = sorted(d for d in dirnames
                                 if not os.path.islink(os.path.join(dirpath, d)))
            for name in sorted(filenames):
                path = os.path.join(dirpath, name)
                rel = os.path.relpath(path, root)
                try:
                    st = os.lstat(path)
                except OSError:
                    continue
                if not stat.S_ISREG(st.st_mode):
                    continue
                if rel.startswith("etc/ssh/") and SSH_HOST_KEY.match(name):
                    found.append("%s: an SSH host key in the image (every node would share it)"
                                 % rel)
                    continue
                if name == TOR_HS_KEY_NAME:
                    found.append("%s: a Tor onion service's secret key (by its name)" % rel)
                    continue
                if st.st_size > SECRET_MAX_BYTES:
                    over += 1
                    continue
                try:
                    with open(path, "rb") as f:
                        data = f.read()
                except OSError as e:
                    found.append("%s: cannot be read (%s)" % (rel, e.strerror))
                    continue
                read += 1
                found += secret_forms(rel, data)
        note("scan %s: %d file(s) read%s" % (top, read, ", %d over the size cap (%d bytes) not read"
                                              % (over, SECRET_MAX_BYTES) if over else ""))
        if top == "etc" and read == 0:
            found.append("etc: no regular file was read; the key scan is vacuous")
    return found


def check_subid_wanted(root: str) -> list:
    found = []
    path = _regular(root, SUBID_WANTED)
    if path is None:
        found.append("%s: missing, or not a regular file (a failed containers range would pass "
                     "greenboot in silence)" % SUBID_WANTED)
    elif not os.lstat(path).st_mode & 0o111:
        found.append("%s: not executable" % SUBID_WANTED)
    name = os.path.basename(SUBID_WANTED)
    for d in CHECK_DIRS:
        rel = d + "/" + name
        # lexists, not _lstat_in: greenboot follows a link, so a link there is a required check too.
        if d.endswith("/required.d") and os.path.lexists(os.path.join(root, rel)):
            found.append("%s: a required check; a failure would roll the node back, and no image "
                         "can repair /etc" % rel)
    return found


def _executable_problem(root: str, rel: str, why: str):
    path = _regular(root, rel)
    if path is None:
        return "%s: missing, or not a regular file (%s)" % (rel, why)
    if not os.lstat(path).st_mode & 0o111:
        return "%s: not executable" % rel
    return None


def _enabled_problem(root: str, wants: str, unit: str):
    full = os.path.join(root, wants)
    if _lstat_in(root, os.path.dirname(wants)) is None or not os.path.islink(full):
        return "%s: not a link, so the unit is not enabled" % wants
    target = os.readlink(full)
    if target not in ("../" + os.path.basename(unit), "/" + unit):
        return "%s: points to %s, not to the unit" % (wants, target)
    return None


def _unit_found(root: str, unit: str, keys: dict, purpose: str) -> list:
    data = _read_bytes(root, unit)
    if data is None:
        found = ["%s: missing, or not a regular file" % unit]
    else:
        found = ["%s: %s" % (unit, p) for p in unit_problems(data, keys, purpose)]
    for rel in unit_overrides(unit):
        problem = _override_problem(root, rel)
        if problem:
            found.append("%s: %s" % (rel, problem))
    return found


def _exact_lines(root: str, rel: str, expected: list, comment, why: str) -> list:
    data = _read_bytes(root, rel)
    if data is None:
        return ["%s: missing, or not a regular file (%s)" % (rel, why)]
    lines = [line for line in data.decode("utf-8", "replace").splitlines() if line.strip() and not comment(line)]
    if lines != expected:
        return ["%s: not exactly %r (comments and blank lines aside)" % (rel, expected)]
    return []


def check_mdns_links(root: str) -> list:
    found = []
    problem = _executable_problem(root, MDNS_LINKS, "nothing would keep mDNS off the container bridges")
    if problem:
        found.append(problem)
    found += _unit_found(root, MDNS_LINKS_UNIT, MDNS_LINKS_KEYS,
                         "is not the allow-list's run whenever resolved starts, as root with no capability")
    found += _unit_found(root, MDNS_LINKS_TEMPLATE, MDNS_LINKS_TEMPLATE_KEYS,
                         "is not the allow-list's run for one link, as root with no capability")
    problem = _enabled_problem(root, MDNS_LINKS_WANTS, MDNS_LINKS_UNIT)
    if problem:
        found.append(problem)
    for d in SUBID_UNIT_DIRS:
        if _lstat_in(root, d) is None or not os.path.isdir(os.path.join(root, d)):
            continue
        for name in sorted(os.listdir(os.path.join(root, d))):
            if MDNS_LINKS_INSTANCE.match(name):
                found.append("%s/%s: overrides the template for one link; the image must not ship it" % (d, name))
    found += _exact_lines(root, MDNS_LINKS_RULE, MDNS_LINKS_RULE_LINES, lambda line: line.startswith("#"),
                          "no new link would have mDNS turned off")
    for rel in MDNS_LINKS_RULE_OVERRIDES:
        problem = _override_problem(root, rel, "overrides the rule on every node")
        if problem:
            found.append("%s: %s" % (rel, problem))
    return found


def check_control_plane(root: str) -> list:
    found = []
    problem = _executable_problem(root, CP_BIN, "the image's build stage did not install it")
    if problem is None:
        with open(os.path.join(root, CP_BIN), "rb") as f:
            if not f.read(len(ELF64_LE)) == ELF64_LE:
                problem = "%s: not a 64-bit ELF program" % CP_BIN
    if problem:
        found.append(problem)
    found += _unit_found(root, CP_UNIT, CP_KEYS, "is not the control plane as its own user, with one capability")
    found += _unit_found(root, SCREEN_UNIT, SCREEN_KEYS, "is not the claim screen on tty1, as the control "
                                                         "plane's user, with no capability and no traffic")
    found += _unit_found(root, SMOKE_UNIT, SMOKE_KEYS, "is not the smoke run as the control plane's user, "
                                                       "writing nothing, with no capability and loopback only")
    found += _unit_found(root, SMOKE_TIMER, SMOKE_TIMER_KEYS, "does not start the smoke run every week")
    for wants, unit in ((CP_WANTS, CP_UNIT), (SCREEN_WANTS, SCREEN_UNIT), (SMOKE_TIMER_WANTS, SMOKE_TIMER)):
        problem = _enabled_problem(root, wants, unit)
        if problem:
            found.append(problem)
    for rel in SCREEN_TTY_MASKS:
        full = os.path.join(root, rel)
        if (_lstat_in(root, os.path.dirname(rel)) is None or not os.path.islink(full)
                or os.readlink(full) != "/dev/null"):
            found.append("%s: not masked (a link to /dev/null): a login there would hang up the claim "
                         "screen" % rel)
    found += _exact_lines(root, CP_USER, CP_USER_LINES, lambda line: line.startswith("#"),
                          "the control plane would have no user to run as")
    for rel in CP_USER_OVERRIDES:
        problem = _override_problem(root, rel, "overrides the user's entry on every node")
        if problem:
            found.append("%s: %s" % (rel, problem))
    found += _exact_lines(root, FIREWALL_POLICY, FIREWALL_POLICY_LINES,
                          lambda line: line.startswith("<!--") and line.endswith("-->"),
                          "the firewall would keep 80 and 443 closed")
    for rel in FIREWALL_POLICY_OVERRIDES:
        problem = _override_problem(root, rel, "overrides the policy on every node")
        if problem:
            found.append("%s: %s" % (rel, problem))
    found += _exact_lines(root, NO_LLMNR, NO_LLMNR_LINES, lambda line: line.startswith("#"),
                          "systemd-resolved would answer LLMNR on 5355")
    for rel in NO_LLMNR_OVERRIDES:
        problem = _override_problem(root, rel, "overrides turning LLMNR off on every node")
        if problem:
            found.append("%s: %s" % (rel, problem))
    found += _exact_lines(root, MDNS, MDNS_LINES, lambda line: line.startswith("#"),
                          "nothing would answer rikurisetup.local on the LAN")
    for rel in MDNS_OVERRIDES:
        problem = _override_problem(root, rel, "overrides turning mDNS on on every node")
        if problem:
            found.append("%s: %s" % (rel, problem))
    found += _exact_lines(root, HOSTNAME, HOSTNAME_LINES, lambda line: line.startswith("#"),
                          "mDNS would answer another name than the certificate's rikurisetup.local")
    found += _exact_lines(root, HOSTNAME_RULE, HOSTNAME_RULE_LINES, lambda line: line.startswith("//"),
                          "the control plane could not rename the node, or another could")
    for rel in HOSTNAME_RULE_OVERRIDES:
        problem = _override_problem(root, rel, "overrides the rename's rule on every node")
        if problem:
            found.append("%s: %s" % (rel, problem))
    problem = _executable_problem(root, CP_REQUIRED, "a broken control plane would pass greenboot")
    if problem:
        found.append(problem)
    return found


def _exec_form(value: str) -> bool:
    if not all(" " <= c <= "~" for c in value) or "\\" in value:
        # A JSON escape could hide any character in an item; % and $ cannot pass QUADLET_ARG.
        return False
    try:
        argv = json.loads(value)
    except ValueError:
        return False
    # Two items or more: Podman runs a one-item array through the shell (probe hr01).
    return (isinstance(argv, list) and len(argv) > 1
            and all(isinstance(a, str) and QUADLET_ARG.match(a) for a in argv) and argv[0].startswith("/"))


def quadlet_health_problems(data: bytes) -> list:
    """Each line of a file in Quadlet's folders that would let Podman run a health
    command through a shell, or that this one-line reading cannot vouch for."""
    problems = []
    for n, line in enumerate(data.split(b"\n"), 1):
        if not PRINTABLE_LINE.match(line):
            problems.append("line %d: outside printable ASCII; Quadlet trims some such bytes as "
                            "spaces, which this check does not" % n)
        text = line.decode("utf-8", errors="replace")
        if text.rstrip().endswith("\\"):
            problems.append("line %d: a continuation line; Quadlet joins it to the next, and this "
                            "check reads one line at a time" % n)
            continue
        m = QUADLET_KEY_LINE.match(text)
        if not m:
            continue
        key, value = m.group(1), m.group(2)
        if key.lower() in QUADLET_HEALTH_KEYS and not _exec_form(value):
            problems.append("line %d: %s= is not the exec form (a JSON array whose first item is an "
                            "absolute path); Podman would run it through /bin/sh -c, which a "
                            "shell-less image lacks" % (n, key))
        elif key.lower() == "podmanargs" and QUADLET_ARGS_UNSAFE.search(value):
            problems.append("line %d: PodmanArgs= sets a health option, or holds a character Quadlet "
                            "unescapes or systemd expands; set health with HealthCmd= or "
                            "HealthStartupCmd= in the exec form" % n)
    return problems


def check_quadlet_health(root: str) -> list:
    found = []
    for d in QUADLET_DIRS:
        path, parts = root, d.split("/")
        for k, part in enumerate(parts, 1):
            path = os.path.join(path, part)
            if not os.path.lexists(path):
                break
            if os.path.islink(path):
                found.append("%s: a link; Quadlet follows it, and the image must not ship one in its unit "
                             "folders" % d if k == len(parts) else
                             "%s: reached through a link at %s" % (d, "/".join(parts[:k])))
                break
        else:
            if not os.path.isdir(path):
                found.append("%s: not a folder" % d)
                continue
            for top, dirs, files in os.walk(path):
                for name in sorted(dirs + files):
                    full = os.path.join(top, name)
                    rel = os.path.relpath(full, root).replace(os.sep, "/")
                    st = os.lstat(full)
                    if stat.S_ISLNK(st.st_mode):
                        found.append("%s: a link; Quadlet follows it, and the image must not ship one in "
                                     "its unit folders" % rel)
                    elif stat.S_ISREG(st.st_mode):
                        with open(full, "rb") as f:
                            found += ["%s: %s" % (rel, p) for p in quadlet_health_problems(f.read())]
                    elif not stat.S_ISDIR(st.st_mode):
                        found.append("%s: not a regular file" % rel)
    return found


def _unique_keys(pairs):
    keys = [k for k, _ in pairs]
    twice = sorted({k for k in keys if keys.count(k) > 1})
    if twice:
        raise ValueError("%s twice" % ", ".join(twice))
    return dict(pairs)


def policy_problems(data: bytes) -> list:
    """Why policy.json is not POLICY_EXPECTED; [] when it is. A byte outside ASCII
    fails the decode; JSON's other whitespace (tab, CR) Go and Python read alike."""
    try:
        policy = json.loads(data.decode("ascii"), object_pairs_hook=_unique_keys)
    except ValueError as e:
        return ["not JSON, or a key twice (%s)" % e]
    if policy != POLICY_EXPECTED:
        return ["not the signature policy the node relies on (only images of %s signed by %s, any other "
                "image as Fedora has it); a node would accept an OS image this project did not sign, or "
                "refuse its own" % (IMAGE_REPO, " or ".join(os.path.basename(k) for k in SIGNING_KEYS))]
    return []


def registries_d_problems(data: bytes) -> list:
    """Why the registries.d file is not exactly REGISTRIES_D_LINES; [] when it is."""
    problems, kept = [], []
    lines = data.split(b"\n")
    if lines and lines[-1] == b"":
        lines.pop()
    for n, line in enumerate(lines, 1):
        if not PRINTABLE_LINE.match(line):
            problems.append("line %d: outside printable ASCII (a tab included)" % n)
        elif line and not line.startswith(b"#"):
            kept.append(line.decode("ascii"))
    if not problems and kept != REGISTRIES_D_LINES:
        problems.append("not exactly %r (comments in column 0 and blank lines aside); containers/image "
                        "would not look for the image's signature, and the node would refuse every "
                        "update" % "\n".join(REGISTRIES_D_LINES))
    return problems


def check_signature_policy(root: str) -> list:
    found = []
    for rel, check in ((POLICY, policy_problems), (REGISTRIES_D_FILE, registries_d_problems)):
        data = _read_bytes(root, rel)
        if data is None:
            found.append("%s: missing, or not a regular file (a node would accept any OS image)" % rel)
        else:
            found += ["%s: %s" % (rel, p) for p in check(data)]
    folder = _dir(root, REGISTRIES_D)
    for name in sorted(os.listdir(folder)) if folder else []:
        rel = REGISTRIES_D + "/" + name
        if rel == REGISTRIES_D_FILE:
            continue
        st = os.lstat(os.path.join(folder, name))
        if stat.S_ISLNK(st.st_mode):
            found.append("%s: a link; containers/image follows it, and the image must not ship one" % rel)
        elif stat.S_ISREG(st.st_mode):
            with open(os.path.join(folder, name), "rb") as f:
                if b"rikuripi" in f.read():
                    found.append("%s: names ghcr.io/rikuripi; only %s may, and containers/image fails "
                                 "every pull of a scope two files configure" % (rel, REGISTRIES_D_FILE))
    for rel, want in SIGNING_KEYS.items():
        data = _read_bytes(root, rel)
        if data is None:
            found.append("%s: missing, or not a regular file (the policy's key; the node would refuse "
                         "every update)" % rel)
        elif hashlib.sha256(data).hexdigest() != want:
            found.append("%s: not the key the policy trusts (sha256 %s, expected %s)"
                         % (rel, hashlib.sha256(data).hexdigest(), want))
    for home in ROOT_HOMES:
        if os.path.islink(os.path.join(root, home)):
            target = os.readlink(os.path.join(root, home))
            if target not in ROOT_HOME_LINKS:
                found.append("%s: a link to %s; root's containers config there would replace /etc's, "
                             "unseen by this check" % (home, target))
            continue
        rel = home + "/.config/containers"
        problem = _override_problem(root, rel, "replaces /etc/containers' policy and registries.d for root, "
                                    "who runs bootc")
        if problem:
            found.append("%s: %s" % (rel, problem))
    return found


def preset_decisions(files: list, units) -> dict:
    """{unit: (verb, rel)}: the first preset line that matches each unit, as
    systemd reads them. files is [(rel, text)] in the order of the files'
    names; a line is "enable|disable|ignore <glob> ...", comments (# or ;)
    and blank lines aside."""
    decided = {}
    for rel, text in files:
        for line in text.splitlines():
            words = line.split()
            if len(words) < 2 or words[0] not in ("enable", "disable", "ignore"):
                continue
            for unit in units:
                if unit not in decided and fnmatch.fnmatchcase(unit, words[1]):
                    decided[unit] = (words[0], rel)
    return decided


def check_sshd_off(root: str) -> list:
    found = _exact_lines(root, SSHD_PRESET, SSHD_PRESET_LINES, lambda line: line.lstrip().startswith(("#", ";")),
                         "it keeps sshd off by default, ADR 0011")
    by_name = {}
    for folder in reversed(PRESET_DIRS):    # a file in etc replaces one of the same name in usr/lib
        base = _dir(root, folder)
        for name in sorted(os.listdir(base)) if base else []:
            if name.endswith(".preset"):
                by_name[name] = folder + "/" + name
    files = []
    for name in sorted(by_name):
        data = _read_bytes(root, by_name[name])
        if data is None:
            found.append("%s: a link, or not a regular file: systemd would read it, this check cannot" % by_name[name])
            continue
        files.append((by_name[name], data.decode("utf-8", "replace")))
    decided = preset_decisions(files, SSHD_UNITS)
    for unit in SSHD_UNITS:
        if decided.get(unit) != ("disable", SSHD_PRESET):
            verb, rel = decided.get(unit, ("no line", "any preset"))
            found.append("%s: the first preset for it is %s, in %s, not %s's disable: a node would start sshd "
                         "after its first boot" % (unit, verb, rel, SSHD_PRESET))
    for folder in UNIT_DIRS:
        base = _dir(root, folder)
        for name in sorted(os.listdir(base)) if base else []:
            if not name.endswith(ENABLE_DIR_SUFFIXES):
                continue
            sub = folder + "/" + name
            if _dir(root, sub) is None:
                continue
            for unit in SSHD_UNITS:
                if os.path.lexists(os.path.join(root, sub, unit)):
                    found.append("%s/%s: enables sshd on every node" % (sub, unit))
    return found


def check_boot_automount(root: str) -> list:
    found = []
    full = os.path.join(root, BOOT_AUTOMOUNT)
    if (_lstat_in(root, os.path.dirname(BOOT_AUTOMOUNT)) is None or not os.path.islink(full)
            or os.readlink(full) != "/dev/null"):
        found.append("%s: not masked (a link to /dev/null): the EFI partition's automount on /boot can "
                     "drop a staged update at shutdown (bootc #2402)" % BOOT_AUTOMOUNT)
    # As every read here: a link on the way ends it (in the image, usr/local is a
    # link into var, which is the node's own state). A generator the image ships
    # could still write an earlier boot.automount; the drill checks the running node.
    for rel in BOOT_AUTOMOUNT_OVERRIDES:
        if (_lstat_in(root, os.path.dirname(rel)) is not None
                and os.path.lexists(os.path.join(root, rel))):
            found.append("%s: would override the image's mask of boot.automount" % rel)
    return found


# The update drill (owner directive 4, 2026-12-11, option A): its program; its
# unit, root on tty1, a closed world with no [Install] and no link in any
# .wants/.requires/.upholds folder, so nothing starts it but the claim screen's
# DRILL; and the polkit rule that lets only the control plane's user start only
# that unit (docs/build-records/2026-12-18-n150-update-drill-menu.md).
DRILL = "usr/libexec/rikuri/update-drill"
DRILL_UNIT = "usr/lib/systemd/system/rikuri-update-drill.service"
DRILL_KEYS = {"[Unit]": {"Description": None, "Conflicts": "rikuri-claim-screen.service",
                         "After": "rikuri-claim-screen.service"},
              "[Service]": {"Type": "simple", "ExecStart": "/" + DRILL + " menu",
                            "ExecStopPost": "/usr/bin/systemctl --no-block start rikuri-claim-screen.service",
                            "StandardInput": "tty", "StandardOutput": "tty", "StandardError": "journal",
                            "TTYPath": "/dev/tty1", "TTYReset": "yes", "TTYVHangup": "yes",
                            "TTYVTDisallocate": "yes"}}
DRILL_DEPENDENCY_DIRS = (".wants", ".requires", ".upholds")
DRILL_RULE = "usr/share/polkit-1/rules.d/50-rikuri-update-drill.rules"
DRILL_RULE_LINES = [
    'polkit.addRule(function (action, subject) {',
    '    if (action.id == "org.freedesktop.systemd1.manage-units" &&',
    '            action.lookup("unit") == "rikuri-update-drill.service" &&',
    '            action.lookup("verb") == "start" &&',
    '            subject.user == "rikuri-control") {',
    '        return polkit.Result.YES;',
    '    }',
    '});',
]
DRILL_RULE_OVERRIDES = ("etc/polkit-1/rules.d/50-rikuri-update-drill.rules",)


def check_update_drill(root: str) -> list:
    found = []
    problem = _executable_problem(root, DRILL, "the claim screen's DRILL would start nothing")
    if problem:
        found.append(problem)
    found += _unit_found(root, DRILL_UNIT, DRILL_KEYS, "is not the update drill's menu on tty1, started only "
                                                       "on demand, giving tty1 back to the claim screen")
    name = os.path.basename(DRILL_UNIT)
    for d in SUBID_UNIT_DIRS:
        if _lstat_in(root, d) is None or not os.path.isdir(os.path.join(root, d)):
            if os.path.lexists(os.path.join(root, d)):
                found.append("%s: a link or not a folder on the way; this check cannot see whether it starts "
                             "the update drill" % d)
            continue
        for entry in sorted(os.listdir(os.path.join(root, d))):
            rel = d + "/" + entry + "/" + name
            if entry.endswith(DRILL_DEPENDENCY_DIRS) and os.path.lexists(os.path.join(root, rel)):
                found.append("%s: starts the update drill without anyone typing DRILL; the image must not "
                             "ship it" % rel)
    found += _exact_lines(root, DRILL_RULE, DRILL_RULE_LINES, lambda line: line.startswith("//"),
                          "the claim screen could not start the drill, or another could start more")
    for rel in DRILL_RULE_OVERRIDES:
        problem = _override_problem(root, rel, "overrides the drill's rule on every node")
        if problem:
            found.append("%s: %s" % (rel, problem))
    return found


def check_root(root: str, release: str, note=lambda line: None) -> list:
    return (check_os_release(root, release) + check_greenboot(root) + check_unapplied_update(root)
            + check_trigger_at_shutdown(root) + check_boot_automount(root) + check_sshd_off(root)
            + check_containers_subid(root) + check_boot_cause(root) + check_boot_counter(root)
            + check_grubenv_flush(root)
            + check_containers_user(root)
            + check_subid_wanted(root) + check_control_plane(root) + check_mdns_links(root)
            + check_update_drill(root)
            + check_quadlet_health(root) + check_signature_policy(root) + check_no_private_keys(root, note))


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("root")
    ap.add_argument("--fedora", required=True, help="the Fedora release the image must be")
    args = ap.parse_args(argv)
    if not os.path.isdir(args.root):
        print("check_image_root: %s is not a folder" % args.root, file=sys.stderr)
        return 2
    found = check_root(args.root, args.fedora, note=print)
    for f in found:
        print("FAIL " + f)
    print("check_image_root: %d finding(s) in %s (Fedora %s expected)"
          % (len(found), args.root, args.fedora))
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
