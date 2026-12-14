# Build Record — Task artifact lifecycle

| | |
|---|---|
| **Date** | 2026-12-13 |
| **Author / session** | Hermes, owner request in chat |
| **Branch** | `docs/lifecycle-scrap-sweep` |
| **Commits** | This branch; Git PR records the SHA |
| **Status** | VERIFIED; AWAITING OWNER MERGE |
| **Change type** | ops (agent rules) |

## Task Contract
1. **Outcome:** Agents clean up their own temporary tests, scripts, build outputs, worktrees and superseded code without deleting unrelated work.
2. **Scope:** High-risk agent-rule change to `AGENTS.md` and this record only; no existing worktree, artifact, code, guard, or CI cleanup.
3. **Done when:** The lifecycle rule is consistent with §2 ownership limits; links, headings and whitespace pass; PR CI and independent review are reported before owner merge.
4. **Authority:** Owner's 2026-12-13 chat request authorizes this rule change, a task branch, commits and PR; no removal of historical worktrees or owner merge.
5. **Limits:** One task, at most two repair cycles and two review rounds; no configured resource budget.

## 0. Intent / 0b. Spec
- Owner wants temporary test files/scripts and old code no longer needed cleaned up as well as worktrees. Preserve regression tests and required evidence; deletion authority stays limited to task-owned artifacts and explicitly scoped superseded code.

## 1. Plan
- Add a short lifecycle section after the hard limits; require task-close inventory, task-owned scratch cleanup, scoped removal of replaced code, and safe worktree removal after a process/status check. Other tasks' artifacts are reported, not deleted.
- Risk: a broad cleanup instruction could destroy active or uncommitted work. Reject blanket age-based deletion and broad `git clean`.
- Verification: inspect exact diff and referenced headings, Markdown links/anchors, `git diff --check`; PR CI and independent verifier before owner merge. I will know this works when the policy unambiguously limits process cleanup to this task, preserves other tasks' files/processes and retained evidence, and all documentation checks and exact-head CI pass.

## 2. Build
- Documentation-only; no executable code or tests changed.

## 3. Debug
- N/A: not a defect fix.

## 4. Verify
- `git diff --check` passed; original cited heading `Deterministic gates` remains; no links or anchors were added in the policy text. Exact-head Full gate (Ubuntu) passed on `4abc03118`; independent verifier round 2 PASS (`/home/hermes/reviews/rikurinode/pr224-4abc03118-r2.md`). No runtime behavior changed.

## 5. Close Out
- No files removed in this task. Owner merges this high-risk rules PR after required evidence.

## Skipped items — visible, never silent
- Code tests, smoke and runtime probes: N/A for text-only rule change; CI remains required.
- Historical worktree cleanup: outside this task; owner decides separately.

## Evidence log
- PR #224 first head `21be90a`: exact-head Full gate passed; independent review round 1 FAIL (Important: disposable-process deletion lacked task ownership). Revised rule limits process cleanup to processes started by this task. Head `4abc03118`: Full gate PASS, independent review round 2 PASS with no Important findings. This closeout-only Build Record update needs final-head CI and verifier-status carry; no agent-rule text changed after review.
