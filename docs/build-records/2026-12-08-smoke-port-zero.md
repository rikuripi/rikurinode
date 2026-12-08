# Build Record — the smoke run lets the daemon pick its ports (port 0), and the redirect names the port really bound

| | |
|---|---|
| **Date** | 2026-12-08 |
| **Author / session** | builder (Hermes conductor, unattended), claude-opus-5-5 |
| **Branch** | `b0.3/smoke-port-zero` (worktree `/home/hermes/wt/rikurinode-smoke-port-zero`) |
| **Commits** | (filled at close-out) |
| **Status** | IN PROGRESS |
| **Change type** | fix (quality control and the control plane's plain listener) |

## Task Contract

1. **Outcome:** the gate's smoke run can no longer collide on a port: the daemon binds whatever port the system gives it (`127.0.0.1:0`) and the smoke run reads the ports it really bound; and a daemon told to listen on port 0 redirects plain HTTP to the HTTPS port it bound, not to `:0`.
2. **Scope:** owner decision B2 (2026-12-08: "Fix the smoke run's port race: the daemon accepts port 0 and reports the port it bound. Small control-plane change; follow AGENTS.md for its risk tier and who merges"), the backlog nit 1 of `docs/build-records/2026-12-08-b0-3-smoke.md`. Files: `scripts/quality/smoke.py` and `scripts/quality/tests/test_smoke.py`; `control-plane/crates/rikuri-control/src/http.rs` (`plain_router` takes the HTTPS port; `App` no longer holds one), `src/boot.rs`, `apps/rikuri-control-plane/src/main.rs`, the test harness `tests/common/mod.rs` and `tests/plain_listener.rs`; this record and its evidence. Tier: **high-risk** (`smoke.py` runs in the full gate, a control, BUILD-PROCEDURE "Risk tiers"). **Not included:** the smoke check on the node (B1, its own task), `AGENTS.md` (A1, refused this session, see "Owner"), any new log format or new environment variable.
3. **Done when:** the smoke run, started by the gate's own command, binds port 0 and passes against the real daemon; its redirect check requires the exact HTTPS port, and fails (red) against the daemon before the fix; the Rust tests prove the redirect uses the port the composition passes; targeted tests, local full gate, and `Full gate (Ubuntu)` green on the PR.
4. **Authority:** this worktree; Python, git, cargo; Docker only through `scripts/quality/ui.sh` (the gate); push the task branch, open a draft PR. Independent check required (high-risk): the conductor's verifier pass. No merge: the owner merges.
5. **Limits:** one task; two repair cycles, two review rounds; this session's 90 minutes of wall clock.

## Owner

- **A1 (directive 3) refused, not retried.** This session's three writes to `AGENTS.md` (the exact wording proposed in the two B0.3 records) were refused: "write to protected agent-instruction file(s) (AGENTS.md) approval prompt timed out without a user response". Per the directive ("If writes to AGENTS.md are refused, say so and stop") A1 stopped there and its worktree was removed; this task (B2) does not depend on it (AGENTS.md §6).

## 0b. Spec

- **Defect found while tracing B2.** The daemon already parses `RIKURI_LISTEN=127.0.0.1:0` and binds it (`listen.rs` accepts port 0; `main.rs` logs `bound=` for both listeners), but `boot` gave `App` the *configured* port (`config.https.port()`), and the plain listener's redirect used it: told to bind port 0, the daemon redirects plain HTTP to `https://host:0/...`. The test harness hid it: it binds both listeners first and boots with the bound addresses, which `main.rs` does not do (it boots first, so a lost identity leaves HTTPS unbound).
- **Design.** The redirect's port is the listener's, given where the listeners are composed: `plain_router(app, https_port)`; `main.rs` passes `https.local_addr()?.port()`, the harness its bound port. `App` drops its `https_port` field (nothing else read it). Runtime truth over declared truth.
- **Reporting the port.** The daemon already reports each bound address in its log at `info` (`HTTPS listener: the API bound=…`, `plain listener: … bound=…`). The smoke run starts it with both listeners on `127.0.0.1:0` and `RUST_LOG=info`, reads those two lines from the daemon's log, then probes; no new variable or file in the production daemon.
- **Checks.** `check_redirect` now requires the exact location `https://localhost:<bound HTTPS port>/api/status`, so a redirect to another port fails.
- **Rejected:** binding HTTPS before boot (would change the lost-identity behaviour: an unbound HTTPS port refuses, which is the symptom greenboot reads); a port file or stdout line in the daemon (a new production interface for a test's sake); keeping `free_port()` with retries (narrows the race, does not close it).

## Verification

(filled as the work happens)

## Evidence log
