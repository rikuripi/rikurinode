# Build Record — the rollback drill's first-boot unlock wait reads a garbled console

| | |
|---|---|
| **Date** | 2026-12-07 |
| **Author / session** | Claude (Opus 5.5), unattended builder under the Hermes conductor on the owner's agent server `srv2208811` |
| **Branch** | `stage1/drill-passphrase-wait`, from `main` at `6dd8125`; worktree `/home/hermes/wt/rikurinode-drill-passphrase-wait` |
| **Commits** | 68eb8d3 (red tests), 8215bf8 (fix), 2a88a28 (reuse `it.clean`), then this record |
| **Status** | PR #199 (draft), waiting for the verifier and the owner's merge |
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
- Red test: the failing run's own bytes (lines 786, 811, 812, 829 and 830 of its `serial-1.log`, escapes kept) as a fixture; it must be seen as unlocked. Negative tests: lines from the 8-of-72 run (47777643583, the volume never opened) and lines that also appear when the unlock fails must not.
- Escapes are removed with the install test's own `clean()` (`image/drill/install_test.py`, imported by the drill as `it`), not a second stripper (an intermediate commit, 8215bf8, had one; 2a88a28 replaced it).

## Evidence log

All local runs on `srv2208811`, worktree `/home/hermes/wt/rikurinode-drill-passphrase-wait`, through `scripts/quality/safe-run.sh` (user namespaces available on this host).

1. **Main first (owner directive 1).** Main's OS image run at `6dd8125`, run 47918121551: **Pass**, rollback drill job 146975062509 passed in 15m22s, install job passed. So this is the "drill passes on main" branch of the directive: a small follow-up PR that finds and fixes the intermittent cause.
2. **Fixture is the real bytes.** A scratch script imported the test module and compared `TypePassphrase.RUN_47912483217` with lines 786, 811, 812, 829, 830 of run 47912483217's `drill-evidence/serial-1.log`: `fixture == run 47912483217 serial-1.log lines 786,811,812,829,830: True`.
3. **Red run, commit 68eb8d3** (tests only, code as on main): `python3 -m unittest test_vm_drill.TypePassphrase` → `Ran 8 tests … FAILED (failures=6)`. Failing, as assertions: `test_the_volume_opened_in_ci_run_47912483217` ("run 47912483217's volume opened, the drill said: timed out after 0s waiting for the volume to open after the typed passphrase"), `test_each_sign_of_the_open_volume_is_enough_alone` (3 subtests), `test_the_prompt` (2 new subtests: doubled space, colour code). `test_lines_that_do_not_say_the_volume_opened` passes on main too, as it should: it guards against loosening.
4. **Green, commit 2a88a28:** `python3 -m unittest test_vm_drill` → `Ran 251 tests in 30.162s OK`.
5. **Replay over real CI logs** (scratch script; old pattern on the raw log, new patterns on `it.clean()` of it):

   ```
   fail (47912483217)  prompt=True old-unlock=False new-unlock=True signs=3
   r47777643583        prompt=True old-unlock=False new-unlock=False signs=0   (8 of 72 characters; never opened)
   r47781676575        prompt=True old-unlock=True  new-unlock=True signs=24
   r47785956761        prompt=True old-unlock=True  new-unlock=True signs=22
   r47909110244        prompt=True old-unlock=True  new-unlock=True signs=24   (8100f42, passed)
   r47918121551        prompt=True old-unlock=True  new-unlock=True signs=23   (main 6dd8125, passed)
   ```

   (`serial-1.log` holds every boot of the VM's first start, hence 22–24 signs where the drill went on; run 47912483217 stopped after the first boot, and one of its four copies was too garbled even for the new pattern, three matched.)
6. **Hand mutants** (`mutate.sh`, one at a time, file restored after each; command `python3 -m unittest test_vm_drill.TypePassphrase` in `safe-run.sh`): all 9 **CAUGHT**: M1 one space again in `Finished\s+`; M2 the second sign removed; M3 escapes kept for the unlock search; M4 escapes kept for the prompt search; M5 prompt with single spaces; M6 `cryptsetup.target` as a sign; M7 any `target initrd-root-device` line (catches `Stopped target`); M8 any `systemd-cryptsetup@` line; M9 the agent's `finished successfully` as a sign.
7. **Local full gate at 2a88a28:** `RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh` → `full-gate: all 11 steps passed`, exit 0 (guard 91 OK, quality tools 209 OK, image tests 867 OK, UI build and render tests in Docker, Rust fmt/clippy/test/deny; the advisory-age step only warned: no token on this host). An earlier run at 8215bf8 failed in step 3 with source-inspection tests in `test_vm_drill.py` because the file was being edited while the run read it; the rerun on the committed tree passed. CI's `Full gate (Ubuntu)` stays the authority.
8. **CI, the drill on the fix, two independent runs, both Pass:**
   - PR run 47922366113 at `2a88a28` (pull_request): rollback drill job 146990174045 **pass**, install job **pass**; the log shows `vm-drill: typed the recovery passphrase at the first boot's prompt; the volume opened` at 21:28:50Z, then `PASS sealed in the VM`, `PASS first boot`, and every later case.
   - Dispatch run 47921088385 at `8215bf8` (workflow_dispatch; same patterns, a second escape stripper that 2a88a28 replaced by `it.clean`): rollback drill job 146985726764 **pass** (17m7s), install job **pass**; same `typed … the volume opened` line at 21:23:17Z.
   - `Full gate (Ubuntu)` at `2a88a28`: **pass** (run 47922366098).
   - Still running at handoff: dispatch run 47922352033 at `2a88a28`, and the PR run on this record's commit (the final head). Two runs cannot prove an intermittent fault gone for good; what they add to the unit evidence is that the new patterns see the real unlock on the real console. The failing run's own bytes are the regression test.

## Verdict

Not yet reviewed: the independent verifier runs after the handoff (high-risk). Repairs used: none; review rounds used: none.

## Sweep

- `PASSPHRASE_PROMPT`: same console, same exposure; fixed with the same reading (tests in `test_the_prompt`).
- `TRIGGER_STOPPED` (`Stopped [^\n]*Greenboot Rollback trigger`): already spans colour codes and anything else on the line; it reads later starts' consoles. Its words could in principle also be garbled; no failure of it is on record, so it is left as is and noted for the backlog rather than changed here.
- `install_test.py` already reads its console with `clean()` and `\s+` (`GREENBOOT_OK`), the approach this change adopts.

## Lesson (a check that catches it again)

A console pattern in the drill is tested against the real garbled bytes of a CI run, not only clean lines: the fixture in `TypePassphrase.RUN_47912483217` stays as that regression test.
