# Build Record — Owner approval and agent authority

| Field | Value |
|---|---|
| Date | 2026-11-29 |
| Author / session | Hermes agent, owner's Hermes chat |
| Branch | `owner/agent-authority` |
| Status | COMPLETE (pending the owner's review and merge) |
| Change type | ops (agent rules) |

## Task Contract

1. **Outcome.** The owner answers only architecture, feature, function and plan-ambiguity questions; routine tests, CI, verification, PRs and merges of routine changes proceed without per-step approval.
2. **Scope.** High-risk (the agent rules themselves). Files: `AGENTS.md` and this record. Not included: the guard, its policy, CI, the quality scripts, repository rulesets and branch protection.
3. **Done when.** `AGENTS.md` states the new authority, its merge conditions and what stays with the owner; the rules it amends no longer contradict it; cited headings still exist; local links and anchors resolve; `git diff --check` passes; `Full gate (Ubuntu)` passes on the PR.
4. **Authority.** The owner, in the Hermes chat on 2026-11-29, approved the proposal and asked for it as one PR per repository, merged by the owner. Edit the files named above, commit, push the branch and open the PR. No merge by the agent.
5. **Limits.** One task, at most two repair cycles and two review rounds. No time or cost budget was configured.

## Intent — the owner's words

"Currently, I have to approve every CI run, verification, and merge. This slows down the progress. I should only make choice decisions on architecture, feature or function choices or anything that may not be clear on the PRD or plans being followed. Those can be asked here or to my Telegram when I'm not around." Approved: "I agree."

## Design

- Agents merge only **routine** changes, using the existing risk tiers, after the required check is green as observed with `gh pr checks`, the verifier has no open Important finding, and the diff stays inside the contract and plan with no new dependency. The owner still merges every high-risk change, including changes to the controls and to these rules.
- "Never start the next backlog item" becomes "Continuing work": the next unfinished item of the current stage in the approved plan, with its own Task Contract. Agents still never start backlog ideas or later stages.
- Rejected: removing all approvals, because high-risk and irreversible work keeps an owner stop. Also rejected: changing the guard, because `gh pr merge` is already a non-`always_ask` entry and the guard runs in the `development` profile, so no control change is needed.

## Verify

- `git diff --check`: see the Evidence log.
- Local Markdown links and anchors in the changed files resolve: see the Evidence log.
- Headings cited as `AGENTS.md > …` are unchanged.
- The full gate runs in CI on the PR. Nothing is claimed until it is observed.

## Evidence log

```
git diff --cached --check                      -> no output, exit 0 (PASS)
local Markdown link/anchor check, changed files -> bad= 0 (PASS)
cited 'AGENTS.md > ...' headings               -> all present (PASS)
Full gate (Ubuntu)                             -> Not yet proven; runs in CI on the PR
Local full gate                                -> not run: no Rust toolchain on this host
```
