# Build Record — B0.4: every API route declares who may call it

| | |
|---|---|
| **Date** | 2026-12-10 |
| **Author / session** | Hermes builder (claude-opus-5-5), unattended under the conductor |
| **Branch** | `b0.4/route-policy` (worktree `~/wt/rikurinode-b0-4-route-policy`) |
| **Commits** | `089f5f7` (red), `8c88c12` (the check), `6530f12` (docs), `752f1d6` (ratchet repair), `343dc24` (record; the reviewed head), then the closeout (README nit N1 and this record) |
| **Status** | VERIFIER PASS round 1; awaiting the owner's merge (high-risk) |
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
      without consuming (`Grants::valid`). A token that is not good at the
      password route (another action, another session, expired) is burned
      by the shared check, as `consume` burned it before (EXEC-03).
- [x] Accepted detail 3 (exact methods, EXEC-02): a method the table does
      not declare at a declared path is now the check's 405, with a JSON
      `ErrorReply` body and `Allow` naming the declared methods, instead of
      axum's empty 405; and `HEAD` on the API's GET routes, which axum
      answered automatically, is now 405 too (no caller uses it:
      `git grep` finds no HEAD request in `scripts/`, `image/`, `ui/src`).
      The setup pages, outside the API, are unchanged.
- [x] Accepted detail 4 (no new dependency): axum's `matched-path` feature
      is enabled in `control-plane/Cargo.toml` (part of the pinned axum
      0.8.9, no new crate; `Cargo.lock` unchanged; it is in axum's default
      features, which the workspace turns off).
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
- [x] New code meets the bar: the table is `const` data, the lookup exact
      string comparison (no case folding, no trimming), keyed by the
      router's `MatchedPath`; the check fails closed (a request without a
      matched path is looked up as `""`, which nothing declares; a handler
      that needs a session and gets none answers 500 from axum's
      `Extension` extractor).
- [x] Clean as you go: the per-handler `authenticate` and `csrf_check`
      calls are gone from all eight handlers that had them; the status
      handler's own loopback test is gone (the check does it).
- [x] Security question: yes, authentication. Gate: `access_check`
      (`http.rs`) over `access::ROUTES`. Proof: `tests/route_policy.rs`
      (eight tests), the unit tests in `access.rs` and `stepup.rs`, the
      unchanged suites, and 18 hand mutants (evidence log).

## 3. Debug
- [x] N/A: a feature (a new control), not a defect fix. The red commit
      still comes first (AGENTS.md §5 spirit, verifier builder rules).

## 4. Verify
- [x] Unit and integration tests: `cargo test --workspace`: every suite
      green (evidence log), the existing ones unchanged.
- [x] Watched it work in the running system: the built daemon on
      loopback, probed with curl (evidence log, "end to end").
- [x] Recovery/fallback path: N/A.
- [x] Regression guard proven to fail on the old code: red commit
      `089f5f7`: six of the seven new integration tests and two of the
      four `access.rs` unit tests failed as assertions (evidence log).
- [x] Independent verification: verifier PASS, round 1 of 2, at
      `343dc24` (openai-codex/gpt-5.6-sol; report
      `~/reviews/rikurinode/pr214-343dc24b6-r1.md`, outside git). No
      Important finding; one nit, N1 (see §5).
- [x] Diff matches the plan; deviations: accepted details 3 and 4 (found
      while building); test changes after the red commit, each with its
      reason: (a) the step-up test's last case presented a token another
      session had already presented; the shared check burns it (EXEC-03,
      as `consume` always did), so the test now asserts the burn and mints
      a fresh token for the success case; (b) a new test,
      `a_refused_method_names_the_declared_ones_in_allow`, added to kill the
      `Allow` mutant M13; (c) the sweep's undeclared-method loop also sends
      `HEAD` (accepted detail 3). No assertion was loosened.

