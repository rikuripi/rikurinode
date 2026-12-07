# Build Record — the rollback drill's first-boot unlock wait reads a garbled console

| | |
|---|---|
| **Date** | 2026-12-07 |
| **Author / session** | Claude (Opus 5.5), unattended builder under the Hermes conductor on the owner's agent server `srv2208811` |
| **Branch** | `stage1/drill-passphrase-wait`, from `main` at `6dd8125`; worktree `/home/hermes/wt/rikurinode-drill-passphrase-wait` |
| **Commits** | (filled at close-out) |
| **Status** | IN PROGRESS |
| **Change type** | fix (test tooling: the VM rollback drill) |

## Task Contract

1. **Outcome:** the rollback drill's first boot no longer fails at random after it types the recovery passphrase, so the OS image workflow's drill result means what it says.
2. **Scope:** high-risk, as the owner set it (owner, 2026-12-07: "a small high-risk follow-up PR that finds and fixes the intermittent cause"; the drill is the evidence behind the LUKS unlock path). Files: `image/drill/vm_drill.py` (the prompt and unlock patterns, and how the serial log is read for them), `image/tests/test_vm_drill.py`, this record. Not included: the installer, the image, the kernel command line, the workflows, S5 step 4, the two-minute wait itself.
3. **Done when:** a test made from the failing run's own serial log fails on `main` and passes with the fix; the drill's unit tests and the image tests pass; the local gate passes; the OS image workflow's rollback drill passes on the PR head, more than once (workflow reruns).
4. **Authority:** the owner's standing directive 1 (2026-12-07); branch, commits, push, draft PR, CI reruns of the PR's own workflow. The independent verifier is required (high-risk); the conductor runs it. The owner merges.
5. **Limits:** one task; at most two repair cycles and two review rounds; the session's 87-minute budget.

## Diagnosis (reproduced from the failing run's evidence)

Owner directive 1 (2026-12-07): main's OS image run at `6dd8125` (run 47918121551) was still running when this started; the cause was found from PR #197's failing run instead.

- Failing run 47912483217 (head `d51cfee`, job 146954599859): `vm-drill: FAIL drill: timed out after 120s waiting for the volume to open after the typed passphrase`.
- Its `drill-evidence/serial-1.log` shows the volume **did** open, four seconds after the typing: line 790 `Password query on /dev/ttyS0 finished successfully`, line 811 systemd's `Finished` line for `systemd-cryptsetup@luks…`, and the boot then ran to greenboot's success (`99-post-mortem.out`: `boot_success=1`, `/var` on `luks-2f9d5042…`).
- The drill missed it because the serial console interleaves systemd's status output with the kernel's copy of the journal, and both copies of the line came out garbled. Exact bytes (`cat -A`):
  - kernel copy: `Finish[   11.297718] systemd[1]: Finished  systemd-cryptsetup@luks\x2d…` (two spaces after `Finished`);
  - status copy: `ed ^[[0;1;39msystemd-cryptsetup@luks…` (an ANSI colour code between the words, the `Finish` half earlier on the previous line).
  The pattern `UNLOCKED = re.compile(r"Finished systemd-cryptsetup@")` needs exactly one space, so neither copy matched. At `8100f42` (run 47909110244) the same code passed because the kernel copy came out clean that time.
- The same log shows characters lost outright (line 947: `systeeed target initrd-root-device.target`), so no single line can be relied on.

Class: the drill matches a single exact line on a serial console that interleaves two writers and drops characters. Siblings: `PASSPHRASE_PROMPT` (same console, same exposure); `trigger_stopped` (line ~2308) reads later starts' consoles, which have no typing; checked in the sweep below.

## Plan

- Read the console for these patterns with ANSI escape sequences removed and any run of whitespace accepted between words.
- Accept more than one independent sign that the volume opened: systemd's `Finished systemd-cryptsetup@…` and `Reached target initrd-root-device.target` (the root file system lives inside the volume, so the initrd finds its root device only once the volume is open). Each appears twice (status line and kernel copy), so four chances instead of two. Not accepted: `cryptsetup.target` (reached even when the unit fails) and the password agent's `finished successfully` (also printed for a wrong passphrase).
- Red test: the failing run's own bytes (lines 805–830 of its `serial-1.log`, escapes kept) as a fixture; it must be seen as unlocked. Negative tests: the 8-of-72 run's log (47777643583, the volume never opened) must not.

## Evidence log

(filled as the work happens)
