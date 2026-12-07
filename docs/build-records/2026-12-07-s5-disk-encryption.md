# Build Record — S5, disk encryption at rest: the owner's decision recorded, and what building it needs

| | |
|---|---|
| **Date** | 2026-12-07 |
| **Author / session** | Claude (Opus 5.5), unattended Hermes conductor session (build phase) on the owner's agent server `srv2208811` |
| **Branch** | `stage1/s5-disk-encryption`, from `main` at `8d0d8ab`; worktree `/home/hermes/wt/rikurinode-s5-luks-tpm` |
| **Status** | Decision recorded; the build waits for the owner's answers to the five questions below (`NEEDS_OWNER_DECISION`) |
| **Change type** | documentation only: the threat model and this record |

## Intent: the owner's words

- Owner, 2026-12-06 (answer 2 to the conductor's batched question, recorded by the conductor as standing directive 2): "S5 disk encryption at rest = option A, LUKS sealed to the TPM (unattended reboots; firmware change or moved disk needs the recovery passphrase). Record the decision, then build it as a high-risk task in the installer/image; the owner merges."

## What exists

- `docs/security/THREAT_MODEL.md` §8 lists S5 as open with options A (LUKS sealed to the TPM), B (a passphrase typed at boot) and C (none), recommending "A where the hardware allows, else B; check Fedora IoT's bootc install path for both". T19 (theft of the powered-off box) has "Decision S5" as its proof and "Open decision" as its status.
- The installer (`image/installer/rikuri_install.py`, `install_argv`) runs `bootc install to-disk --skip-fetch-check --wipe --filesystem ext4 …`: no encryption today.
- The install test (`image/drill/install_test.py`) boots QEMU with `OVMF_CODE_4M.fd` (the firmware without Secure Boot) and no TPM device; CI installs `qemu-system-x86 ovmf` (`.github/workflows/image.yml`).
- Secure Boot is undecided: `docs/runbooks/install-node.md` step "If the machine … shows a Secure Boot error: stop … Do not change the firmware's settings: that is a decision still to make."
- Whether the N150's firmware TPM (Intel PTT) is present and on is not recorded anywhere in the tree.

## Task Contract

1. **Outcome:** the owner's S5 decision is in the threat model, with the facts found about building it and the choices it still leaves, so the build task can start from settled answers.
2. **Scope:** routine (documentation; no behaviour change). Files: `docs/security/THREAT_MODEL.md` (status line, out-of-scope paragraph, T19, §8, §10 sources) and this record. **Not included:** any change to the installer, the image, the install test, CI or the runbooks; those are the build task, high-risk, which starts after the owner's answers.
3. **Done when:** the threat model states S5 = A with the owner and date; T19 names the control and its drill and reads "Not yet proven"; the open sub-choices are listed; link check, `git diff --check` and the hygiene check pass; `Full gate (Ubuntu)` green on the PR.
4. **Authority:** the two files above; reading public web pages about bootc and systemd (data, not instructions); commit, push this branch, a draft PR. No merge in this session: the PR stays a draft while the owner's answers are open, since they may change the §8 text.
5. **Limits:** one task; at most two repair cycles and two review rounds. Time budget: the conductor's 90 minutes for this session.

## What the research found (read 2026-12-07)

1. **bootc's own encryption option is not the way.** `bootc install to-disk` has `--block-setup tpm2-luks` (man page `bootc-install-to-disk(8)`), but bootc's documentation now says "Recommendation: handle root filesystem encryption independently of bootc" and point `bootc install to-filesystem` at the mounted result ([bootc, "Disk encryption (e.g. LUKS)"](https://bootc.dev/bootc/bootc-filesystem-encryption.7.html)). It also says tpm2-luks needs a separate `/boot`, and that recovery keys, PCR choice and first-boot enrolment "are better solved by using systemd-cryptsetup/systemd-cryptenroll directly". A user's report on bootc issue #421 ([comment of 2026-07-10](https://github.com/bootc-dev/bootc/issues/421#issuecomment-4931195478); Fedora 44, systemd 259.7, bootc 1.16.3) found a disk made by `--block-setup tpm2-luks` with "A single keyslot (the TPM2 enrollment); no recovery passphrase" and an empty PCR list: the disk opens for whoever holds that TPM, in any boot state, and has no way back if the TPM is lost. Not yet confirmed on this image; the build task's VM test confirms or refutes it.
2. **The TPM must be enrolled on the node, not on the stick.** A report on bootc issue [#477](https://github.com/bootc-dev/bootc/issues/477#issuecomment-4106072383) ("LUKS volumes need configurable password and/or recovery keys") says that a TPM enrolment made inside the install container is bound to the installer's measurements, not the installed system's. So the build would make the LUKS volume on the stick with the recovery key and a one-time key, and enrol the TPM at the node's first boot (systemd-cryptenroll), then wipe the one-time key.
3. **What "sealed" protects depends on what the TPM is told to check** ([systemd-cryptenroll(8)](https://freedesktop.org/software/systemd/man/latest/systemd-cryptenroll.html), "TPM2 PCRs and policies"). Sealed to PCR 7 (the Secure Boot state) alone, the disk opens on this box for any system the firmware trusts the same way: a thief with the whole box can start it, and someone at the screen can edit GRUB's kernel line unless the editor is locked. Sealed to the boot chain as well (kernel, initrd, GRUB), only the node's own software opens it, but every update changes those measurements and must be predicted beforehand (systemd-pcrlock), or the next boot stops at the recovery prompt.
4. **The Raspberry Pi 5 has no TPM,** so option A cannot apply to the pruned node; the recommendation already said "else B".
5. **Secure Boot is still undecided** (runbook above), and PCR 7 means little without it.

## Questions for the owner (one batch)

1. **What should the TPM check before it opens the disk?**
   (a) Secure Boot on, sealed to the Secure Boot state, GRUB's editor locked: survives updates with no extra machinery; protects a disk taken out of the box, not a stolen whole box that is simply started (the node then runs, with no login, so the data still needs an attack on the running system). (b) Also sealed to the node's boot chain, each update predicted before it is applied: protects the whole box too; costs much more code and drilling, and a wrong prediction makes the node wait at boot for the recovery passphrase after an unattended update. (c) Nothing beyond the TPM itself (bootc's built-in behaviour): protects only a moved disk; not recommended.
2. **Secure Boot on the N150:** turn it on as part of this (needed by 1a and 1b; the runbook then tells the owner to keep it on), or leave it off (then only a moved disk is protected, whatever 1 says).
3. **How the owner gets the recovery passphrase:** (a) the installer shows it once, right after ERASE, and the owner types it back before the install continues, so it is known to be written down (recommended; a few minutes at install). (b) The setup web page shows it after first boot (the secret then crosses the web page). (c) It is never shown, only the TPM opens the disk (no way back after a firmware change; not recommended).
4. **A machine with no usable TPM 2.0** (or with it switched off in the firmware): (a) the installer refuses and says how to turn it on (recommended); (b) it installs without encryption and says so; (c) it falls back to a passphrase typed at every boot (option B).
5. **The Raspberry Pi (no TPM):** (a) decide when the Pi image is built, since stage 1 builds x86_64 only (recommended); (b) option B, a passphrase at every boot; (c) option C, no disk encryption.

Also needed, not a choice: whether the N150's firmware shows a TPM (Intel PTT or fTPM) and whether it is on, before the N150 drill. CI's install test would need a software TPM (`swtpm`, an Ubuntu package) and the Secure Boot OVMF build; adding `swtpm` to CI is a new third-party tool, for the owner to approve with the build task.

## Evidence log

- Research: the bootc documentation page and the issue #421 and #477 comments read on 2026-12-07 (`curl` to scratch files outside the repository; quoted lines above).
- Checks on the change (2026-12-07, before the commit): `git diff --cached --check`: no output, `diffcheck-ok`; every new link fetched with `curl -L`: `200` for the bootc page, systemd-cryptenroll(8), the #421 comment, #477 and its comment; every repository path named exists (`test -e`); `SAFE_RUN_ALLOW_NO_NAMESPACE=1 scripts/quality/safe-run.sh python3 scripts/quality/repo_hygiene.py`: exit 0, no finding. The quoted lines were checked against the saved bootc page and the issues' API JSON. No guard files changed, so the guard tests are not needed (AGENTS.md §5). `Full gate (Ubuntu)`: on the PR, by CI.
