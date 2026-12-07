# Build Record — backlog nits: tests that kill the surviving mutants of 2026-11-20..24

| | |
|---|---|
| **Date** | 2026-12-07 |
| **Author / session** | Claude (Opus 5.5), unattended Hermes conductor session (build phase) on the owner's agent server `srv2208811` |
| **Branch** | `stage1/backlog-nits`, from `main` at `d14c9b8`; worktree `/home/hermes/wt/rikurinode-backlog-nits` |
| **Commits** | see the PR |
| **Status** | In progress |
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