## 5. Close Out
- [x] Full gate: `RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh` at
      `752f1d6` on this server (no live node; Docker for `ui.sh` only):
      `full-gate: all 11 steps passed`, exit 0; smoke `RESULT PASS 29/29
      checks` (evidence log). The first run, at `6530f12`, failed step 3:
      the debt ratchet refused the new test file's
      `#![allow(clippy::unwrap_used, clippy::expect_used)]`
      (`rust_lint_allows: 12 is above its floor 11`). Repair `752f1d6`
      moves the tests into a `#[cfg(test)]` module, where clippy.toml's
      `allow-unwrap-in-tests` covers the helpers, so no attribute silences
      a lint; no test changed, the floor is untouched. CI's `Full gate
      (Ubuntu)` stays the authority. Limits used: one repair cycle (this
      one) of two.
- [x] Scrap sweep: nothing left behind; the mutant and end-to-end scripts
      live in the session's scratch folder, outside the repository.
- [x] Reviewed per REVIEW.md: verifier PASS round 1 at `343dc24`; CI
      `Full gate (Ubuntu)` green at that head
      (https://github.com/rikuripi/rikurinode/actions/runs/48659912699).
      Used: one review round of two, one repair cycle of two.
- [x] Nit dispositions: N1 (README's control-plane paragraph named three
      access levels, not the fourth, LoopbackOrOwner for `/api/status`):
      fixed in the closeout commit, README only. The closeout changes no
      code, test, workflow or control; CI runs again on the final head,
      and the review stands for `343dc24`'s code.
- [x] Lesson loop: N/A (no repeated mistake).
- [x] Knowledge layer: README (control plane paragraph) and THREAT_MODEL
      T5 describe the control; no help page or runbook covers API access.
- [x] Commit messages explain why.

## Skipped items — visible, never silent
- Backlog, not this task: `lib.rs`'s crate comment still says the
  interfaces to systemd, Podman, LND and bitcoind "come with B0.3".

## Evidence log

Red run, commit `089f5f7` (stub `lookup` declares nothing; `guarded`
without the check), through `safe-run.sh`:

```
test a_method_a_declared_path_does_not_declare_is_refused_and_never_runs ... FAILED
test a_route_the_table_does_not_declare_is_refused_and_never_runs ... FAILED
test the_route_surface_is_pinned ... ok
test an_owner_route_whose_handler_checks_nothing_still_needs_a_session ... FAILED
test the_status_route_is_open_to_loopback_and_needs_a_session_from_anyone_else ... FAILED
test a_stepped_up_route_whose_handler_checks_nothing_still_needs_the_step_up ... FAILED
test every_declared_route_answers_as_declared_in_every_spelling ... FAILED
assertion `left == right` failed: POST /api/setup: ran  (left: 200)
assertion `left == right` failed: GET /api/extra signed in false: ran  (left: 200)
assertion `left == right` failed: GET /api/hub: ran  (left: 200)
assertion `left == right` failed: no token: ran  (left: 200)
assertion `left == right` failed: POST /api/step-up: Failed to deserialize the JSON body
  into the target type: missing field `password` at line 1 column 2  (left: 422)
