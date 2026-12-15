# Build Record — Rust mutants in eight shards, collected by one check

| | |
|---|---|
| **Date** | 2026-12-15 |
| **Author / session** | Claude (Hermes conductor, build phase, unattended) |
| **Branch** | `ci/mutants-shard` (worktree `~/wt/rikurinode-mutants-shard`) |
| **Commits** | fd7e539 (red tests), 7448cbc (workflow), 4c08d2b (collector repair, repair cycle 1 of 2), then this record |
| **Status** | VERIFIED (verifier PASS, round 1); awaiting the owner's merge of PR #225 (high-risk) |
| **Change type** | ops (CI workflow) |

## Task Contract

1. **Outcome:** `Rust mutants (changed lines)` finishes on a large pull request
   (#223: 323 mutants, 143 minutes in one job, cancelled at the 150-minute limit
   on earlier heads) instead of being cancelled, with the same pass/fail meaning.
2. **Scope:** owner directive 3 (2026-12-15). `.github/workflows/mutants.yml`
   and its tests in `scripts/quality/tests/test_workflows.py`; this record.
   **High-risk** (a CI control; BUILD-PROCEDURE "Risk tiers"): the owner merges.
   Not included: any change to what is mutated (`--in-diff`, the exclusions in
   `control-plane/.cargo/mutants.toml`, `--test-workspace`, the 600 s timeout),
   to `ci.yml`, the full gate, the ruleset, or making the check required.
3. **Done when:** the workflow runs 8 shards (`--shard k/8 --sharding
   round-robin`) in a matrix, each inside `safe-run.sh` offline with the old
   verdict script and a 60-minute limit, and a final job named `Rust mutants
   (changed lines)` passes only if every shard succeeded, left its own pass
   record, and no shard listed a missed mutant; a failed, cancelled or timed-out
   shard fails it. Proven by: the red-then-green workflow tests (the verdict and
   the collector scripts run under `bash -e` against stand-ins), the local gate,
   and a real dispatched run of the new workflow over #223's diff with each
   shard's time recorded below.
