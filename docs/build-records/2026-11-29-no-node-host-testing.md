# Build Record — Testing on a host with no live node

| Field | Value |
|---|---|
| Date | 2026-11-29 |
| Author / session | Hermes agent, owner's Hermes chat |
| Branch | `owner/no-node-host-testing` |
| Status | COMPLETE (pending the owner's review and merge) |
| Change type | ops (agent rules) |

## Task Contract

1. **Outcome.** Agents on the owner's agent server, which runs no node, can run the repository's local checks instead of waiting on CI for every result.
2. **Scope.** High-risk (the agent rules themselves). Files: `AGENTS.md` and this record. Not included: `safe-run.sh`, `ui.sh`, `full-gate.sh`, the guard and CI. Machines that run a node keep namespace isolation.
3. **Done when.** `AGENTS.md` states where and how the no-namespace mode may be used, and that CI stays the reference run; `git diff --check` passes; local links resolve; `Full gate (Ubuntu)` passes on the PR.
4. **Authority.** The owner chose this option in the Hermes chat on 2026-11-29. Edit, commit, push and open the PR. The owner merges.
5. **Limits.** One task, at most two repair cycles and two review rounds.

## Intent — the owner's words

Chose option 3 (skip namespace isolation where no live node runs): "The live node carries no fund and is just the initial prototype we made. So no harm is done if it goes down."

## Evidence log

```
Host srv2208811: kernel.apparmor_restrict_unprivileged_userns = 1; `unshare -Urn` -> Operation not permitted; docker.sock -> permission denied
SAFE_RUN_ALLOW_NO_NAMESPACE=1 scripts/quality/full-gate.sh on main (rikurinode):
  steps 1-7 PASS (quality-tool self-tests: 91, 209 (6 skipped) and 768 tests OK; gitleaks: no leaks)
  step 8 refuses: ui.sh needs Docker
ui/dist built with Node v22.23.4 (SHASUMS256 OK): npm ci, npm_audit.py OK, svelte-check 0 errors, build OK
steps 9-10 run directly: fmt PASS, clippy -D warnings PASS, cargo test in safe-run 255 passed 0 failed, cargo deny ok
step 11: warning only (no GITHUB_TOKEN in the environment)
Rikuri-PI scripts/quality/full-gate.sh on main: RESULT: PASS (15 steps)
```
