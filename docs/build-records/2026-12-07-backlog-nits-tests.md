# Build Record — backlog nits: tests that kill the surviving mutants of 2026-11-20..24

| | |
|---|---|
| **Date** | 2026-12-07 |
| **Author / session** | Claude (Opus 5.5), unattended Hermes conductor session (build phase) on the owner's agent server `srv2208811` |
| **Branch** | `stage1/backlog-nits`, from `main` at `d14c9b8`; worktree `/home/hermes/wt/rikurinode-backlog-nits` |
| **Commits** | `34470b7` (contract), `54565a1` (tests), `7298c0c` (evidence), `015a9a9` (PR number), the verdict entry below; PR #192 |
| **Status** | Done: verifier PASS at `015a9a9`, `Full gate (Ubuntu)` green; the agent merges it under AGENTS.md §6 (routine) once the gate is green on the final head |
| **Change type** | tests only (OS image checks' tests, the drill's tests, `greenboot-unapplied-update`'s tests) |

## Intent: the owner's words

- Owner, 2026-12-06 (answer 5 to the conductor's batched question): "do the cleanup", the backlog-nits cleanup task: verifier nits left in the 2026-11-20 to 11-24 Build Records, tests and wording only; routine, so the agent may merge it itself under AGENTS.md §6 if every condition holds. Recorded by the conductor as standing directive 1, "cleanup first".

## What exists

The 2026-11-20 to 11-24 Build Records leave these verifier nits as backlog. Each is a mutant that survives every test, on code that is right as it is; each can be closed with a test alone:

1. `docs/build-records/2026-11-21-boot-counter-pattern-suffix.md`, Minor 1: `DEPLOYMENT`'s (and `OSTREE_CHECKSUM`'s) checksum class without digits, and the stateroot's first character without digits, survive: every `note`/`arm` test's checksum is `d` × 64 and every stateroot starts with a letter.
2. `docs/build-records/2026-11-24-sshd-off-by-default.md`, nit 2: in `preset_decisions` and `check_sshd_off`, `ignore` dropped from the verbs (the test named "disables or ignores" has no `ignore` case), `len(words) < 2` as `< 1`, and the finding for a linked preset file other than the image's, survive.
3. `docs/build-records/2026-11-21-grubenv-flush.md`, Minor 1: `hit is None or` in `check_grubenv_flush` survives (no linked-wants-folder test, which `BootCounter` has); `flushed != 0` as `> 0` in `greenboot-unapplied-update`'s `edit_grubenv` survives (a flush killed by a signal, a negative exit, would go unlogged).
4. `docs/build-records/2026-11-22-case3b-own-flush-failure.md`, Minor 1: `case3b_result`'s FAILED check on the first line of `said` only survives: no test has another line before the `FAILED` one.
5. `docs/build-records/2026-11-22-case3b-assigned-once.md`, Minor: a `ResourceWarning` from an unclosed file in `test_the_case_s_journal_search_holds_both`. The same `open(...).read()` form is in one more test of that file (line 599), fixed with it.

Not taken here (not tests or wording, or equivalent): the code changes the records propose (`note` refusing a cancelled update, a page-side refusal of the power state, the sshd check reading more folders, aliases, drop-ins, a linked `.wants` folder as a finding), the owner's choice N1, and the survivors the verifiers called equivalent (`0 <= since`, `BOOT_ID_FORM`, `ends[0]`, `re.search`).

## Task Contract

1. **Outcome:** each of the five nits above is closed: the mutant it names now fails the image tests, and the tests no longer leave a file open.
2. **Scope:** routine (BUILD-PROCEDURE "Risk tiers": tests; no behaviour change). Files: `image/tests/test_greenboot_unapplied_update.py`, `image/tests/test_check_image_root.py`, `image/tests/test_vm_drill.py`, this record. **Not included:** any change to `image/check_image_root.py`, `image/drill/vm_drill.py`, `image/rootfs/**`, the gate, CI or the controls; the items listed as not taken above.
3. **Done when:**
   - `python3 -m unittest discover -s image/tests -p 'test_*.py'` passes through `safe-run.sh` on the change;
   - each named mutant, applied by `mutate.sh` to the code as it is, makes the new tests fail, and the tests pass again once it is restored (output in the evidence log);
   - `Full gate (Ubuntu)` green on the PR's head; one verifier pass with no open Important finding.
4. **Authority:** the three test files and this record; the local gate's steps this host can run (AGENTS.md "On a host with no live node"); commit, push this branch, a draft PR; merge under AGENTS.md §6 only if every condition holds. No network beyond GitHub. The independent check is required (code-adjacent change on high-risk code's tests) and is run by the conductor, not by this session.
5. **Limits:** one task; at most two repair cycles and two review rounds. Time budget: the conductor's 90 minutes for this session.

