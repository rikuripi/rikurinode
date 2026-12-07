# Build Record — S5 step 2: the installer partitions the disk itself, with a separate /boot, and installs with `bootc install to-filesystem`; the rollback drill uses the same layout

| | |
|---|---|
| **Date** | 2026-12-07 |
| **Author / session** | Claude (Opus 5.5), unattended Hermes conductor session (build phase) on the owner's agent server `srv2208811` |
| **Branch** | `stage1/s5-to-filesystem`, from `main` at `21e19de`; worktree `/home/hermes/wt/rikurinode-s5-to-filesystem` |
| **Status** | IN PROGRESS: built, unit tests pass locally; CI's install test and rollback drill (the real entry points, VMs) not yet run |
| **Change type** | behaviour (installer: the disk layout and the bootc install mode), CI's rollback drill and install test, ADR 0006 clarification, threat model §8 |

## Intent: the owner's words

- Owner, 2026-12-06 (standing directive 2): "S5 disk encryption at rest = option A, LUKS sealed to the TPM (unattended reboots; firmware change or moved disk needs the recovery passphrase). Record the decision, then build it as a high-risk task in the installer/image; the owner merges."
- Owner, 2026-12-07 (answers recorded in `docs/security/THREAT_MODEL.md` §8 and `docs/build-records/2026-12-07-s5-installer-tpm-secure-boot.md`): sealed to PCR 7, the recovery passphrase shown once after ERASE and typed back, a refusal without a usable TPM; "Built in steps, each high-risk, the owner merging".

## Task Contract

1. **Outcome:** the node's disk gets the layout LUKS needs (an EFI system partition, a separate unencrypted `/boot`, and the root filesystem on its own partition), made by the installer itself, and the rollback drill proves updates and rollback on that same layout, so the next step can lock the root partition without changing anything else.
2. **Scope:** high-risk (the installer, which erases disks; the drill that holds the update and rollback guarantees). Files: `image/installer/rikuri_install.py`, `image/drill/install_test.py`, `image/drill/vm_drill.py`, their tests (`image/tests/test_installer.py`, `test_install_test.py`, `test_vm_drill.py`), `docs/adr/0006-release-sets-bound-to-the-image.md` (a dated clarification), `docs/security/THREAT_MODEL.md` (§8, the steps), this record. **Not included** (later S5 steps, each its own task): LUKS itself (`cryptsetup luksFormat`, the kernel arguments that open it); the recovery passphrase shown once and typed back (3a); the first-boot TPM enrolment sealed to PCR 7 that wipes the one-time key; GRUB's editor lock; Secure Boot and a TPM in the rollback drill's VM; the Raspberry Pi. No user-visible text changes: the installer's screens and the runbook stay as they are.
3. **Done when:** unit tests show the exact partition table, the order of the steps (erase, table, filesystems, mounts, bootc, unmount), that the first failing step ends the install as FAILED, that no step reads the person's console, that bootc no longer erases or partitions anything itself, and that the drill runs the installer's own steps; CI's install job installs from the stick under Secure Boot with a TPM, the disk alone boots and passes greenboot, and the disk read back has the four partitions with the deployment on the fourth; CI's drill job passes every case (first boot, 1, 2b, 3, 4, 5, boot cause) with its new "install layout" check; `Full gate (Ubuntu)` green on the PR.
4. **Authority:** the files above; commit, push this branch, a draft PR. No merge (high-risk). No new dependency: the steps use util-linux, e2fsprogs and dosfstools, already in the node's Fedora IoT base (bootc's own `to-disk` runs the same tools from that image); the drill runs the two `mkfs` steps in the node image for that reason. Independent check: the conductor's verifier, after this session.
5. **Limits:** one task; at most two repair cycles and two review rounds; the conductor's 90-minute session.

## Plan (written before the build)

