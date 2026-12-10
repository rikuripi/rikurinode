# Build Record — B0.4: every API route declares who may call it

| | |
|---|---|
| **Date** | 2026-12-10 |
| **Author / session** | Hermes builder (claude-opus-5-5), unattended under the conductor |
| **Branch** | `b0.4/route-policy` (worktree `~/wt/rikurinode-b0-4-route-policy`) |
| **Commits** | (fill at close-out) |
| **Status** | IN PROGRESS |
| **Change type** | feature (security control) |

## Task Contract

1. **Outcome:** every API route declares who may call it (anyone, the
   signed-in owner, or the owner after re-entering the password), one shared
   check enforces that before any handler runs, and a route that declares
   nothing is refused, so a forgotten check can never leave a route open.
2. **Scope:** B0 (the control plane's skeleton), item B0.4.
   `control-plane/crates/rikuri-control/src/http.rs`, a new
   `src/access.rs`, their tests (`tests/route_policy.rs`, the unit tests in
   `access.rs`), and the threat-model and README lines that describe the
   control. Risk tier: **high-risk** (authentication: who may call each
   route). Not included: talking to systemd, Podman, LND or bitcoind; the
   internal service token (EXEC-07); any new page, UI change or dependency.
   The existing routes keep today's behaviour.
3. **Done when:** tests send every real route in unusual spellings
   (capitals, trailing slash, percent-encoding, dot segments, doubled
   slashes) and each is refused or answered exactly as declared; a test pins
   the full list of routes; handlers that check nothing themselves are still
   closed behind the shared check; an undeclared route or method is refused
   and never runs; the tests are committed red first; the existing suites
   pass unchanged; the local gate and CI's `Full gate (Ubuntu)` are green;
   the independent verifier passes.
4. **Authority:** file edits in this worktree; cargo and the repo's quality
   scripts through `safe-run.sh`; Docker only through `scripts/quality/ui.sh`
   (`RIKURI_UI_LOCAL=1`, this server runs no node); Git: this branch, its
   commits, push, a draft PR. Independent check required (high-risk); the
   conductor runs it. The owner merges.
5. **Limits:** one task; at most two repair cycles and two review rounds;
   the conductor's 90-minute session budget.

## 0. Intent — the owner's words, approved before design
- [x] Problem: each API handler checks the session itself; nothing makes a
      new route closed by default (register EXEC-02, EXEC-05; B0.1 and B0.2
      deferred the route policy, B0.3 built the smoke run and the ratchet).
- [x] Outcome: as the Task Contract's outcome.
- [x] Who/what it affects: the control plane's TLS API; no page changes.
- [x] Open questions: none open. Two accepted details are listed under 0b.
- [x] Owner approved the intent: owner, 2026-12-10 (conductor relay):
      "option 1, build B0.4 as written in the Task Contract (every API route
      declares who may call it: anyone, the signed-in owner, or the owner
      after re-entering the password; one shared check enforces it; an
      undeclared route is refused; control plane only; existing routes keep
      today's behaviour; high-risk, owner merges)."

## 0b. Spec — requirements + design, policy applied up front
- [x] Requirements: a pure table (`access::ROUTES`, exact METHOD + path →
      access); one middleware reads it for every API request, keyed by the
      router's matched path (`MatchedPath`), never the request's spelling;
      path routed but undeclared → refused (404) and logged as an error;
      declared path, undeclared method → 405 and the handler never runs;
      `Owner` → a valid session (401), plus the CSRF token for a mutation
      (403); `OwnerSteppedUp` → the same, plus a live step-up token bound to
      that method, path and session (403); `Anyone` → no session needed.
- [x] Design: the middleware is a `route_layer` on the API's routes only,
      inside the origin check, so an unknown path stays the router's 404 and
      the setup pages (static, read-only files) are untouched. It hands the
      handler the session it verified (`Extension<Authenticated>`), so the
      handlers stop calling `authenticate` and `csrf_check` themselves; a
      handler that needs a session and runs without one gets no extension
      and axum answers 500 (fails closed). Rejected: a classifier over the
      raw request path (the previous node's approach, which had to
      normalise case and encodings and still missed one); keeping the
      per-handler checks with only a table test (a forgotten check stays
      open).
- [x] Accepted detail 1 (keeps today's behaviour, not a new choice): a
      fourth level, `LoopbackOrOwner`, for `GET /api/status`, which is open
      to a loopback peer today (greenboot and the smoke run read it without
      a session). The owner's three words name the levels a caller can
      have; this one is "the owner, or this machine itself".
- [x] Accepted detail 2 (which refusal comes first, no change in who is
      admitted): the session, CSRF and step-up checks now run before the
      handler reads the body, so a request that is refused anyway gets the
      access refusal (401/403) instead of a body error (400/413/415/422)
      when both apply; and `PUT /api/owner/password` with a weak password
      and no step-up now says 403 "step-up required" instead of 422. The
      step-up token is still consumed only by the handler, after the
      password policy check, as before: the shared check only verifies it
      without consuming (`Grants::valid`).
- [x] Policy applied: EXEC-02 (default-closed, exact METHOD /path, checked
      against the real router with several spellings), EXEC-05 (fails
      closed; route surface pinned), EXEC-03 (step-up bound to method, path
      and session, unchanged).
- [x] Flagged concerns: none routed to the owner.

## 1. Plan
- [x] One sentence: move the API's access decisions out of the handlers
      into one table-driven check that refuses whatever the table does not
      declare.
- [x] Blast radius: `http.rs` handlers' first lines, the API router's
      layering, `stepup.rs` (a read-only `valid`), a new `access.rs`. No
      state format, no page, no dependency changes. Irreversible: nothing.
- [x] Current behaviour characterised: the existing suites (`sign_in.rs`,
      `status_route.rs`, `rename.rs`, `hub_route.rs`, `smoke.rs`, …) stay
      unchanged and must pass on the new code.
- [x] Order: red commit (stub `lookup` that declares nothing, `guarded`
      without the check, the new tests), then the implementation, then docs.
- [x] Riskiest step: moving `authenticate` out of the handlers; a handler
      left calling neither would rely only on the middleware, which is the
      point, and the router-level tests prove the middleware alone closes it.
- [x] Verification defined: the new tests red on the stub and green on the
      implementation; the existing suites green; hand mutants of the check
      killed; the local gate; CI.

## 2. Build
- [ ] New code meets the bar:
- [ ] Clean as you go:
- [ ] Security question:

## 3. Debug
- [x] N/A: a feature (a new control), not a defect fix. The red commit
      still comes first (AGENTS.md §5 spirit, verifier builder rules).

## 4. Verify
- [ ] Unit and integration tests:
- [ ] Watched it work in the running system:
- [ ] Recovery/fallback path: N/A
- [ ] Regression guard proven to fail on the old code:
- [ ] Independent verification: run by the conductor after the PR.
- [ ] Diff matches the plan:

## 5. Close Out
- [ ] Full gate:
- [ ] Scrap sweep:
- [ ] Reviewed per REVIEW.md:
- [ ] Lesson loop:
- [ ] Knowledge layer:
- [ ] Commit messages explain why:

## Skipped items — visible, never silent
- (none yet)

## Evidence log
