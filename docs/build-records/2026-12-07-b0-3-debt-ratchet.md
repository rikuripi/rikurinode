# Build Record — B0.3: the debt ratchet

| | |
|---|---|
| **Date** | 2026-12-07 |
| **Author / session** | Hermes builder (Claude), unattended under the conductor |
| **Branch** | `b0.3/debt-ratchet` (worktree `/home/hermes/wt/rikurinode-debt-ratchet`) |
| **Commits** | see the PR |
| **Status** | IN PROGRESS: PR #200 merged by the owner (2026-12-07T23:09:33Z, `2f3a35a`) 24 s after the verifier's round-1 FAIL; repair 1 (I1) is in a follow-up PR from `b0.3/debt-ratchet-one-way` (worktree `/home/hermes/wt/rikurinode-debt-ratchet-one-way`); `main` lacks the repair until it merges. Follow-up PR #201: `Full gate (Ubuntu)` green and verifier round 2 PASS at `af2beeb`; READY, waiting for the owner's merge (high-risk control change) |
| **Change type** | feature (quality control) |

## Task Contract

1. **Outcome:** new debt of a known form (a silenced lint, a skipped test, a shell call, an `any`, a TODO) can no longer enter `main` unnoticed: the full gate counts it and fails above a committed floor, and a floor can only fall.
2. **Scope:** B0.3's debt ratchet, authorized by the owner on 2026-12-06 ("B0.3 authorized (smoke script and debt ratchet per AGENTS.md). Control change; the owner merges."). Files: `scripts/quality/debt_ratchet.py` and `debt-ratchet.json` (new), `scripts/quality/tests/test_debt_ratchet.py` (new), `scripts/quality/full-gate.sh` (step 4 runs it), `scripts/quality/tests/test_workflows.py` (one test pins it in step 4), `.agents/workflows/BUILD-PROCEDURE.md` (Phase 0's sentence), this record and its evidence. Tier: **high-risk** (a control: the full gate, BUILD-PROCEDURE "Risk tiers"). **Not included:** the smoke script (B0.3's other half, its own task); protecting `debt-ratchet.json` in the guard policy (a guard change is its own task); `AGENTS.md`'s "Verification by maturity" lines (the edit was refused, see §Owner); a ratchet on Rust `unwrap`/`expect`/process spawning (clippy already denies them in shipped code, `control-plane/Cargo.toml`, `clippy.toml`).
3. **Done when:** the ratchet passes on this tree at its floors; fails above a floor naming every hit by file and line, below a floor until it falls, on a counter with no tracked file in scope, and on an unknown or missing counter; its tests and the gate's own tests pass; it runs in gate step 4; the local full gate passes; `Full gate (Ubuntu)` green on the PR.
4. **Authority:** the worktree above; Python and git locally; Docker only through `scripts/quality/ui.sh` (the gate); push the task branch and open a draft PR. Independent check required (high-risk): the conductor's verifier pass. No merge: the owner merges.
5. **Limits:** one task; two repair cycles, two review rounds; 45 minutes of wall clock for this session.

## 0b. Spec

- **Requirements** (BUILD-PROCEDURE Phase 0 "a debt ratchet with committed baselines"; lessons register TEST-04 and port 20: "debt counters with locked floors ... re-baseline from zero and keep its recorded blind spots beside it"; "baselines move only through real fixes and only from HEAD's counts"; "a scan that finds nothing to guard fails"; "attributed per file at once").
- **Design:** ten counters, each a line regex over a set of git-tracked files (docs/ and the ratchet's own two files excluded). Patterns in the script, floors in the JSON, so an edited floor cannot change what is counted. Locked both ways: above a floor fails and lists every hit; below a floor fails until the floor is lowered to the count. Blind spots are written in the script's docstring.
- **Counters and first floors (from this tree, ce7c5ff):** `rust_lint_allows` 11, `rust_ignored_tests` 0, `python_test_skips` 4, `python_noqa` 36, `python_shell_calls` 2 (both are strings inside guard tests), `ts_suppressions` 0, `ts_any` 0, `ui_test_skips` 0, `shellcheck_disables` 0, `todo_markers` 0. These are new baselines (AGENTS.md §5: their reason is this first measurement).
- **Rejected:** per-file floors (more churn; listing every hit attributes per file anyway); an `--update` flag that writes floors (it would make raising one a single command); a new gate step 12 (renumbers every step for a check that takes under a second; step 4 is the hygiene step it belongs to).

## Please confirm (owner)

- **Below-floor fails.** Removing debt makes the gate red until the floor is lowered in the same change. That is the "locked floors" rule; it costs one JSON edit per fix. Undo: turn that branch into a printed note.
- **`AGENTS.md` not updated.** The write to `AGENTS.md` (a protected agent-instruction file) was refused by the session's approval prompt (no one present), so it was not retried. After this merges, "Not yet part of it" still says the debt ratchet comes with B0.3. Proposed wording: in "Now (stage 1 and B0), the full gate runs", after the hygiene line, add "since B0.3 (2026-12-07), the debt ratchet in the hygiene step (`scripts/quality/debt_ratchet.py`): ten counts of known debt forms over tracked files, held to the floors in `scripts/quality/debt-ratchet.json`, which only fall (each is held to `origin/main`'s);" and change the last line to "The smoke script comes with B0.3."
- **The floors file is not a guard-protected path.** Since repair 1 a raised floor fails the gate against `origin/main`; making the file protected is a guard policy change, its own task.
- **A floor never rises (repair 1, verifier I1).** The gate now fails any floor above the base's. There is no way to admit new debt through the gate: if one is ever needed, it is an owner decision and a control change (for example a recorded, owner-approved exception list), not designed here. Undo: drop `--base origin/main` from step 4 of `full-gate.sh` and its pin in `test_workflows.py`.

## Verification

- [x] Targeted tests: `python3 -m unittest scripts/quality/tests/test_debt_ratchet.py scripts/quality/tests/test_workflows.py` → `Ran 78 tests ... OK`.
- [x] Real entry point, on a clone at ce7c5ff with the change's files: clean passes; one new `#[allow]` fails and lists all 12 hits; one `# noqa` removed fails asking to lower the floor to 35. Output: `evidence/2026-12-07-b0-3-debt-ratchet/real-entry-point.out`.
- [x] Hand mutants of the checks (10, all killed after one repair below): `evidence/2026-12-07-b0-3-debt-ratchet/hand-mutants.out`. The first run left two survivors: "symlinks followed" (the test's link pointed at a file with no debt; now it points at one with a `# noqa`) and "basename globs dropped" (that branch was dead: fnmatch's `*` crosses `/`, so it was removed).
- [x] Local full gate on 3b5c0e3 (`RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh`, this server): `full-gate: all 11 steps passed`, exit 0, step 4 printing `debt-ratchet: ok, 10 counters at their floors`. Output (passing render-test lines dropped): `evidence/2026-12-07-b0-3-debt-ratchet/full-gate-3b5c0e3.out`. CI stays the reference run.
- [x] `Full gate (Ubuntu)` on PR #200's head `90fec1f`: pass, https://github.com/rikuripi/rikurinode/actions/runs/47936107223/job/147037043321 (observed by the conductor and in the verifier's report).
- [x] Verifier round 1 (openai-codex/gpt-5.6-sol, `~/reviews/rikurinode/pr200-90fec1f87-r1.md`): **FAIL**, one Important finding (I1) and one nit (N1). Dispositions below.
- [x] Repair 1, local full gate at `68282d9` (`RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh`, this server): `full-gate: all 11 steps passed`, exit 0; step 4 against `origin/main` = `2f3a35a`: `debt-ratchet: ok, 10 counters at their floors`. `evidence/2026-12-07-b0-3-debt-ratchet/full-gate-68282d9.out`.
- [x] Repair 1's follow-up PR #201: `Full gate (Ubuntu)` on its head `af2beeb`: pass, https://github.com/rikuripi/rikurinode/actions/runs/47943569660/job/147063072411 (observed by the conductor and in the verifier's report).
- [x] Verifier round 2 on PR #201 at `af2beebd36add53f7464000ece36c52bb0e58e17` (openai-codex/gpt-5.6-sol, `--prior ~/reviews/rikurinode/pr200-90fec1f87-r1.md`, report `~/reviews/rikurinode/pr201-af2beebd3-r2.md`): **PASS**. I1 confirmed fixed; round 1's five hand mutants re-run and caught; no new Important finding. One nit, N1 again (disposition unchanged, below). Rounds used: 2 of 2; repairs used: 1 of 2.