4. **Authority:** this worktree and branch, commits, push, a draft PR; one
   proof branch `ci/mutants-shard-proof-223` (#223's head plus this workflow)
   pushed only to dispatch the proof run, deleted afterwards; `gh workflow run`
   on that branch. No ruleset or settings change. Independent check required
   (the conductor's verifier); the owner merges.
5. **Limits:** one task, two repair cycles, two review rounds, 90 minutes of
   this session.

## 0. Intent

- [x] Problem: "Rust mutants (changed lines)" was cancelled at its 150-minute
      limit twice on #223 (~2 h 30 min), so a large PR has no mutation result.
- [x] Outcome: the check finishes on large PRs, with the same meaning: any
      missed mutant fails it; a timeout alone passes; a cancelled or timed-out
      shard fails it visibly, never passes.
- [x] Who/what it affects: every PR touching `control-plane/**`; the verifier,
      which reads this check as the mutation evidence for high-risk Rust.
- [x] Open questions: one "please confirm" (below), the new pinned action.
- [x] Owner approved the intent: owner directive 3, 2026-12-15 (conductor).

## 0b. Spec

- Requirements: shards via cargo-mutants' own `--shard k/n` (v27.1.0,
  `src/shard.rs`), the same arguments in every shard (the book, "Consistency
  across shards"); a final job collecting the shards; same safe-run wrapper;
  each shard well under the old limit on #223's diff.
- Design: a `shard` matrix job `[0..7]` (fail-fast off, so one shard's failure
  does not cancel the others' results), each the old job with `--shard
  "$SHARD" --sharding round-robin` and two artifacts (`mutants-out-k`, the old
  report, and `mutants-passed-k`, written only when that shard's verdict
  passed); then `mutants`, named `Rust mutants (changed lines)`, `needs: shard`,
  `if: always()`, which downloads every `mutants-*` artifact and fails unless
  `needs.shard.result` is `success`, there are exactly 8 pass records each
  naming its own `k/8`, and the shards' merged `missed.txt` is empty. It
  writes the merged counts and lists to its summary.
- Sizing: #223's run 49600627639 logged a 77 s build plus 58 s baseline test
  and 8 600 s for 323 mutants (26.6 s each on average). Eight round-robin
  shards hold 40 or 41 mutants: about 18 min of mutants plus the build and
  baseline, so about 22 min each; the 60-minute limit leaves more than 2.5x.
- Rejected:
  - `--test-workspace=false`: not provably equivalent. The binary crate's
    own tests (`apps/rikuri-control-plane/src/main.rs`, `mod tests`) drive the
    library's smoke run and configuration, so a mutant in
    `crates/rikuri-control` that only they kill would turn from caught to
    missed. Testing only the mutated package changes what "caught" means.
  - `-j 2`: two mutants at once on a 4-vCPU runner share CPU with tests that
    race on purpose (`tokio::join!` single-use and limiter tests) and real
    timeouts; that changes timing, which is not provably equivalent either.
  - `--baseline=skip`: each shard would then trust an unchecked tree.
  - `slice` sharding (the default): consecutive mutants cluster in one file,
    so shards would be unbalanced; round-robin evens them.
- Please confirm (owner): the collector uses one new pinned action,
  `actions/download-artifact@9000827ccba6bdab643e8b6fd33ac0654aef8333`
  (v8.0.2, same publisher as the `upload-artifact` already used; the OSV audit
  covers it as it covers every pinned action). Without it the collector could
  only read `needs.shard.result`; the pass records and the merged missed list
  need it. To undo: drop the download step and the record checks.

## 1. Plan

- [x] One sentence: split the mutants job into 8 round-robin shards and add
      one collecting job that carries the old check name and verdict.
- [x] Blast radius: CI only; no product code, no secret, the token stays
      `contents: read`.
- [x] Current behaviour characterized: run 49600627639 (#223, 2026-12-15)
      took 2 h 23 min in the mutation step; earlier #223 runs were cancelled.
- [x] Files: `scripts/quality/tests/test_workflows.py` (red first),
      `.github/workflows/mutants.yml`, this record.
- [x] Riskiest: a shard set that silently drops mutants (matrix shorter than
      the denominator) or a collector that passes on a cancelled shard; both
      are tested.
- [x] Verification: tests below, local gate, the proof run on #223's diff.

## 3. Debug

- [x] Reproduced: run 49600627639's timings (above); earlier runs cancelled at
      150 min (`gh run list --workflow mutants.yml`).
- [x] Red commit: the new and changed workflow tests, seen failing (evidence).
- Reasons for each test change (AGENTS.md §5):
  - `test_mutants_run_offline_locked_inside_the_test_safety_layer` and
    `test_the_mutation_step_is_exactly_this`: the command gains exactly
    `--shard "$SHARD" --sharding round-robin`, the step gains `SHARD`, and the
    step's end writes the pass record; every old line is still asserted.
  - `test_only_the_two_reports_have_a_condition` becomes
    `test_only_the_reports_and_the_collector_have_a_condition`: the same two
    report steps, plus the collecting job's own `if: always()`, pinned to it.
  - `MutantsVerdict.verdict` now also asserts the pass record exists exactly
    when the step passes; its cases are unchanged.
  - `MutantsVerdict.script` moved to the module-level `step_script` so the
    collector's tests reuse it; unchanged behaviour.

  - `Mutants.steps()` now ends a step at its job's end: with a second job,
    the collector's `if: always()` was counted as part of the last shard
    step. `job_lines()` is new (the file's older `job()` keeps its header and
    indentation for the image tests).
  - `test_the_first_or_last_shard_holding_another_shards_record_fails`:
    added after hand mutants M3 and M4 survived (below).
  - `test_the_missed_list_is_shown_when_a_shard_failed`: added with the
    collector's repair after the first proof run, which failed on the
    shards' result before writing the merged missed list to its summary;
    the collector now writes the list first (hand mutant M17).

## 2. Build

- [x] Old version removed in the same change: the single job is replaced.
- [x] Security: no secret, no new permission (`contents: read` only), same
      `safe-run.sh` wrapper and offline cargo; one new pinned action (please
      confirm, above).

## 4. Verify

- [x] Tests: `test_workflows.py` with `test_osv_audit.py`: 108 tests OK at
      7448cbc, 110 tests OK after the collector repair (evidence log).
- [x] Watched it work: the proof run on #223's diff (below) and PR #225's own
      run (nothing to mutate: 8 shards pass in about 30 s, collector passes).
- [x] Regression guard fails on the old code: the red run (21 failures).
- [x] Independent verification: verifier PASS, round 1 of 2, at 3f40267
      (openai-codex/gpt-5.6-sol; report
      `~/reviews/rikurinode/pr225-3f40267d0-r1.md`): no Important finding;
      its own full gate run exited 0 (all 11 steps). Nit N1 (this list said
      108 tests; the repaired head has 110): fixed in this record. The new
      pinned `actions/download-artifact` remains the owner's decision (please
      confirm, above). Rounds used: 1 of 2 review, 1 of 2 repair.

## 5. Close Out

- [x] Local full gate at 7448cbc: all 11 steps passed (below). CI's
      `Full gate (Ubuntu)` on PR #225: pass.
- [x] Knowledge layer: the workflow's header and BUILD-PROCEDURE's line on
      the Rust mutants workflow stay true (the check keeps its name and its
      "any missed mutant fails it"); no help page or runbook describes it.
- [x] Scrap sweep: the proof branch `ci/mutants-shard-proof-223` was
      deleted on GitHub and its worktree removed; its local branch ref in
      `~/rikurinode` remains (a force delete needs approval this unattended
      session does not have); the conductor's sweep or the owner may drop it.

## Skipped items

- None. The `Independent verifier` status is carried to the final head
  (record-only commits after the PASS) by `verifier-status.py carry`.

## Evidence log

```
# Red run at fd7e539 (tests only; workflow unchanged)
$ SAFE_RUN_ALLOW_NO_NAMESPACE=1 scripts/quality/safe-run.sh python3 -m unittest scripts/quality/tests/test_workflows.py
Ran 75 tests in 0.224s
FAILED (failures=21)
  (Mutants: 7, MutantsCollector: 11 incl. subtests, MutantsVerdict: 3 pass-record asserts)

# Green at 7448cbc
$ ... python3 -m unittest scripts/quality/tests/test_workflows.py scripts/quality/tests/test_osv_audit.py
Ran 108 tests in 1.068s
OK

# Hand mutants of mutants.yml (mutate.sh, one at a time, the same test command)
M1 result check dropped: CAUGHT          M9 pass record before verdict: CAUGHT
M2 result accepts cancelled: CAUGHT      M10 shard denominator 7: CAUGHT
M3 records from 1: CAUGHT (*)            M11 matrix one short: CAUGHT
M4 records one short: CAUGHT (*)         M12 fail-fast on: CAUGHT
M5 record text ignored: CAUGHT           M13 collector only on success: CAUGHT
M6 record count dropped: CAUGHT          M14 slice sharding: CAUGHT
M7 missed exit 0: CAUGHT                 M15 record upload ignores missing: CAUGHT
M8 missed list not read: CAUGHT          M16 shard limit 150: CAUGHT
(*) survived the first batch (the record count alone caught a missing
record); test_the_first_or_last_shard_holding_another_shards_record_fails
added; second batch: 16/16 caught.
After the collector's repair (4c08d2b), M7 rewritten for the new line and
M17 added ("missed list not shown": the summary's `cat` replaced by `true`):
third batch 17/17 caught; tests: Ran 110 tests, OK.

# Local full gate at 4c08d2b (after the collector's repair)
$ RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh; echo "exit=$?"
full-gate: all 11 steps passed
exit=0

# Local full gate at 7448cbc (this server: no live node, Docker via the repo's scripts)
$ RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh
== 11/11 the weekly advisory audit's last run on main (...)
full-gate: warning: advisory audit: no token (GITHUB_TOKEN or GH_TOKEN), so the last run was not checked
full-gate: all 11 steps passed

# Proof run on #223's diff: run 49648022163 (workflow_dispatch on
# ci/mutants-shard-proof-223 = #223 head dac0ada + this workflow, base 76f4eb2,
# #223's base). dac0ada has no control-plane/ or ui/ change from 927154a,
# the head of the last unsharded run (49600627639).
job                          result   start     end       minutes
Rust mutants shard 0/8       failure  21:09:34  21:28:28  18.9
Rust mutants shard 1/8       failure  21:09:33  21:33:27  23.9
Rust mutants shard 2/8       success  21:09:33  21:24:45  15.2
Rust mutants shard 3/8       failure  21:09:33  21:32:18  22.8
Rust mutants shard 4/8       failure  21:09:34  21:29:56  20.4
Rust mutants shard 5/8       failure  21:09:33  21:30:33  21.0
Rust mutants shard 6/8       failure  21:09:34  21:32:21  22.8
Rust mutants shard 7/8       failure  21:09:34  21:26:45  17.2
Rust mutants (changed lines) failure  21:33:30  21:33:42   0.2
whole run: 24 minutes (unsharded, same mutants: 143 minutes in the mutation step)

per shard (from the downloaded mutants-out-k):
shard 0: caught=33 missed=3 timeout=0 unviable=5
shard 1: caught=34 missed=2 timeout=0 unviable=5
shard 2: caught=31 missed=0 timeout=0 unviable=10
shard 3: caught=31 missed=2 timeout=0 unviable=7
shard 4: caught=28 missed=3 timeout=0 unviable=9
shard 5: caught=32 missed=1 timeout=0 unviable=7
shard 6: caught=29 missed=4 timeout=0 unviable=7
shard 7: caught=30 missed=2 timeout=0 unviable=8
all outcomes: 323 lines, 323 unique (the unsharded run: 323 mutants)
artifacts: mutants-out-0..7, and mutants-passed-2 only (the one shard that passed)

collector's log:
the shards ended 'failure': a failed, cancelled or timed-out shard fails this check
##[error]Process completed with exit code 1.

sharded vs unsharded missed lists (sorted):
$ diff old-missed.txt proof-missed.txt
17d16
< crates/rikuri-control/src/responder.rs:171:35: replace + with - in answer
That one mutant was missed unsharded and caught in shard 0 by
tests::three_probes_then_two_announcements_then_answers_then_a_goodbye
(crates/rikuri-control/tests/responder.rs:229). The same code gave two
outcomes for it, so that test's kill of this mutant is not deterministic;
the cause is #223's to find (not investigated here). The other 17 missed
mutants are the same in both runs.

# PR #225's own run (no control-plane change: nothing to mutate)
Rust mutants shard 0/8 .. 7/8   pass  29-36 s each
Rust mutants (changed lines)    pass  7 s

# Proof run 2: run 49653798143, the same as run 1 with the repaired
# collector (proof branch commit 3724c47 = dac0ada + this branch's mutants.yml at 4c08d2b)
job                          result   start     end       minutes
Rust mutants shard 0/8       failure  21:38:37  21:57:49  19.2
Rust mutants shard 1/8       failure  21:38:37  22:03:57  25.3
Rust mutants shard 2/8       success  21:38:37  21:57:06  18.5
Rust mutants shard 3/8       failure  21:38:37  21:56:32  17.9
Rust mutants shard 4/8       failure  21:38:37  22:01:30  22.9
Rust mutants shard 5/8       failure  21:38:37  21:58:36  20.0
Rust mutants shard 6/8       failure  21:38:37  22:00:11  21.6
Rust mutants shard 7/8       failure  21:38:37  22:01:09  22.5
Rust mutants (changed lines) failure  22:04:00  22:04:11   0.2
whole run: 26 minutes; slowest shard 25.3 of its 60 minutes
missed: 18, and
$ diff old-missed.txt proof2-missed.txt   (unsharded run 49600627639 vs this run)
(no output: the same 18 missed mutants; responder.rs:171:35 `+ with -`
missed this time, caught in run 1: that test's kill is not deterministic)
collector's log:
the shards ended 'failure': a failed, cancelled or timed-out shard fails this check
##[error]Process completed with exit code 1.
artifacts: mutants-out-0..7, mutants-passed-2 only
```

Note for #223 (not this task's work, reported, not acted on): at #223's
current code (dac0ada, same control-plane as 927154a) both the unsharded run
and both sharded runs report 17 or 18 missed mutants.
