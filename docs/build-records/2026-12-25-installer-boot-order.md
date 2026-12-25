# Build Record — the installer checks, and sets, the firmware's boot entry and order

| | |
|---|---|
| **Date** | 2026-12-25 |
| **Author / session** | Claude (Hermes conductor, build phase, unattended) |
| **Branch** | `fix/installer-boot-order` (worktree `~/wt/rikurinode-boot-order`) |
| **Commits** | `1363966` (red), `645b683` (fix), `3cf1308`, `fdb0264` (record, README); repair 1: `1219a43` (red), `25cb299` (fix), then the record |
| **Status** | MERGED: PR #238 merged by the owner (`rikuripi`) at 2026-12-25T17:38:59Z as merge commit `5f6aaac`, head `b0c3c11` (verifier r1 FAIL, repair 1 of 2, verifier r2 PASS at `547598f`, carried to `b0c3c11`; `Full gate (Ubuntu)` and the OS image workflow's jobs green there; read back from GitHub, `docs/build-records/2026-12-25-closeout-238.md`). Not yet proven on the N150: the owner's reinstall from a new publish, then the drill. |
| **Change type** | fix |

## Task Contract

1. **Outcome:** after an install, the node's disk is the first entry the firmware starts, or the installer's last screen says, in plain words, that it is not and exactly what to set in the firmware; never a bare "installed" when it is not.
2. **Scope:** stage 1, the USB installer (`image/installer/rikuri_install.py`), its tests (`image/tests/test_installer.py`), CI's install VM test (`image/drill/install_test.py`, `image/tests/test_install_test.py`), the runbook `docs/runbooks/install-node.md`, this record. Risk tier: **high-risk** (the installer erases disks and now writes firmware variables; BUILD-PROCEDURE "Risk tiers"). **Not included:** the N150 drill, D32, household build step 2, the stale worktrees (owner, 2026-12-25: leave them); any change to the node image, bootupd or bootc; the Pi.
3. **Done when:** red tests committed before the fix and seen failing; then green: the installer reads `BootOrder` and the `Boot####` entries from efivarfs after the install steps, creates the node's entry if missing (`efibootmgr --create`, from the node image, as bootupd runs it), puts it first keeping every other entry (`efibootmgr --bootorder`), reads the result back, and shows one of: the confirmation line plus INSTALLED, or a plain warning with what to set (missing, not first, write refused, unreadable), waiting for Enter; each of those paths covered by a unit test; CI's install VM test checks the confirmation line and that the first entry OVMF starts from the disk alone is "Fedora"; the runbook covers the flashing Enter/Esc page and firmware that ignores or resets the order; local gate run; `Full gate (Ubuntu)` and the image workflow's install job green on the PR.
4. **Authority:** worktree edits, local tests through `safe-run.sh`, the local full gate (`RIKURI_UI_LOCAL=1`), commit, push the task branch, open a draft PR. No merge (high-risk: the owner merges). Independent verifier required (run by the conductor, not by this session).
5. **Limits:** one task; at most two repair cycles and two review rounds; 90-minute session budget.

## 0. Intent