## Verifier round 1 and repair 1

- **I1 (Important), fixed in repair 1.** The check compared each count only with the floor in the same tree, so a change could add debt and raise its floor together; the verifier reproduced it with one TODO and `todo_markers` 0 → 1 (exit 0). Fix: `debt_ratchet.py --base REV` reads the floors of the commit where HEAD left REV (`git merge-base HEAD REV`) and fails on any floor above that commit's; the gate passes `--base origin/main` (CI checks out with `fetch-depth: 0`, so `origin/main` is there). Fails closed: a base that cannot be found, or whose floors file does not parse, fails; a base with no floors file is the first baseline and says so. Counters that are new in this tree have no base floor to compare (a new counter is a script change, reviewed as code).
  - Red first: `c7beaaa` (tests, plus a stub that parses `--base` and ignores it): 8 assertion failures, `evidence/2026-12-07-b0-3-debt-ratchet/repair1-red.out`. Fix: `68282d9`.
  - Test change after the red commit (reason, AGENTS.md §5): `test_the_command_line_takes_the_base` now captures stdout as well as stderr, to keep the test run quiet; `main()` now passes `sys.stdout`/`sys.stderr` to `check()` at call time, since the defaults are bound when the module loads and would bypass any capture. No assertion changed.
  - Real entry point, on a clone with `origin/main` = `2f3a35a`: the verifier's exact scenario now fails both uncommitted and committed (`FAIL todo_markers: floor 1 is above the base's floor 0 at 2f3a35ab361d (origin/main) ...`, exit 1); a real fix (one `# noqa` removed, floor 36 → 35) passes; an unknown base fails. Hand mutants of the base comparison: 9, all caught (`>`→`>=`, comparison off, base ignored, base tip instead of merge-base, unknown base passes, bad base floors pass, missing base floors as error, `--base` dropped in `main`, gate without `--base`). `evidence/2026-12-07-b0-3-debt-ratchet/repair1-entry-point-and-mutants.out`.
  - Deterministic check that would catch it again: the new tests in `test_debt_ratchet.py` and the gate test pinning `--base origin/main` in step 4 (`test_workflows.py`).
- **N1 (nit), not fixed here.** `AGENTS.md` still lists the debt ratchet under "Not yet part of it". Writing `AGENTS.md` (a protected agent-instruction file) needs the owner; the proposed wording is under "Please confirm" and now says the floors are held to the base's. Round 2 repeated N1; same disposition, left for the owner.

## Evidence log

- 2026-12-07: `python3 scripts/quality/debt_ratchet.py .` in the worktree → `debt-ratchet: ok, 10 counters at their floors`.