- **One sentence:** replace `bootc install to-disk --wipe` with the installer's own partitioning (bootc `to-disk`'s x86_64 layout with its separate `/boot`), mounts and `bootc install to-filesystem`, and move the rollback drill onto the same steps.
- **Why a step of its own:** a separate `/boot` changes what the update and rollback machinery runs on. greenboot's rollback trigger, the unapplied-update check that remounts `/boot`, and the `boot.automount` mask were all proven by the drill on `to-disk`'s single-filesystem layout (ADR 0006, "Proven or undone"; greenboot-rs #218 behaves differently with a separate `/boot` mount). Changing the layout and adding LUKS in one step would leave a drill failure ambiguous between the two.
- **Blast radius:** every new install. Nothing on an installed node changes: the image, its units and its update path are untouched; a node installed before keeps its layout (the N150 is reinstalled for S5 anyway, since LUKS needs an empty disk).
- **Design:** the table is bootc's own (`crates/lib/src/install/baseline.rs`, read 2026-12-07 on bootc's `main`): `BIOS-BOOT` 1 MiB, `EFI-SYSTEM` 512 MiB, `boot` 510 MiB, `root` the rest with the x86-64 root type of the Discoverable Partitions Specification; the root filesystem with `-O verity` as `to-disk` makes it. bootc's `to-filesystem` takes `root=` and `boot=` from the mounts (bootc `install.rs`, read the same day: "use its provided UUID as a default root= karg"; the `/boot` UUID from its mount), and needs the root empty but for `lost+found` and mount points. The ESP is not mounted: `to-disk` leaves it to bootupd too, and only creates `/boot/efi`. Rejected: `to-disk --block-setup tpm2-luks` (no recovery key, no PCR binding; record of 2026-12-07); keeping `to-disk` and adding LUKS later (bootc recommends `to-filesystem` for encryption).
- **Riskiest step:** bootupd finding the ESP from the root's disk under `to-filesystem`, and the drill's cases on a separate `/boot` (the greenboot trigger's ordering, the unapplied-update check's remount). Only CI's VMs can show them; this host has no QEMU, KVM or podman.
- **I will know this works when:** CI's install job's "erase" case boots the disk alone to a passing greenboot and reads back the four partitions with the deployment on the fourth, and CI's drill passes all its cases on the same layout, with the "install layout" check PASS in its log.

## What changed

- `rikuri_install.py`: `layout()` (the sfdisk table), `partition()` (`/dev/sda2`, `/dev/nvme0n1p2`), `prepare_steps(disk, target)` (wipefs, sfdisk with the table on its input, `udevadm settle`, the three filesystems with `-F` so mkfs never asks on the console, the mounts at `/run/rikuri-installer/target`), `install_argv` now `bootc install to-filesystem … /target` with the target bound in, and `install_steps` (the steps, bootc, `umount --recursive`). `System.install` runs the steps in turn and returns the first non-zero code (127 if a tool cannot start), each with `/dev/null` or its given text as input, never the console. The run, its refusals and its screens are unchanged; INSTALLING is still said before anything is erased.
- `install_test.py`: the disk read back must have exactly the installer's four partitions (`check_layout`, from `sfdisk -J`) and its one deployment on partition 4.
- `vm_drill.py`: the drill attaches its raw disk to a loop device, runs the installer's own `prepare_steps` on it (the two `mkfs` steps inside the node image), installs with `to-filesystem --generic-image`, and checks "install layout" from `sfdisk -J`.

## Please confirm

1. **The rollback drill now runs on the installer's layout, not on `to-disk`'s.** Without it, the drill would keep proving rollback on a layout no installed node has. Undo: revert `vm_drill.py`'s `install` and `install_argv`.

## Evidence log

- Targeted tests, 2026-12-07, on the change: `SAFE_RUN_ALLOW_NO_NAMESPACE=1 scripts/quality/safe-run.sh python3 -m unittest discover -s image/tests`: `Ran 820 tests`, `OK`. The quality tools' own tests (`python3 -m unittest discover -s scripts/quality/tests` inside `safe-run.sh`): `Ran 209 tests`, `OK (skipped=6)`.
- Test-code changes, with reasons: `test_installer.py`'s `InstallArgv` and three `Run` assertions compared against `install_argv(…, disk)` and `to-disk`/`--wipe`; they now compare against `install_steps(…, disk)` and assert the opposite (no `--wipe`, no `to-disk`), since bootc no longer erases the disk; every old assertion about the container (offline, privileged, read-only stick store, storage file, efivars, no `--generic-image`, the target name, the karg) is kept. `test_install_test.py`'s `WhatTheDiskHolds` fixtures gained the partition table and the partition of the deployment, which `check_disk` now requires; each old refusal is kept. `test_vm_drill.py`'s `InstallArgv` asserted `to-disk --via-loopback` onto `/output/disk.raw`; it now asserts `to-filesystem` onto `/target`, and the key and kernel-argument assertions are unchanged.
- CI (install job, drill job, `Full gate (Ubuntu)`): not yet run.