## Evidence log

### Contract, `34470b7`

- This record's Task Contract, committed before any test edit.

### The defect, reproduced on `main` (`d14c9b8`)

- Nit 5, run on the unchanged tree (`SAFE_RUN_ALLOW_NO_NAMESPACE=1 scripts/quality/safe-run.sh python3 -W error::ResourceWarning -m unittest discover -s image/tests -p 'test_*.py'`): `Ran 779 tests … OK`, with two `ResourceWarning: unclosed file <_io.TextIOWrapper name='…/image/tests/../rootfs/usr/libexec/rikuri/greenboot-unapplied-update' …>`, from `test_vm_drill.py` line 3048 (`test_the_case_s_journal_search_holds_both`) and line 600 (`test_case_3b_s_write_is_python_that_calls_the_node_s_function`).
- Nits 1 to 4: each mutant below SURVIVED the tests of `main` (table). There is no red commit: the code is right and no test can fail on it; the missing tests are the defect, so the red run is each mutant surviving the old tests, recorded here (AGENTS.md §5, "where that is impractical").

### The tests

- `image/tests/test_greenboot_unapplied_update.py`:
  - `Arm.test_a_note_and_its_arm_for_any_stateroot_and_serial`: now two subtests, the existing case (`Fedora_IoT-2.x`, `d` × 64, serial 12) unchanged and a second one (stateroot `9fedora`, checksum `0123456789abcdef` × 4, serial 0). **Reason:** nit 1; the existing case's every assertion kept, in a loop; stricter, nothing loosened.
  - New `Run.test_a_flush_killed_by_a_signal_is_logged`: the flush exits `-9`; the write's result is kept and `FAILED to write grubenv's journal home (exit -9)` is logged. **Reason:** nit 3, second half.
- `image/tests/test_check_image_root.py`:
  - `SshdOff.test_an_earlier_preset_that_disables_or_ignores_it_still_needs_the_image_s`: now two subtests, `disable` (the existing case, unchanged) and `ignore`, which its name already promised. **Reason:** nit 2; stricter.
  - New `SshdOff.test_a_linked_preset_file_is_a_finding` and `SshdOff.test_a_line_of_one_word_is_skipped`. **Reason:** nit 2.
  - New `GrubenvFlush.test_a_linked_wants_folder`, the same shape as `BootCounter`'s. **Reason:** nit 3, first half.
- `image/tests/test_vm_drill.py`:
  - New `Case3b.test_a_failed_line_after_another_line_fails`: another line before the `FAILED` one; asserts the `no FAILED line from the node's write: False` detail, so no other condition hides it. **Reason:** nit 4.
  - Two `source = open(…).read()` replaced by `with open(…) as f: source = f.read()`. **Reason:** nit 5; the same assertions on the same text.
- No code, gate, CI or control file changed (`git diff --stat origin/main` lists the three test files and this record).

### After the change

- The same command, `-W error::ResourceWarning`: `Ran 784 tests … OK`, rc 0, no `ResourceWarning` (five new tests; the two new subtests are inside existing tests).

### Mutants: the tests of `main` against this change's

