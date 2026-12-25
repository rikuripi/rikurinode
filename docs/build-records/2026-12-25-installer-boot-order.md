# Build Record — the installer checks, and sets, the firmware's boot entry and order

| | |
|---|---|
| **Date** | 2026-12-25 |
| **Author / session** | Claude (Hermes conductor, build phase, unattended) |
| **Branch** | `fix/installer-boot-order` (worktree `~/wt/rikurinode-boot-order`) |
| **Commits** | (fill at close-out) |
| **Status** | IN PROGRESS |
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
  2. finds the node's entry: a Hard Drive node whose partition GUID is the new ESP's `PARTUUID` and a file path equal (case-insensitively, FAT) to `\EFI\fedora\shimx64.efi`;
  3. if none, creates it with the node image's own `efibootmgr` (the same command bootupd runs, from the same image, through podman: no new package on the stick);
  4. if it is not first, writes `BootOrder` as that entry followed by every other entry in their old order (`efibootmgr --bootorder`);
  5. reads both back; only an entry found and first counts as done.
  The result is shown: `BOOT_FIRST` (naming the entry) before INSTALLED and the 15-second power-off; or one of four warnings (entry missing, not first, the firmware refused the write, the boot settings unreadable), each followed by `BOOT_FIX` (what to set in the firmware) and a wait for Enter before the power-off, so the screen stays readable. The install is still reported as installed, and the program still ends 0 (a non-zero end starts the unit's OnFailure "unexpected error" screen, which would be untrue).
- **Rejected:** parsing `efibootmgr -v` text (its format changed between versions; efivarfs is the source it reads); writing `BootOrder` from Python (efivarfs files are immutable until `chattr -i`; efibootmgr does that and is already the tool bootupd uses); an installer-side reboot to check the order the firmware keeps (the installer powers off so a stick left in never starts again; the runbook covers firmware that resets the order).
- **Policy:** nothing important fails silently (AGENTS.md design rules; owner directive 1(c)): each failure path is shown and tested. Runtime truth over declared truth: the firmware's variables, read back, decide the message, not bootc's exit code.

## Evidence log

(filled as the work happens)