test result: FAILED. 1 passed; 6 failed
access::tests::a_method_a_declared_path_does_not_declare_is_refused ... FAILED
access::tests::each_declared_route_is_found_with_its_access ... FAILED
test result: FAILED. 2 passed; 2 failed
```

Green, commit `8c88c12`, `safe-run.sh ../scripts/cargo.sh test --locked
--offline --workspace` (exit 0; `cargo fmt --all --check` and `clippy
--all-targets -- -D warnings` clean before it):

```
unittests src/lib.rs      ok. 308 passed; 0 failed
address_change.rs         ok. 2 passed
hub_route.rs              ok. 6 passed
identity.rs               ok. 2 passed
plain_listener.rs         ok. 4 passed
rename.rs                 ok. 22 passed
route_policy.rs           ok. 8 passed
sign_in.rs                ok. 20 passed
smoke.rs                  ok. 8 passed
status_route.rs           ok. 4 passed
ui_pages.rs               ok. 9 passed
unittests src/main.rs     ok. 2 passed
```

Hand mutants (`mutate.sh`, each against `cargo test -p rikuri-control`
through `safe-run.sh`; every mutant compiles):

```
M1 lookup ignores the method: CAUGHT
M2 undeclared method reads as undeclared path: CAUGHT
M3 lookup folds case: CAUGHT
M4 methods_at empty: CAUGHT
M5 Anyone needs a session: CAUGHT
M6 everyone counts as loopback: CAUGHT
M7 no CSRF on mutations: CAUGHT
M8 no step-up check: CAUGHT
M9 any step-up token passes: CAUGHT
M10 a refused token is not burned: CAUGHT
M11 undeclared route admitted as Anyone: CAUGHT
M12 access layer removed: CAUGHT
M13 Allow header dropped: CAUGHT
M14 valid ignores expiry: CAUGHT
M15 valid ignores the session: CAUGHT
M16 valid ignores the action: CAUGHT
M17 no matched path admitted: SURVIVED
M18 Owner never needs a session (OwnerSteppedUp keeps it): CAUGHT
```

M17 survived because its branch was unreachable: axum sets `MatchedPath`
for every request a route layer sees. The branch was removed: a missing
matched path is now looked up as `""`, which `lookup` reports undeclared
(pinned by `other_spellings_and_unknown_paths_are_undeclared`, which
includes `""`), so no separate code path is left to mutate.

End to end: the built `rikuri-control-plane` started on loopback
(`RIKURI_STATE_DIR` a fresh folder, `RIKURI_LISTEN=127.0.0.1:18443`,
`RIKURI_HTTP_LISTEN=127.0.0.1:18080`), the CA fetched from the plain
listener, then `curl --path-as-is --cacert ca.crt` against the API:

```
== no session
GET     /api/setup                         -> 200  {"claimed":false,"claim":"armed","ca_fingerprint_sha256":"CE:20:4B:CB:0A:6D:B3:91:4F:7E:CB
GET     /api/status                        -> 200  {"observed_unix":1796940276,"overall":"unknown","control_plane":{"version":"0.1.0","pid":2
GET     /api/hub                           -> 401  {"error":"sign-in required"}
GET     /api/session                       -> 401  {"error":"sign-in required"}
PUT     /api/node/name                     -> 401  {"error":"sign-in required"}
PUT     /api/owner/password                -> 401  {"error":"sign-in required"}
== other spellings
GET     /API/hub                           -> 404
GET     /api/Hub                           -> 404
GET     /api/hub/                          -> 404
GET     /api/%68ub                         -> 404
GET     /api/x/../hub                      -> 404
GET     /api//hub                          -> 404
GET     /api/node/name/suggestion/         -> 404
== methods the table does not declare
POST    /api/setup                         -> 405 allow: GET  {"error":"method not allowed"}
PATCH   /api/session                       -> 405 allow: POST, GET, DELETE  {"error":"method not allowed"}
GET     /api/owner/password                -> 405 allow: PUT  {"error":"method not allowed"}
== daemon log (access lines)
WARN rikuri_control::http: a method the route does not declare refused method=POST path="/api/setup"
WARN rikuri_control::http: a method the route does not declare refused method=PATCH path="/api/session"
WARN rikuri_control::http: a method the route does not declare refused method=GET path="/api/owner/password"
```

(`/api/status` answers without a session because curl connects from
loopback, as greenboot and the smoke run do.)

Local full gate at `752f1d6` (`$TMPDIR/b04-gate2.log`, excerpts; the
`smoke: RESULT FAIL` line inside step 9's `cargo test` is the output of the
negative test `a_failed_smoke_run_exits_one`):

```
== 8/11 the setup pages: ... 607 passed (2.0m)
== 9/11 Rust: ...
test result: ok. 308 passed; 0 failed   (lib)
test result: ok. 8 passed; 0 failed     (route_policy)
test result: ok. 20 passed; 0 failed    (sign_in)
PASS HTTPS /api/hub without a session is refused (401)
PASS HTTPS a host that is not the node is refused (421)
PASS HTTPS a sign-in from another origin is refused (403)
smoke: RESULT PASS 29/29 checks
== 10/11 Rust dependencies: licences, advisories, bans and sources
== 11/11 the weekly advisory audit's last run on main
full-gate: all 11 steps passed
gate exit=0
```