`$TMPDIR/nits-mutants.sh`: for each mutant, `mutate.sh` (the rikuri-verifier skill's: exact text replaced once, file restored after) runs `python3 -m unittest discover -s image/tests -p 'test_*.py'` through `safe-run.sh`, once in a copy of `origin/main` (`git archive origin/main`) and once in this worktree. Output, verbatim:

```
base tests, no mutant: rc=0
new tests, no mutant: rc=0
base tests | M1 DEPLOYMENT checksum without digits: SURVIVED
new tests | M1 DEPLOYMENT checksum without digits: CAUGHT
base tests | M2 OSTREE_CHECKSUM without digits: SURVIVED
new tests | M2 OSTREE_CHECKSUM without digits: CAUGHT
base tests | M3 STATEROOT first char without digits: SURVIVED
new tests | M3 STATEROOT first char without digits: CAUGHT
base tests | M4 DEPLOYMENT stateroot first char without digits: SURVIVED
new tests | M4 DEPLOYMENT stateroot first char without digits: CAUGHT
base tests | M5 flushed != 0 as > 0: SURVIVED
new tests | M5 flushed != 0 as > 0: CAUGHT
base tests | M6 ignore dropped from the verbs: SURVIVED
new tests | M6 ignore dropped from the verbs: CAUGHT
base tests | M7 len(words) < 2 as < 1: SURVIVED
new tests | M7 len(words) < 2 as < 1: CAUGHT
base tests | M8 linked preset file finding dropped: SURVIVED
new tests | M8 linked preset file finding dropped: CAUGHT
base tests | M9 hit is None dropped (grubenv flush): SURVIVED
new tests | M9 hit is None dropped (grubenv flush): CAUGHT
base tests, no mutant: rc=0
new tests, no mutant: rc=0
base tests | M10 FAILED checked on the first line only: SURVIVED
new tests | M10 FAILED checked on the first line only: CAUGHT
mutants done
```

(The no-mutant line prints twice: the script's `sed` edit inserted it before both `M1` and `M10`; harmless.) The mutants, each an exact text replaced once:

| | File | Old | New |
|---|---|---|---|
| M1 | `greenboot-unapplied-update` | `deploy/[0-9a-f]{64}` | `deploy/[a-f]{64}` |
| M2 | same | `OSTREE_CHECKSUM = re.compile(r"[0-9a-f]{64}")` | `… r"[a-f]{64}")` |
| M3 | same | `STATEROOT = re.compile(r"[A-Za-z0-9][` | `… r"[A-Za-z][` |
| M4 | same | `ostree/deploy/[A-Za-z0-9][` | `ostree/deploy/[A-Za-z][` |
| M5 | same | `if flushed != 0:` | `if flushed > 0:` |
| M6 | `check_image_root.py` | `("enable", "disable", "ignore")` | `("enable", "disable")` |
| M7 | same | `len(words) < 2` | `len(words) < 1` |
| M8 | same | the `found.append("%s: a link, or not a regular file: systemd would read it, …")` call | `pass` |
| M9 | same | `if hit is None or not os.path.islink(wants):` (before the `GRUBENV_FLUSH_WANTS` finding) | `if not os.path.islink(wants):` |
| M10 | `vm_drill.py` | `… for line in lines)` in `clean` | `… for line in lines[:1])` |

After the run, `git status` shows only the three test files and this record changed: every mutant was restored.

### The local gate, on this host (no live node; AGENTS.md "On a host with no live node")

- `git diff --check`: clean.
- `SAFE_RUN_ALLOW_NO_NAMESPACE=1 scripts/quality/full-gate.sh` on the change (tests uncommitted at the time, the same content as committed): steps 1 to 7 **Pass** (the guard tests `Ran 91 tests … OK`; the quality tools' `Ran 209 tests … OK (skipped=6)`; the image tests `Ran 784 tests … OK`; hygiene; shell lint; whitespace; the secret scan, `838 commits scanned … no leaks found`). It stops at step 8, as expected here: `ui.sh: starts containers; it runs in CI`.
- Steps 9 and 10 (the Rust steps): **Not run locally.** This change touches no Rust, UI or file they read; CI is the reference run. This is not a full-gate pass.
- `Full gate (Ubuntu)` on the PR: see "CI and the independent check" below.

### A check that would catch nit 5 again

- Not added: running the image tests under `-W error::ResourceWarning` in the gate is a change to `full-gate.sh`, a control (AGENTS.md §2). Noted for the backlog as its own task.

### CI and the independent check

- `Full gate (Ubuntu)` at `015a9a9`: **Pass** (4m0s), https://github.com/rikuripi/rikurinode/actions/runs/47721591043/job/146310308125. The image workflow's jobs (build and check the image, the VM rollback drill, the USB installer install) also passed on that head (run 47721591039).
- Verifier, round 1 of 2, run by the conductor in a separate process (`openai-codex/gpt-5.6-sol`), at `015a9a9` against base `d14c9b8`: **PASS**, Important: none, Nits: none. Report: `/home/hermes/reviews/rikurinode/pr192-015a9a9e0-r1.md` (outside git). It re-ran the image tests under `-W error::ResourceWarning` and all ten mutants itself (each caught, the file restored). One optional base-side command of its own was refused by the one-shot approval policy (`python -c`); it did not retry, and states no acceptance criterion depends on it.
- Nit dispositions: none to dispose.
- Used: 0 repair cycles, 1 review round.
- This entry and the header lines are the only change after the reviewed head (documentation only); CI is observed again on the final head before the merge.
