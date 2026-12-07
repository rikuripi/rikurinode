# Build Record — S5 step 1: the installer refuses a machine without a usable TPM 2.0 or with Secure Boot off; CI installs under Secure Boot with a software TPM

| | |
|---|---|
| **Date** | 2026-12-07 |
| **Author / session** | Claude (Opus 5.5), unattended Hermes conductor session (build phase) on the owner's agent server `srv2208811` |
| **Branch** | `stage1/s5-installer-tpm-secureboot`, from `main` at `630dbb1`; worktree `/home/hermes/wt/rikurinode-s5-installer-checks` |
| **Status** | Done, awaiting the owner's merge (high-risk). Unit tests and hand mutants pass locally; CI's VM install test passed under Secure Boot with a software TPM at `7d1e6fc`; verifier round 1 PASS (no Important finding) |
| **Change type** | behaviour (installer), CI's install test and its workflow step, runbook, threat model |

## Intent: the owner's words

- Owner, 2026-12-06 (standing directive 2): "S5 disk encryption at rest = option A, LUKS sealed to the TPM (unattended reboots; firmware change or moved disk needs the recovery passphrase). Record the decision, then build it as a high-risk task in the installer/image; the owner merges."
- Owner, 2026-12-07, answers to the five questions of `docs/build-records/2026-12-07-s5-disk-encryption.md` (as relayed by the conductor): "1a Secure Boot on, sealed to Secure Boot state (PCR 7), GRUB editor locked. 2on Secure Boot on for the N150 (owner turned CSM off to enable it; runbook says keep CSM off and Secure Boot on). 3a installer shows the recovery passphrase once after ERASE and the owner types it back before install continues. 4a no usable TPM: installer refuses and says how to turn the TPM on. 5a Raspberry Pi: decide when the Pi image is built [...]; do not build Pi encryption now. N150 firmware shows TPM 2.0 [...]; it is on. swtpm (Ubuntu package) approved for CI's VM test, test-only. High-risk: the owner merges."

## Task Contract

