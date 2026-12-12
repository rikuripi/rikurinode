# Build Record — the setup screen is the first thing the node's monitor shows (tty1)

| | |
|---|---|
| **Date** | 2026-12-12 |
| **Author / session** | Claude (Hermes conductor, unattended build session) |
| **Branch** | `image/setup-screen-tty1` from `origin/main` at `8bd448e` (worktree `~/wt/rikurinode-setup-screen-tty1`); PR #221 |
| **Commits** | see the evidence log |
| **Status** | Verifier round 2 PASS at `9c73e0e`; CI green there, VM drill included; PR #221 ready for review, waiting for the owner's merge (high-risk) |
| **Change type** | feature (image and console) |

## Task Contract

1. **Outcome:** after the installed node starts, its monitor shows the setup screen by itself (address, CA fingerprint, "Enter for a claim code", "type JOIN to join your household"), with no Ctrl+Alt+F2 and no login prompt nobody can use; the installer's last screen says so in one line.
2. **Scope:** owner directive 11 (2026-12-11), done as its own task right after household task 3 (PR #220, merged 2026-12-12T16:34:11Z). High-risk (image and console; the owner merges). Files:
   - `image/rootfs/usr/lib/systemd/system/rikuri-claim-screen.service`: `TTYPath=/dev/tty1`;
   - `image/rootfs/usr/lib/systemd/system/{getty,autovt,kmsconvt}@tty1.service`: masked (links to `/dev/null`), so no login takes tty1 (the kmscon lesson, `2026-11-04-installer-kmscon.md`); the tty2 masks stay, so no login appears where the old instructions pointed either (the directive: no way to a console login is added; none exists today);
   - `image/check_image_root.py` and its tests; `image/drill/vm_drill.py` (reads `/dev/vcs1`, and checks in a real boot that no login service started on tty1) and its tests;
   - `image/installer/rikuri_install.py`: the INSTALLED message gains one line; its test;
   - every text that sends the owner to Ctrl+Alt+F2 (the screen's own footer, the daemon's messages, greenboot's, the web pages' hints, README, `docs/runbooks/install-node.md`), changed to "the node's screen";
   - `docs/architecture/household-https-plan.md` §8: task 3's row marked merged.
   - **Not included:** the two lines the directive's "one page" also names that the screen does not show today, `rikurisetup.local` and the node key's fingerprint, unless this session's budget allows them (see "Not done" at the end, which says which); the device-class measurement; tasks 4 to 6.
3. **Done when:** red tests first (`image/tests`, the console's Rust tests) and then green; the image root check refuses a claim screen on another tty and a tty1 login not masked; CI's OS image workflow on the PR boots the image in a VM and shows the claim screen running on tty1 with the node's address in `/dev/vcs1` and no login service started on tty1; the local full gate passes; `Full gate (Ubuntu)` on the PR.
4. **Authority:** files above; the repo's quality scripts, Docker only through them; Git on this branch, push, a draft PR. No new dependency. The verifier runs afterwards, by the conductor.
5. **Limits:** one task; at most two repair cycles and two review rounds; 90 minutes this session.

## 0. Intent

- [x] Problem (owner, 2026-12-11, directive 11): "the node's setup screen must be what the monitor shows by itself after the installed node starts: no Ctrl+Alt+F2. Today tty1 shows a login prompt nobody can use and the claim screen is on tty2."
- [x] Owner approved the intent: directive 11, "do it as its own task right after household task 3".

## Evidence log

- **Red** (`8aa8f3c`, tests only; `SAFE_RUN_ALLOW_NO_NAMESPACE=1 scripts/quality/safe-run.sh`, this server has no live node):
  - `python3 -m unittest test_vm_drill`: `Ran 252 tests` `FAILED (failures=52, errors=1)` (the case renamed "the claim screen on tty1, with no login there", `screen_is_the_monitors` missing, `/dev/vcs1` not read);
  - `test_check_image_root`: `Ran 193 tests` `FAILED (failures=2, errors=4)` (`TTYPath` still tty2, `SCREEN_TTY_MASKS` missing, the tty1 masks absent from `image/rootfs`);
  - `test_installer`: `Ran 102 tests` `FAILED (failures=1)` (no line on what the screen shows);
  - `test_greenboot_control_plane`: `Ran 30 tests` `FAILED (failures=2)` (greenboot still says Ctrl+Alt+F2);
  - `test_no_console_switch_hint` (new): `Ran 2 tests` `FAILED (failures=1)`, listing every shipped `Ctrl+Alt+F` line;
  - `cargo test -p rikuri-control --lib console::`: `40 passed; 2 failed` (`every_screen_is_plain_ascii_...` and `the_left_and_failed_screens_...` panicked at the new `!text.contains("Ctrl+Alt")`); `--test identity`: `1 passed; 1 failed` (`identity.rs:58`, the plain answer still says Ctrl+Alt+F2).
- **Fix** (`8b96302`): the unit's `TTYPath=/dev/tty1`; `getty@`, `autovt@`, `kmsconvt@tty1.service` masked as links to `/dev/null` in `image/rootfs` (tty2's stay); `check_image_root.py` requires tty1 and the six masks (`SCREEN_TTY_MASKS`); `vm_drill.py` reads `/dev/vcs1` and, in the same case, requires `/sys/class/tty/tty0/active` to be `tty1` and `systemctl is-active` of the three tty1 logins to be `inactive` three times, keeping both readings in `02-control-plane.out`; the screen's footer "Ctrl+Alt+F1 returns to the login screen" removed (there is nothing to return to); the daemon's plain answers, its log lines, greenboot's messages, the pages' hints (`secure.check1` replaces the two keys around a `<kbd>`), README and `install-node.md` say "the node's screen"; the installer's INSTALLED gains "Once it has started, its screen shows everything needed to set it up."
- **Test changes after the red commit, and why:** `console.rs`'s test `every_screen_is_plain_ascii_that_fits_eighty_columns_and_says_how_to_go_back` renamed without `_and_says_how_to_go_back` (the screen no longer says how to go back; its assertions are unchanged from the red commit); `test_vm_drill.py`'s `CP_JOURNAL` fixture holds the daemon's log line, which this change rewords, so it follows the new words (the check it feeds looks only for "claim code armed and not shown", unchanged).
- **Green:** `image/tests` (`python3 -m unittest discover -s . -p 'test_*.py'` in `safe-run.sh`): `Ran 883 tests` `OK`; `cargo test --locked --offline -p rikuri-control` in `safe-run.sh`: every binary `test result: ok`, the lib `389 passed; 0 failed`; `cargo fmt --all --check`: clean.
- **Hand mutants, 12 of 12 caught** (`mutate.sh`, the script at `$TMPDIR/mutants-tty1.sh`, each against the test file that owns it): the drill without the active-VT check; without the login check; with only the first three login lines read; with the monitor check left out of the case; accepting a screen on tty2; reading `/dev/vcs2`; the image check without tty1's masks; without kmscon's; accepting `TTYPath=/dev/tty2`; the shipped unit back on tty2; the installer without its new line; greenboot's old hint back.
- **The real binary** (`$TMPDIR/tty1-run.sh`, the gate's debug build of `8b96302`): the daemon started on a fresh scratch state folder on loopback ports (18443, 18080), then `rikuri-control-plane claim-screen` on the same folder with one Enter piped in. Exit 0. Both drawings (the prompt, then the code) show `Address:  http://<this server's address>`, the certificate fingerprint, "Press Enter to show a claim code" and "type JOIN", and end with no footer; `Ctrl+Alt` lines in the whole output: `0`. The daemon's journal line: `claim code armed and not shown: press Enter on the claim screen at the node (the node's screen) for a code to use; it replaces this one`. Which console the unit puts this on is the VM drill's to prove (above).
- **Local full gate** (`RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh` at `8b96302` plus this record, this server with Docker and user namespaces): `full-gate: all 11 steps passed`, exit 0 (step 11 warned that no token was set to read the advisory audit's age; it never fails the gate).
- **Not done in this task (the directive's "one page"):** the screen does not show `rikurisetup.local` or the node key's fingerprint. Proposed as the next task (plan row 3b says so); nothing on the screen or in the docs claims them.
- **Noted, not changed:** `control-plane/.cargo/mutants.toml` keeps a comment "run by its unit on tty2" on the claim screen's exclusion; that file is a control pinned by `scripts/quality/tests/test_workflows.py`, so its comment is left for the owner (backlog).
- **Not yet proven here:** the image booted with this change. CI's OS image workflow runs the VM drill on this PR: its "the claim screen on tty1, with no login there" and "the claim screen shows the node's address" cases are the real-boot proof, and the install test shows the new INSTALLED text on the stick's console. On the N150 (the owner's): the monitor shows the screen after the start.

## Repair 1 (verifier round 1, `1aacd81`, openai-codex/gpt-5.6-sol: FAIL)

Report: `~/reviews/rikurinode/pr221-1aacd81c1-r1.md`. Repairs used: 1 of 2; review rounds used: 1 of 2.

- **Finding 1 (Important), fixed.** CI's OS image run 49004585515 on `1aacd81`: `vm-drill: FAIL the claim screen on tty1, with no login there: ActiveState=active; SubState=running; TTYPath=/dev/tty1; User=rikuri-control; the monitor's console: 'tty1'; getty, autovt, kmscon on tty1: ''`. It was the only failing case of that run. Cause: with all three login units inactive, `systemctl is-active` exits non-zero, and `Drill.vm()` returns `None` for a non-zero exit, so the check never saw the three `inactive` lines. The stand-in drill in `test_vm_drill.py` returned its answers whatever the exit was, so the unit tests could not see this. The same run shows the monitor's console is `tty1` and the screen runs on `/dev/tty1` as `rikuri-control`.
  - **Red** (`d37100d`, tests only): a new test, `test_no_login_on_tty1_is_read_through_vm_although_systemctl_exits_non_zero`, runs `TTY1_LOGINS` in a real `sh` through the real `Drill.vm()` (only `run()` swapped, to run locally rather than over SSH), with a `systemctl` stand-in that prints one state per unit and exits 3 unless one is active, as systemctl does. `LOGINS_NONE` and the parser cases gain the `rc=` line. `safe-run.sh python3 -m unittest image.tests.test_vm_drill.ControlPlaneReads`: `Ran 17 tests` `FAILED (failures=2)`, the new test and the parser test, both `AssertionError: False is not true`.
  - **Fix** (`d0d999b`): `TTY1_LOGINS` adds `; echo "rc=$?"` (the form `AUTOLOGIN` and `CASE3B_SEARCH` already use), so the command exits 0 and its output reaches the check; `screen_is_the_monitors` now requires exactly three `inactive` lines and a non-zero `rc=` line (an `rc=0` means systemctl says one is active). A failed SSH still exits 255 and reads as `None`, which fails the check.
  - **Test change after the fix, and why** (`d49c35f`): the case list in `test_each_failure_fails_its_own_case` still keyed the getty-took-tty1 answer on the old command text. After the fix it no longer matched, so the case was not exercised at all and the test failed (`True is not false`). It now keys on `d.TTY1_LOGINS`, gives `rc=0`, and adds one case where the answer cannot be read (`None`). Nothing was loosened.
  - **The same class of bug elsewhere:** the other `systemctl is-active` reads (`wait_up`, the boot-cause unit) wait for `active`, which exits 0, so they are not affected. `AUTOLOGIN` and `CASE3B_SEARCH` already add the exit as a line.
  - **Green:** `safe-run.sh python3 -m unittest image/tests/test_vm_drill.py`: `Ran 253 tests` `OK`.
  - **Hand mutants, 6 of 6 caught** (`mutate.sh`, `$TMPDIR/mut-r1.sh`, against `test_vm_drill`): no `rc=` line added; `true` in place of the `echo` (exit 0, no line); `rc=0` accepted; any line count; the `rc=` line not checked; the three `inactive` lines not checked.
  - **Deterministic check added:** the new test runs the drill's command and `vm()`'s exit rule together, so a drill command whose expected output comes with a non-zero exit now fails locally. CI's VM drill no longer has to be the first place this is seen.
  - **Not yet proven here:** the repaired check in a real boot. CI's OS image workflow on the repaired head is that proof.
  - **Local full gate** (`RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh` at `d49c35f` plus this record's Status line, this server with Docker and user namespaces): `full-gate: all 11 steps passed`, exit 0 (step 11 warned that no token was set to read the advisory audit's age; it never fails the gate).

## Verifier round 2 (`9c73e0e`, openai-codex/gpt-5.6-sol: PASS)

Report: `~/reviews/rikurinode/pr221-9c73e0ed2-r2.md`. Repairs used: 1 of 2; review rounds used: 2 of 2.

- **Finding 1:** corrected. The reviewer read CI's OS image run 49009673922 on `9c73e0e`: `vm-drill: PASS the claim screen on tty1, with no login there: ActiveState=active; SubState=running; TTYPath=/dev/tty1; User=rikuri-control; the monitor's console: 'tty1'; getty, autovt, kmscon on tty1: 'inactive inactive inactive rc=3'` and `vm-drill: PASS the claim screen shows the node's address: tty1 shows 'Address:  http://10.0.2.15'`. That is the real-boot proof the earlier "Not yet proven here" items waited for.
- The reviewer also ran four mutants of the correction lines in a scratch archive; all were caught. Local `cargo mutants` is not installed on this server; CI's `Rust mutants (changed lines)` passed on `9c73e0e`.
- **Open Important findings:** none. **Nits:** none in round 1 or round 2.
- **CI on `9c73e0e`** (`gh pr checks 221`): `Full gate (Ubuntu)` pass (run 49009673844); `Boot the image in a VM and run the rollback drill` pass, `Build the USB installer and install the node from it in a VM` pass, `Build and check the OS image` pass (run 49009673922); `Rust mutants (changed lines)` pass; the guard and quality-tool tests pass.
- **Still the owner's:** the merge (high-risk), and the N150 check that its monitor shows the screen after the start. The screen's `rikurisetup.local` line and the node key's fingerprint are the proposed next task.
