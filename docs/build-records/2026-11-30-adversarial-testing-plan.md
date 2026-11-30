# Build Record — Adversarial testing in the plan: fuzzing and red-team passes

| Field | Value |
|---|---|
| Date | 2026-11-30 |
| Author / session | Hermes agent, owner's Hermes chat |
| Branch | `plan/adversarial-testing` |
| Status | COMPLETE (pending the owner's review and merge) |
| Change type | docs (plan: threat model) |

## Task Contract

1. **Outcome.** The plan says how the node is tested the way an attacker would test it: fuzzing of every parser of untrusted input, and red-team passes at fixed points.
2. **Scope.** High-risk: it commits the full gate (a control) to new steps and names two new third-party dependencies. Files: `docs/security/THREAT_MODEL.md` (§5's cross-cutting line, and a new subsection at the end of §6) and this record. Not included: any code, the fuzz crate, the property tests, the weekly workflow, `full-gate.sh`, `REVIEW.md` and `AGENTS.md`. Each of those comes later, as its own task.
3. **Done when.** The threat model states both checks, their cadence and their first targets; every function it names exists at this commit; `git diff --check` passes; local links resolve; the guard tests pass in `safe-run.sh`; `Full gate (Ubuntu)` passes on the PR; the verifier pass has no open Important finding.
4. **Authority.** The owner, in the Hermes chat on 2026-11-30. The owner merges.
5. **Limits.** One task, at most two repair cycles and two review rounds.

## Intent — the owner's words

Security review "especially important for rikurinode (a bitcoin node)". Asked for the red-team cadence, "Yes, the cadence is right"; for fuzzing, "Yes put fuzzing in to plan now", choosing "Both: seeded property tests (proptest) in the gate on every PR, plus coverage-guided cargo-fuzz runs weekly in a scheduled workflow". Attacker models: "Let's use GPT-5.6; may be GLM5.3 abliterated sparingly (if it only suggest and don't use tools)".

## Plan

- `THREAT_MODEL.md` §6 gains "Adversarial testing: fuzzing and red-team passes": property tests in the gate and scheduled coverage-guided fuzzing for each untrusted-input parser; crashes become regression tests under the defect-fix rule; the first targets at this commit, and the parsers each later stage adds; the new dependencies go through AGENTS.md §2 and the owner. Red-team passes run at stage end, before each release set, and on high-risk PRs touching funds, keys, authentication or authority. The attacker is from a different model family, has no secrets and changes nothing; a model with its refusals removed is allowed only with no tools, on public, secret-scanned code. Only an attack the independent reproducer has seen work is a finding.
- §5's "Cross-cutting" line names both checks.
- The plan is vendor-neutral. Which models and harness run a pass is recorded in each pass's Build Record, not here.

I will know this works when a later stage's Build Record can take its fuzzing targets and red-team trigger from this text, without asking the owner again.

## Evidence log

```
Host srv2208811 (no live node), worktree of origin/main ef13e7f:
git diff --cached --check                         -> exit 0
local links and anchors in the two changed files  -> 0 problems
SAFE_RUN_ALLOW_NO_NAMESPACE=1 scripts/quality/safe-run.sh python3 -m unittest discover -s .claude/hooks -p 'test_*.py'
                                                  -> exit 0, "Ran 91 tests", OK
named functions present at ef13e7f (git grep):    hostname::parse_message, restart::parse, hostname.rs NodeName::parse,
  names.rs from_list/host_allowed/origin_allowed, claim::normalize/attempt, session::cookie_value/verify_record, listen::parse
Full gate (Ubuntu) on 1ba2e73: pass, 4m2s (run 46349589409)
Verifier round 1 on 1ba2e73 (Hermes one-shot, anthropic/claude-opus-5-5; report posted on the PR): VERDICT: PASS, no Important finding.
  Nit, fixed in place: the first-target list missed parsers that already exist in B0 (stepup::normalize,
  password::check_policy, the API's JSON request bodies in http.rs) and filed "API requests" under stage 7 only.
```