1. **Outcome:** the installer stops, erasing nothing, on a machine whose disk could not be locked as the owner chose (no usable TPM 2.0, or Secure Boot off), and tells the person how to fix it; CI proves the install still works with Secure Boot on and a TPM present, and refuses with none.
2. **Scope:** high-risk (the installer, which erases disks; S5's control). Files: `image/installer/rikuri_install.py`, `image/drill/install_test.py`, their tests, the install job's apt step in `.github/workflows/image.yml` (adds `swtpm`, owner-approved), `docs/runbooks/install-node.md`, `docs/security/THREAT_MODEL.md` (§8 answers, T19), this record. **Not included** (the next S5 steps, each its own task): the LUKS volume and `bootc install to-filesystem`; the recovery passphrase shown once and typed back (3a); the first-boot TPM enrolment unit sealed to PCR 7 that wipes the one-time key; GRUB's editor lock; the VM drill (`vm_drill.py`) under Secure Boot; the Raspberry Pi (5a: later).
3. **Done when:** unit tests show each refusal (no TPM, TPM 1.2, no resource manager device, unreadable sysfs; Secure Boot off, malformed or unreadable variable) happens before any disk is read, named or asked about, erases nothing and waits for Enter; the install test's VM argv uses the Secure Boot firmware with Microsoft's keys and SMM, a software TPM whose state the disk-alone boot keeps, and a new "no TPM" case; hand mutants caught; `Full gate (Ubuntu)` and the image workflow's install job green on the PR.
4. **Authority:** the files above; commit, push this branch, a draft PR. No merge (high-risk). No new dependency beyond the owner-approved `swtpm` Ubuntu package in CI. Independent check: the conductor's verifier, after this session.
5. **Limits:** one task; at most two repair cycles and two review rounds; the conductor's 90-minute session.

## What changed

- `rikuri_install.py`: after the stick's own check (`DAMAGED`) and before `lsblk`, `run` reads the TPM (`/sys/class/tpm/tpm0/tpm_version_major` must be `2` and `/dev/tpmrm0` must exist) and then the firmware's `SecureBoot` EFI variable (5 bytes, the last `1`). Either missing, wrong or unreadable stops with `NO_TPM` (exit 9) or `NO_SECURE_BOOT` (exit 10): "Nothing was erased", how to turn it on in the firmware, Enter powers off. Nothing is guessed: an `OSError` is a refusal.
- `install_test.py`: every VM uses `OVMF_CODE_4M.secboot.fd` and `OVMF_VARS_4M.ms.fd` (Ubuntu 24.04's `ovmf`, file list read 2026-12-07) with `-machine q35,smm=on` and the secure pflash; each machine gets a `swtpm` TPM 2.0 whose state folder (under `/tmp`, the only place Ubuntu's AppArmor profile for `swtpm` lets it write, profile read 2026-12-07) is reused by the disk-alone boot; swtpm's log is kept with the evidence. The erase case also requires the stick kernel's own `Secure boot enabled` line. New case "no TPM": Secure Boot on, no TPM device: the installer's `NO_TPM` words, no disk named or asked, Enter powers off, the disk has no block written.
- Runbook: keep CSM off, Secure Boot on and the TPM on; the two new stops in "When it stops". The old line "Do not change the firmware's settings: that is a decision still to make" is replaced, since the owner decided.
- Threat model §8: the owner's five answers, dated; T19's control now names PCR 7.

## Please confirm (mechanism beyond the owner's stated options)

1. **The installer also refuses when Secure Boot is off.** The owner's answer 4a covers only a missing TPM; answers 1a and 2 put Secure Boot on. Sealed to PCR 7 with Secure Boot off, any system the firmware starts would open the disk, so the protection the owner chose would not hold, silently. Undo: drop the second check in `run` and its stop row in the runbook.
2. **"Usable TPM" means TPM 2.0 with the kernel's resource manager (`/dev/tpmrm0`).** A TPM 1.2 is refused: systemd-cryptenroll's TPM enrolment needs 2.0.

## Risks and open points

- Resolved in CI at `7d1e6fc` (evidence log): `swtpm` under Ubuntu's AppArmor profile does accept QEMU's data channel. The erase case got past the installer's TPM check (no `NO_TPM` words in its console) and passed; only the "no TPM" case, which has no TPM device, printed them.
- Resolved in CI at `7d1e6fc`: Fedora's shim boots under OVMF with Microsoft's keys, from the stick and from the installed disk alone; both consoles show the kernel's `secureboot: Secure boot enabled`.
- `vm_drill.py` (the rollback drill) still boots without Secure Boot or a TPM; it moves with the LUKS step, when the disk needs the TPM to open.

## Evidence log

- Targeted tests, 2026-12-07, on the change: `SAFE_RUN_ALLOW_NO_NAMESPACE=1 scripts/quality/safe-run.sh python3 -m unittest discover -s image/tests`: `Ran 806 tests`, `OK` (`test_installer.py` 68 → 77 tests, `test_install_test.py` 32 → 45).
- The real `System` on this host (no TPM, no EFI), through `run` with only the stick's files stubbed (`$TMPDIR/s5probe.py`, run with `python3 -I` inside `safe-run.sh`):

  ```
  tpm_version -> OSError: [Errno 2] No such file or directory: '/sys/class/tpm/tpm0/tpm_version_major'
  tpm_device -> False
  secure_boot -> OSError: [Errno 2] No such file or directory: '/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c'
  Rikuri Node installer
  This machine has no TPM 2.0 the installer can use, or it is switched off. Rikuri Node needs it to lock its disk. Nothing was erased. To turn it on: [...]
  Press Enter to power off.
  (Enter)
  (power off)
  exit: 9
  ```

- Hand mutants (`mutate.sh`, one per call, the whole `image/tests` suite each): 23 mutants. 21 caught on the first run; 2 survived (`alone` started without the TPM; the "no TPM" case dropped from `main`), and two tests were added (`test_the_disk_alone_boots_with_the_installs_tpm`, `test_every_case_runs_no_tpm_included`), after which both were caught. Caught: the Secure Boot variable's length, value, type and binary read; `device is True`; version `== "2"`; each check removed; each `OSError` turned into a pass; exit codes 9 and 10 swapped; `/dev/tpmrm0` → `/dev/tpm0`; SMM off; secure pflash off; the TPM device replaced; erase booted without a TPM; the Secure Boot line check removed or its "disabled" half; the "no TPM" case given a TPM; `--terminate` dropped.
- `git diff --check`: no output. `scripts/quality/repo_hygiene.py` inside `safe-run.sh`: exit 0. The quality tools' own tests (`python3 -m unittest discover -s scripts/quality/tests` inside `safe-run.sh`): first run 1 failure, `test_workflows.Image.test_the_install_job_builds_the_serial_stick_and_installs_it`, which pins the install job's apt line; changed to expect `swtpm` (test-code change, reason: the owner approved `swtpm` for this test on 2026-12-07; the assertion stays exact, only the package list grows), then `Ran 209 tests`, `OK (skipped=6)`. The rest of the full gate (Rust steps, `ui.sh`) is not affected by this diff and is left to CI, the reference run; this host cannot run `ui.sh` (no Docker).
- The VM install test (the real entry point for the stick), CI only: **Pass** at `7d1e6fc6bd5147e95cb155c873deade91ad4b7b2`, run https://github.com/rikuripi/rikurinode/actions/runs/47739558339/job/146367998100 (job "Build the USB installer and install the node from it in a VM", success). Read 2026-12-07 with `gh run view 47739558339 -R rikuripi/rikurinode --job 146367998100 --log` (CLI-rendered, 1512 lines, sha256 `9b7a8d06aad8bf9c…`) and `gh run download 47739558339 -R rikuripi/rikurinode -n install-evidence`:

  ```
  - swtpm 0.7.3-0ubuntu5.24.04.1
  [install-test] case wrong number: pass
  [install-test] case no: pass
  [install-test] case no TPM: pass
  [install-test] case erase: pass
  ```

  In the evidence artifact, every console (`wrong-number`, `no`, `no-tpm`, `erase`, `erase-alone`) holds `secureboot: Secure boot enabled`; only `no-tpm-console.log` holds the installer's "no TPM 2.0 the installer can use" words; `erase-alone-console.log` (the installed disk booting alone, with the install's TPM state) shows the firmware's `ACPI: TPM2` table. The `dracut-install: ERROR: installing '/root'` lines are in the stick's build step, outside this diff, and that step succeeded.
- `Full gate (Ubuntu)` at `7d1e6fc`: **Pass**, https://github.com/rikuripi/rikurinode/actions/runs/47739558343/job/146367373556 (observed with `gh pr checks 194`). The rollback drill job and the guard and quality-tool tests (py3.9, py3.12) also passed.

## Independent verification

- Round 1, 2026-12-07, at `7d1e6fc6bd5147e95cb155c873deade91ad4b7b2` (base `630dbb1`): **PASS**, reviewer `openai-codex/gpt-5.6-sol` (one-shot Hermes process run by the conductor). Report: `/home/hermes/reviews/rikurinode/pr194-7d1e6fc6b-r1.md` (outside git). Important: none. Its own hand mutants: no survivors.
- Nit (Compliance): BUILD-PROCEDURE asks a high-risk record for a separate Plan and an "I will know this works when…" entry; this record has only the Task Contract's "Done when". Disposition: accepted, not changed here: "Done when" is that acceptance statement and the verifier found the boundary clear; a plan written after the build would be after the fact. Future high-risk records carry both entries before the build.
- Rounds used: 1 of 2 review rounds, 0 of 2 repair cycles. These closing edits (this section, the status line, the two resolved risks, the CI evidence) are documentation only, after the reviewed head.
