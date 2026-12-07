# Build Record — S5 step 3: the root filesystem in a LUKS volume, with a recovery passphrase shown once and typed back

| | |
|---|---|
| **Date** | 2026-12-07 |
| **Author / session** | Claude (Opus 5.5), unattended Hermes conductor session (build phase) on the owner's agent server `srv2208811` |
| **Branch** | `stage1/s5-luks-volume`, from `main` at `1760616`; worktree `/home/hermes/wt/rikurinode-s5-luks-volume` |
| **Status** | IN PROGRESS |
| **Change type** | behaviour (installer: the root partition locked with LUKS; a new screen with the recovery passphrase), CI's install test and rollback drill, threat model §8 |

## Intent: the owner's words

- Owner, 2026-12-06 (standing directive 2): "S5 disk encryption at rest = option A, LUKS sealed to the TPM (unattended reboots; firmware change or moved disk needs the recovery passphrase). Record the decision, then build it as a high-risk task in the installer/image; the owner merges."
- Owner, 2026-12-07 (answers recorded in `docs/security/THREAT_MODEL.md` §8): (3a) "the installer shows the recovery passphrase once, after ERASE, and the owner types it back before the install continues"; sealed to PCR 7; "Built in steps, each high-risk, the owner merging". The plan of steps in §8: first the refusal without a TPM (step 1, PR #194), then the layout (step 2, PR #196), "then the LUKS volume, the recovery passphrase and the first-boot TPM enrolment".

## Task Contract

1. **Outcome:** a node installed from the stick has its root filesystem (the node's data, `/var` included) inside a LUKS2 volume whose recovery passphrase the owner has written down and typed back at install, so a disk taken out of the machine cannot be read without it; the node still starts on its own.
2. **Scope:** high-risk (the installer, which erases disks and now holds a secret on its screen; the drill that holds update and rollback). Files: `image/installer/rikuri_install.py`, `image/drill/install_test.py`, `image/drill/vm_drill.py`, their tests (`image/tests/test_installer.py`, `test_install_test.py`, `test_vm_drill.py`), `docs/runbooks/install-node.md` (the new screen), `docs/security/THREAT_MODEL.md` (§8, the steps), this record. **Not included** (step 4, its own task): the first-boot TPM enrolment sealed to PCR 7 (`systemd-cryptenroll --tpm2-device=auto --tpm2-pcrs=7`) and the wipe of the one-time empty keyslot (`--wipe-slot=empty`); GRUB's editor lock; Secure Boot and a TPM in the rollback drill's VM; the Raspberry Pi. Until step 4 merges the disk opens at boot through its empty one-time keyslot, so this step alone protects nothing: no node is installed for S5 until step 4 is merged (the N150 waits for the owner's drill anyway, directive 5).
3. **Done when:** unit tests show the passphrase's form (systemd's recovery-key format, 256 bits from `secrets`), that it is shown once after ERASE and before anything is erased, that a wrong answer asks again and an empty one stops with nothing erased, that it reaches the disk only on a step's standard input (never an argument, the error file or a log), the exact LUKS steps and their order, and the kernel arguments that open the volume; CI's install test reads the passphrase from the installer's screen, types a wrong one (refused) and then the right one, installs, boots the disk alone to a passing greenboot (the volume opened with no one there), and reads the disk back by opening the volume with that passphrase (a wrong one refused); CI's rollback drill passes every case on the LUKS layout; `Full gate (Ubuntu)` green on the PR.
4. **Authority:** the files above; commit, push this branch, a draft PR. No merge (high-risk). No new dependency: `cryptsetup` is in the node's Fedora IoT base (on the stick and in the node image); CI runs it in the node image, not from Ubuntu's archive. Independent check: the conductor's verifier, after this session.
5. **Limits:** one task; at most two repair cycles and two review rounds; the conductor's 69-minute session (a `CONTINUE` handoff if it runs out).

## Plan (written before the build)

- **One sentence:** after ERASE, show a recovery passphrase once and have it typed back; then make the root partition a LUKS2 volume with that passphrase and an empty one-time keyslot, make the root filesystem inside it, and give bootc the kernel arguments that open it at boot.
- **Design:** the passphrase is systemd's recovery-key format (32 random bytes as 64 "modhex" letters in eight groups of eight, `systemd-cryptenroll --recovery-key`'s form), so the boot prompt's recovery path and systemd's tools recognise it. The steps: `cryptsetup luksFormat --type luks2 --batch-mode --uuid U --key-file - <root>` (the passphrase on standard input), `cryptsetup luksAddKey --key-file - <root> /dev/null` (the empty one-time keyslot, which step 4 wipes after enrolling the TPM, as systemd-cryptenroll's `--wipe-slot=empty` is made for), `cryptsetup open … luks-U`, `mkfs.ext4` on `/dev/mapper/luks-U`, then the mounts, bootc and `cryptsetup close` after the unmount. The kernel arguments: `rd.luks.uuid=U` and `rd.luks.options=U=try-empty-password=yes`; bootc adds `root=UUID=` from the mount as before. `U` is a fresh UUID per install, from Python's `uuid4`.
- **Rejected:** bootc's `--block-setup tpm2-luks` (no recovery key, no PCR binding; S5 record); a one-time key file on the unencrypted `/boot` with `rd.luks.key=` (it stays named on the kernel line after it is deleted, and erasing it needs `/boot` writable in the initrd); enrolling the TPM on the stick (bound to the stick's measurements, S5 record finding 2).
- **Riskiest steps:** whether `cryptsetup`'s command line makes an empty keyslot from `/dev/null`, and whether the node image's initrd opens the volume with `try-empty-password`. Only CI's VMs show them; this host has no QEMU, KVM or podman.
- **I will know this works when:** CI's install job's "erase" case shows the passphrase refused once and accepted, the disk alone reaches `greenboot-success.target`, and the disk opens with the passphrase read from the screen; the drill passes every case with "install layout" PASS.

## Please confirm

(filled in as the build adds mechanism beyond the owner's words)

## Evidence log

(filled in as the work happens)
