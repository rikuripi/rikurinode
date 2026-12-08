# Build Record — the smoke run lets the daemon pick its ports (port 0), and the redirect names the port really bound

| | |
|---|---|
| **Date** | 2026-12-08 |
| **Author / session** | builder (Hermes conductor, unattended), claude-opus-5-5 |
| **Branch** | `b0.3/smoke-port-zero` (worktree `/home/hermes/wt/rikurinode-smoke-port-zero`) |
| **Commits** | `bcc55ca` (red), `6c5ae1c` (fix), `1ce761b` (tests from mutants, evidence), then this record |
| **Status** | DONE, awaiting the owner's merge (high-risk): PR #205 ready for review; verifier PASS round 1 at `8c207ce`; `Full gate (Ubuntu)` green |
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

## Please confirm (owner)

- **The smoke run reads the bound ports from the daemon's log.** It relies on the two `info` lines `main.rs` already writes (`HTTPS listener: … bound=…`, `plain listener: … bound=…`) and starts the daemon with `RUST_LOG=info` so a filter cannot hide them. Rewording either message breaks the smoke run loudly (it fails "the daemon starts and listens"), never silently; the unit tests hold a copy of the real lines. Undo: revert `bcc55ca`'s `run_started` hunk (back to `free_port()`).
- **`plain_router` takes the HTTPS port as an argument; `App` lost its `https_port` field.** The only reader was the redirect. Undo: revert `6c5ae1c`.

## Verification

- [x] **Red first, through the real entry point** (`bcc55ca`, the smoke side only, control plane unchanged): the gate's step-9 command against the daemon built from `origin/main` `899404a`: `FAIL plain /api/status is not served in the clear (redirect to HTTPS): location 'https://localhost:0/api/status', want 'https://localhost:42147/api/status'`, `smoke: RESULT FAIL 1/29`, exit 1. `evidence/2026-12-08-smoke-port-zero/red-before-fix.out`. Its log shows the daemon already bound port 0 and logged the ports; only the redirect was wrong.
- [x] **Fix** `6c5ae1c`. Green at the real entry point, the same command twice: `smoke: RESULT PASS 29/29 checks`, exit 0, each run on different system-chosen ports (`37641/37155`, `40397/46205`). `evidence/2026-12-08-smoke-port-zero/green-after-fix.out`.
- [x] Targeted tests: `SAFE_RUN_ALLOW_NO_NAMESPACE=1 scripts/quality/safe-run.sh python3 -m unittest scripts/quality/tests/test_smoke.py scripts/quality/tests/test_workflows.py` → OK; `cargo test --locked -p rikuri-control --test plain_listener --test ui_pages` inside `safe-run.sh` → 4 + 9 passed.
- [x] Hand mutants (`scripts/mutate.sh` from the verifier skill): 14 mutants, 12 caught on the first run; the two survivors ("redirect: prefix match", "probe: redirect checked against the plain port") were caught after two tests were added in `1ce761b` (a location that extends the wanted one; `probe` judging a fake node's redirect against the HTTPS address it was given). The `main.rs` mutant (passing the configured port again) is caught by the smoke run, the gate's own command, since `main.rs` has no test harness. `evidence/2026-12-08-smoke-port-zero/hand-mutants.out`.
- [x] Local full gate at `1ce761b` (`RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh`, this server, all 11 steps run here, UI built in Docker): `full-gate: all 11 steps passed`, exit 0; step 4 `debt-ratchet: ok, 10 counters at their floors`; step 9 `smoke: RESULT PASS 29/29 checks`; step 11 only warned (no token in this shell). `evidence/2026-12-08-smoke-port-zero/full-gate-1ce761b.out` (passing test lines dropped). CI stays the reference run.
- [x] `Full gate (Ubuntu)` on the PR: pass at `8c207ce` (https://github.com/rikuripi/rikurinode/actions/runs/48148600362) and at `4abdbbf` (GitHub's merge of `main` into the branch, 20:24Z, docs only: owner-decision record, platform plan, threat model; https://github.com/rikuripi/rikurinode/actions/runs/48153332373). `Rust mutants (changed lines)`: pass at both heads (`8c207ce`: 4 mutants, 3 caught, 1 unviable, 0 missed; https://github.com/rikuripi/rikurinode/actions/runs/48148600488).
- [x] Verifier pass (high-risk): **PASS**, round 1, `openai-codex/gpt-5.6-sol`, at `8c207ce`; report `~/reviews/rikurinode/pr205-8c207cea1-r1.md` (outside git). No Important findings, no nits. Used: 1 of 2 review rounds, 0 of 2 repair cycles. The verifier's local `cargo mutants` could not run (`error: no such command: mutants`); it took CI's `Rust mutants (changed lines)` run at that head as the mutation evidence. After the reviewed head: the `main` merge `4abdbbf` (docs only, touches no file of this change) and this record update; no code, test or control changed.
- **Not proven:** a run of the Rust harness change against the pre-fix code (it would not compile there: `plain_router`'s signature changed). The red is the real-entry-point run above.

## Test changes after the red commit (reasons, AGENTS.md §5)

- `test_smoke.py` (`1ce761b`): two additions asked for by surviving hand mutants; no assertion loosened.
- `boot.rs` unit test: the assertion `booted.app.0.https_port == 8443` is gone with the field; the port is no longer boot's to know. `tests/plain_listener.rs`' new test pins the redirect's port choice instead.
- `tests/common/mod.rs`: the harness boots with the configured HTTPS address `127.0.0.1:0` and passes the bound port to `plain_router`, as `main.rs` does; before, it booted with the bound address, which hid the defect (the verifier skill's "restart tests must do what the real boot does"). The existing `everything_else_is_a_redirect_to_https_never_an_api_response` now proves the bound port reaches the redirect.

## Deterministic check that would catch it again

The smoke run's redirect check now requires the exact `https://localhost:<bound port>/api/status`, and gate step 9 starts the daemon on port 0, so a redirect that names the configured port fails the full gate.

## Evidence log

- 2026-12-08 19:49Z: red run, `red-before-fix.out`.
- 2026-12-08 ~19:52Z: hand mutants, green runs, `hand-mutants.out`, `green-after-fix.out`.
- 2026-12-08: local full gate at `1ce761b`, `full-gate-1ce761b.out`.
- 2026-12-08 20:28Z: verifier PASS round 1 at `8c207ce` (report above); `Full gate (Ubuntu)` green at `8c207ce` and `4abdbbf`.