- [x] Problem (owner, 2026-12-25, observed on the N150): after a fresh install and restart the machine did not start the node; the screen kept flashing an "enter or esc" page (probably the firmware's, not confirmed). The owner set the firmware's boot option 1 USB Device, option 2 NVMe Fedora; the node then started. Installed release not stated (newest publish then: 45.20261222.11, run 51189010769). Earlier similar case: `docs/build-records/2026-11-03-install-n150.md`.
- [x] Not known, not claimed: whether the Fedora entry was missing, or only behind another entry.
- [x] Owner approved the intent: directive 8, 2026-12-25 ("fix first, as recommended: build ONLY the installer boot-order fix"); high-risk, the owner merges.

## 0b. Spec

- **How bootupd registers the entry today** (read 2026-12-25 from coreos/bootupd tag `v0.3.2`, `src/efi.rs`, the version in the node image per `docs/build-records/2026-11-22-grubenv-writers-inventory.md`): `update_firmware()` runs only when `/sys/firmware/efi` exists; it **returns Ok and does nothing** ("Skipped EFI variables update") when efivarfs is read-only or empty; otherwise it deletes every entry whose label equals the product name (`/etc/system-release` up to "release": "Fedora"), then runs `efibootmgr --create --disk <disk> --part <esp> --loader \EFI\fedora\shimx64.efi --label Fedora`, which adds the entry first in `BootOrder`.
- **Why the installer did not notice:** it never read the firmware back. bootc and bootupd end 0 both when they skip the write and when they make it, and a firmware may keep its own order (many put USB or another device class first, or re-sort the list at the next start) without anything on the disk knowing. The installer took bootc's exit code as the whole result and said INSTALLED.
- **Design:** after the install steps succeed, `boot_entry()`:
  1. reads `BootOrder` and every `Boot####` variable from efivarfs (the EFI global GUID) and parses each load option (UEFI 2.10 §3.1.3 `EFI_LOAD_OPTION`; device path nodes §10.3: Hard Drive media path type 4 subtype 1, its GPT partition signature; File Path type 4 subtype 4);
  2. finds the node's entry: a Hard Drive node whose partition GUID is the new ESP's `PARTUUID` and a file path equal (case-insensitively, FAT) to `\EFI\fedora\shimx64.efi`, both in the **first instance of the first device path** (the one the firmware starts: UEFI 2.10 §3.1.3 FilePathList[0], §10.3.1 End This Instance `0x7F/0x01`); an instance with two Hard Drive or two File Path nodes is not read as the node's (the firmware joins File Path nodes; the installer does not guess). Repair 1, verifier r1 I1;
  3. if none, creates it with the node image's own `efibootmgr` (the same command bootupd runs, from the same image, through podman: no new package on the stick);
  4. if it is not first, writes `BootOrder` as that entry followed by every other entry in their old order (`efibootmgr --bootorder`);
  5. reads both back; only an entry found and first counts as done.
  The result is shown: `BOOT_FIRST` (naming the entry) before INSTALLED and the 15-second power-off; or one of four warnings (entry missing, not first, the firmware refused the write, the boot settings unreadable), each followed by `BOOT_FIX` (what to set in the firmware) and a wait for Enter before the power-off, so the screen stays readable. The install is still reported as installed, and the program still ends 0 (a non-zero end starts the unit's OnFailure "unexpected error" screen, which would be untrue).
- **Rejected:** parsing `efibootmgr -v` text (its format changed between versions; efivarfs is the source it reads); writing `BootOrder` from Python (efivarfs files are immutable until `chattr -i`; efibootmgr does that and is already the tool bootupd uses); an installer-side reboot to check the order the firmware keeps (the installer powers off so a stick left in never starts again; the runbook covers firmware that resets the order).
- **Policy:** nothing important fails silently (AGENTS.md design rules; owner directive 1(c)): each failure path is shown and tested. Runtime truth over declared truth: the firmware's variables, read back, decide the message, not bootc's exit code.

## 1. Plan

- Not an item of `docs/architecture/household-https-plan.md` §8 (directive 1(e)): the installer is stage 1, outside the household HTTPS checklist, so no §8 status changes. README's status line gains one clause on the new check, worded as what the tests check, not as an N150 result.

- [x] One sentence: after the install steps, read the firmware's boot entries back, make the node's entry first if it is not, read back again, and say the result.
- [x] Blast radius: the installer's last step (firmware variables of the machine being installed: one new `Boot####` at most, and `BootOrder`); nothing on the node image; no funds, keys or network. A write to the firmware can only add the node's entry or move it first; no entry is deleted (bootupd itself deletes entries labelled "Fedora" before it writes its own; the installer does not).
- [x] Current behaviour: `run()` said INSTALLED whenever `m.install()` returned 0 (`image/installer/rikuri_install.py` before this change); nothing read `/sys/firmware/efi/efivars` after bootc.
- [x] Files and order: red tests + stubs (commit 1); the code (commit 2); the runbook and this record.
- [x] Riskiest step: the parse of firmware-written load options. Mitigated: an entry it cannot parse is "not the node's", never a crash; a BootOrder it cannot parse is "unreadable" and shown; the CI VM test checks the real OVMF variables end to end.
- [x] Verification: the unit tests in `image/tests/test_installer.py` (classes `BootVariables`, `BootEntry`, `SystemBootVars`) and `image/tests/test_install_test.py`; the CI install job's `erase` case requires the installer's `BOOT_FIRST` line and that the first entry OVMF tries from the disk alone is "Fedora" on `HD(`.

## 2. Build

- [x] Size-capped and validated: every length in a load option is checked against the bytes present; a node of length < 4 is refused (no endless loop); the Hard Drive node must be exactly 42 bytes.
- [x] Clean as you go: the runbook's old one-line "no boot device" advice is replaced by the new section.
- [x] Security: touches exec of a privileged container (the node image's own `efibootmgr`, `--network=none`, as the install itself already runs bootc) and firmware variables. Covered by `test_efibootmgr_runs_from_the_node_image_offline_with_the_firmware_variables`. No new package on the stick: `efibootmgr` comes from the node image, which bootupd already runs it from (probe 6d, `docs/build-records/2026-10-29-install-media.md`).

## 3. Debug

- [x] Reproduced before fixing: the owner's N150 (directive 8). Not reproducible on this host (no UEFI, no N150); the class of defect (no read-back) is shown by the red tests on the old `run()`.
- [x] Red commit `1363966`: the tests and stubs that refuse everything; red run in `evidence/2026-12-25-installer-boot-order/red-run.json` (`test_installer`: 131 run, 21 failures, 8 errors; `test_install_test`: 64 run, 4 failures, 1 error; each failing test is a new one, or an existing `erase` case whose screen now needs the new line).
- [x] Changes to existing test code, with reasons: `Machine` in `test_installer.py` gained a firmware stand-in (`Firmware`) and `boot_vars`/`partuuid`, because `run()` now reads them; its default is bootupd's entry first, so every older test sees the same screen plus the `BOOT_FIRST` line. In `test_install_test.py` the six `erase` screens end with `TheCases.DONE` (`BOOT_FIRST` then INSTALLED) instead of INSTALLED alone, because the CI check now requires that line; no assertion was removed or loosened.
- [x] Root cause class: **a success taken from a tool's exit code instead of from the state it was meant to change** (bootc/bootupd ended 0; the firmware's variables were never read).
- [x] Siblings swept: the other steps of the install are read back already (the CI test reads the partition table, the LUKS volume and its seals, the origin and the digest from the disk). The firmware entry was the one result only the firmware holds, and the only one the installer did not read back.

## Evidence log

- 2026-12-25, bootupd read: `src/efi.rs` at `v0.3.2` (`update_firmware`, `clear_efi_target`, `create_efi_boot_entry`), as summarised in 0b.
- 2026-12-25, edk2 read: OVMF prints `"%a: %a %s \"%s\" from %s\n"` with `loading`/`starting` and `Boot%04x` (lower-case hex) for every entry it tries (`OvmfPkg/Library/PlatformBmPrintScLib/StatusCodeHandler.c`, master); the CI check reads the first such line.
- Red run at `1363966`: `evidence/2026-12-25-installer-boot-order/red-run.json`.
- Green, targeted (worktree, before the gate): `scripts/quality/safe-run.sh python3 -m unittest discover -s image/tests -p 'test_installer.py'` → `Ran 134 tests … OK`; `-p 'test_install_test.py'` → `Ran 64 tests … OK`.
- Hand mutants: 43 of 43 caught (`evidence/2026-12-25-installer-boot-order/mutants.json`; the list in `mutants.sh.txt`). Nine survived the first batch and each got a test: a label with no end and no path; a device-path node of length 0 (looped forever: `timeout 60` counts it caught) and one past the list; a Hard Drive node with MBR format but GUID signature type; an entry present with no BootOrder; an entry number above 9 (hex `001A`); another vendor's `Boot0007`; a real `lsblk` on a missing path; a first-tried entry on `HD(` with another label. One mutant (`said == INSTALLED_UNSURE or …`) showed the condition was redundant: the warning screen never holds the `BOOT_FIRST` line, so the code now checks that line alone.
- Real entry point on this host, read-only: the real `System` through `boot_entry()` on this VPS, booted without UEFI (`evidence/2026-12-25-installer-boot-order/host-no-efi-run.json`): `partuuid` read a real PARTUUID with `lsblk`; `boot_vars` raised `FileNotFoundError`; `boot_entry` answered BOOT_UNREADABLE for both disks; **0 firmware writes attempted**. The UEFI paths (read, create, reorder on real variables) run only in CI's install VM (OVMF) and on the N150.
- **Not proven here, and not by CI:** the N150's own firmware. CI's VM runs OVMF, where bootupd's entry led BootOrder in probe 6d (so CI is expected to exercise the read-back, not the create or reorder writes on real variables); it does not show what the N150's own firmware does with the entry or the order, nor whether it resets them at its next start. That needs the owner's reinstall from a new publish that carries this change.
- Local run of the gate script at `645b683`, on this server: `RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh` → `full-gate: all 11 steps passed`, exit 0; step 3 `Ran 974 tests … OK` (the image tests, this change's included); step 9 smoke `smoke: RESULT PASS 29/29 checks`. The "FAILED to …" lines in step 3 are the negative tests' own output. Edits after that run: README's one clause and this record (documentation only). This is a local run, not the full-gate pass of record: CI's `Full gate (Ubuntu)` is the reference (AGENTS.md "On a host with no live node"). That AGENTS.md paragraph (2026-11-29) says this server has no Docker and blocks user namespaces; that is no longer this host's state, and a plain `full-gate.sh` (without `RIKURI_UI_LOCAL=1`, as the r1 verifier ran it) still stops at step 8 by design. Host facts and the repair-1 run: see "Repair 1" below.
- CI on PR #238 at `645b683`: `Full gate (Ubuntu)` pass (run 51703408560); `Build and check the OS image` pass (run 51703408651); its VM jobs were cancelled by the next push.
- CI install VM at `3cf1308` (run 51704652834, job 159835143742, `completed success 2026-12-25T02:01:10Z`; all four cases pass): `evidence/2026-12-25-installer-boot-order/ci-install-vm.json`, from the job's `install-evidence` artifact. On the stick, bootupd ran `efibootmgr --create --disk /dev/vdb --part 2 --loader \EFI\fedora\shimx64.efi --label Fedora` (`BootOrder: 0004,0000,0001,0002,0003`); the installer then read the variables back and said `The firmware starts the node's disk first: boot entry Boot0004 "Fedora".` before INSTALLED. From the disk alone, the first entry OVMF tried was `Boot0004 "Fedora" from HD(2,GPT,118DC58D-…)/\EFI\fedora\shimx64.efi`. So on OVMF the read-back path ran on real variables and wrote nothing; the installer's own create and reorder writes ran only against the stand-in (unit tests), not on real firmware.

## Repair 1 (verifier round 1 FAIL)

Report: `~/reviews/rikurinode/pr238-fdb026460-r1.md` (openai-codex/gpt-5.6-sol, head `fdb0264`). Repairs used: 1 of 2; review rounds used: 1 of 2.

- **I1 (bug), fixed.** `load_option()` read the disk GUID and the file path across the whole device path, so an entry whose first instance named the new ESP with another file and whose second instance (after End This Instance, `0x7F/0x01`) named shim was taken as the node's, and `BOOT_FIRST` could be shown untrue. Now any end node (`0x7F`, either subtype) ends the parse: only the first instance of FilePathList[0], the one the firmware starts (UEFI 2.10 §3.1.3, §10.3.1), counts; and an instance with two Hard Drive or two File Path nodes is refused as not the node's (the firmware joins File Path nodes, so last-one-wins was a second form of the same mistake). Root cause class: reading fields out of a structure without its boundaries; swept: `git grep` finds no other EFI parser in the tree (`load_option` is the only one; `install_test.py` reads OVMF's log line, not variables). Red commit `1219a43` (`evidence/2026-12-25-installer-boot-order/red-run-repair1.json`: 136 run, 5 failures, each a new assertion; no existing test changed), fix `25cb299`; green `Ran 200 tests … OK` (`test_install*.py`). Hand mutants of the fix: 9 of 9 caught (`mutants-repair1.json`, list `mutants-repair1.sh.txt`), including the old `sub == 0xFF` condition.
- **I2 (compliance), fixed in this record.** The evidence log called the local run "Local full gate … green". It is now worded as a local run of `full-gate.sh` with `RIKURI_UI_LOCAL=1`, and CI's `Full gate (Ubuntu)` as the gate of record. The run itself did happen: this host now has Docker (the `hermes` user is in the `docker` group, server 29.10.1) and allows unprivileged user namespaces (`unshare -Ur true` exit 0), recorded in `evidence/2026-12-25-installer-boot-order/local-gate-repair1.json`; AGENTS.md "On a host with no live node" (2026-11-29) still describes the older state. Changing that paragraph is a rules change, the owner's, so it is noted here and not edited (backlog). Repeat run after repair 1, at `25cb299`: `RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh` → exit 0, `full-gate: all 11 steps passed`, step 3 `Ran 976 tests … OK`, step 9 `smoke: RESULT PASS 29/29 checks` (step 11 warned: no token, so the advisory audit's age was not checked).
- **Nit (screen label hard-coded "Fedora"), not fixed:** outside the repair (Important findings only). Today the node's entry is always labelled `Fedora` (bootupd and the installer both write that label), so the line is true for every entry the installer writes; an entry matched under another label would be named wrongly. Backlog: show the label `load_option()` read.

## 4. Verify

- [x] Unit tests including every failure path: missing, not first, refused (entry and order, and a tool that cannot start), dropped by the firmware, order kept by the firmware, unreadable (partuuid, variables, malformed BootOrder, read-back failure).
- [x] Watched it work in the running system: CI's install VM (OVMF, real efivarfs): the read-back confirmed Boot0004 first and OVMF started it first from the disk alone (above); on this host the real `System` reached BOOT_UNREADABLE with no write. Not exercised on real firmware: the installer's own create and reorder writes (OVMF never needed them).
- [x] Regression guard proven to fail on the old code: the red run at `1363966`.
- [x] Independent verification: round 1 FAIL at `fdb0264` (`~/reviews/rikurinode/pr238-fdb026460-r1.md`), repaired (above); round 2 PASS at `547598fb4` (`~/reviews/rikurinode/pr238-547598fb4-r2.md`, openai-codex/gpt-5.6-sol, run by the conductor). Round 2 repeated the four round-1 mutations on the final head (all caught, 200 install tests) and confirmed the red commit `1219a43` precedes the fix `25cb299`. Rounds used: 2 of 2; repairs used: 1 of 2. No open Important finding.

## 5. Close Out

- [x] Local run of `full-gate.sh` (`RIKURI_UI_LOCAL=1`) completed all 11 steps (above, and again after repair 1); CI full gate green. CI's run is the gate of record.
- [x] Knowledge layer: `docs/runbooks/install-node.md` (step 6's two screens; "When the node does not start"); README status clause.
- [x] Lesson as a deterministic check: CI's install test now fails if the installer does not say it read the entry back first, or if OVMF tries another entry first, so a silent firmware-entry failure cannot pass CI again.

## Skipped items

- §4 "watched it work" on real firmware for the create and reorder writes, and on the N150 at all: the owner's N150 reinstall from a new publish (owner task; not this session's). A CI case that starts OVMF with the node's entry behind another (to drive the reorder write on real variables) was not added: it needs a second stick boot in the install job; noted for the backlog, not started.
- §4 independent verification: done by the conductor (r2 PASS, below).

## Verifier verdict (round 2)

PASS at `547598fb46b87c2f5d3a3eeb99213e8f578d6c9a`, report `~/reviews/rikurinode/pr238-547598fb4-r2.md` (openai-codex/gpt-5.6-sol). Nit dispositions:

- **Screen label hard-coded "Fedora" (r1 nit, repeated in r2):** not fixed in this PR; backlog (show the label `load_option()` read). True today for every entry the installer or bootupd writes: both label it `Fedora`.

After the PASS only this record changed. High-risk (the installer erases disks): the owner merges. CI's VM does not prove the N150: that needs the owner's reinstall from a new publish, then the drill.
