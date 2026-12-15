# Build Record — Rust mutants in eight shards, collected by one check

| | |
|---|---|
| **Date** | 2026-12-15 |
| **Author / session** | Claude (Hermes conductor, build phase, unattended) |
| **Branch** | `ci/mutants-shard` (worktree `~/wt/rikurinode-mutants-shard`) |
| **Commits** | red tests, then the workflow (filled at close-out) |
| **Status** | IN PROGRESS |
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

## Evidence log

```
(red run and later entries below)
```
