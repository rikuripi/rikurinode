# Build Record — the owner gets past a LAN peer's sign-in lockout with a pass from the node's screen (stage 1; #186 H7)

| | |
|---|---|
| **Date** | 2026-12-04 |
| **Author / session** | Hermes agent (Claude Opus 5.5), owner's Hermes chat, on `srv2208811` (no live node) |
| **Branch** | `stage1/owner-console-pass`, from `main` at `af188bc`; worktree `/home/hermes/wt/rn-h7-lockout` |
| **Commits** | `e988f00` (red), `40916dd` (fix), `caf16b0` (repair 1), and this record's close-out |
| **Status** | COMPLETE (pending the owner's review and merge) |
| **Change type** | fix |

## 0. Intent — the owner's words

- Issue #186, H7, from the whole-tree red-team pass on `main` @ `a5db18e` (2026-11-30): an unauthenticated LAN peer can keep the owner locked out of sign-in and step-up, because both share one node-wide limiter (`http.rs:sign_in`/`step_up`, `signin_limiter`). Over real HTTPS, an attacker making 12 tries an hour admitted the owner 0 times out of 48.
- The owner, 2026-12-04, in the Hermes chat. The option put to them: **"A. A separate way in for you (I'd recommend this). For example, a code shown on the node's own screen lets you past the lockout. Only someone at the machine can see that screen."** Their answer: **"We'll implement A on all 3 issues."** Recorded on #186 (issuecomment-7401781652).

## Task Contract

1. **Outcome:** however many wrong passwords anyone on the LAN sends, the owner can still sign in: with their password and a sign-in pass that a key press shows on the node's screen. An owner already signed in can always step up. The node-wide limiter stays as it is for everyone without a pass.
2. **Scope:** stage 1 / B0 sign-in (5c.3b) and the claim screen (5c.1). **High-risk** (authentication).
   - `control-plane/crates/rikuri-control/src/pass.rs` (new): the sign-in pass. Armed only by Enter on the claim screen of a claimed node; 10 symbols of the claim code's alphabet (about 49.6 bits); only its SHA-256 kept, in `signin-pass.json`, under `signin-pass.lock` (the screen and the daemon are two processes); 15 minutes long, read through the clock floor (H6) with its slack; one use; a new pass replaces the old; five wrong passwords presented with it retire it.
   - `claim.rs`: the code generator and `Code` shared with the pass (`pub(crate)`), no change to the claim.
   - `console.rs`: on a claimed node, the screen offers the pass, and Enter shows one (`Shown::Pass`).
   - `http.rs`: `POST /api/session` takes an optional `pass`. With one: a wrong, expired or used pass is refused (401, as a wrong password) without reading the password and without touching the limiter; a right pass then needs the right password, and is not held by the limiter; a wrong password counts on the pass. Step-up gets its own limiter, which only a signed-in caller can feed.
   - `ui/src/secure/SignIn.svelte`, `ui/src/lib/api.ts` if needed, `ui/src/i18n/en.json`, `ui/src/generated/SignInRequest.ts` (generated), `ui/tests/owner.spec.ts`: while the page waits, it says how to get a pass and takes it beside the password.
   - `docs/runbooks/install-node.md`: a line on the pass where sign-in is described. `docs/security/THREAT_MODEL.md` only if it names the limiter.
   - Tests red first.
   - **Not included:** H8; a per-address limiter (option B, which failed before: register port 19); recovery from a lost password; audit lines over the claim screen (backlog); any change to the claim code.
3. **Done when:**
   - through the real HTTPS entry point: after 5 wrong sign-ins from a peer, the owner's right password alone still waits (429, unchanged), but with a pass armed at the console it opens a session (201); the same pass then is refused; a wrong pass with the right password is refused (401) and neither feeds nor clears the limiter; five wrong passwords with a right pass retire it; an expired pass is refused; with the sign-in limiter blocked, a signed-in owner's step-up with the right password is granted (201), and step-up's own wrong tries are still delayed;
   - unit: the pass's file holds no pass in clear; a new pass replaces the old; the screen shows the pass on a claimed node and never on an unclaimed one;
   - UI: the wait shows the pass field and its explanation; a pass typed during the wait can be sent, and is sent once, in the body;
   - the red tests committed first and seen failing; local Rust steps pass under `safe-run.sh`; `svelte-check` and `vite build` pass locally; `Full gate (Ubuntu)` (which runs the UI's render tests) and `Rust mutants (changed lines)` pass on the PR; one verifier pass with no open Important finding.
4. **Authority:** the files above; commit, push, a PR to `main`. High-risk: the owner merges. Verifier required.
5. **Limits:** one task; at most two repair cycles and two review rounds. No budget configured; time is reported.

## 0b. Spec

- **Why the console.** Only someone at the machine sees its screen: the same proof of presence the claim code already rests on (5c.1). A LAN peer cannot arm, read or exhaust a pass.
- **Why the password is still needed.** The pass proves presence, not ownership; a guest at the node must not get in with it. It lifts only the wait.
- **Why a wrong pass counts nowhere.** If wrong passes retired the pass or fed the limiter, the peer could lock the owner out again by sending passes. With about 49.6 bits and 15 minutes, guessing is hopeless: at 1,000 tries a second, about 10⁻⁹ over a pass's life. The check is one SHA-256 and a constant-time compare, with no argon2id, so a flood of passes costs the node little and never reaches the password check.
- **Why SHA-256 here and argon2id for the claim.** The claim code lives 24 hours and opens the node to its first owner; the pass lives 15 minutes and opens nothing without the password. A slow hash would make each wrong pass expensive for the node, which is the flood above.
- **Why five wrong passwords retire the pass.** Only someone who saw the screen has the pass; five tries are enough for typos, and a retired pass costs one more key press at the node.
- **Why step-up gets its own limiter, not a pass.** Step-up needs a session, which only the owner has; the peer could only block it through the shared limiter. A separate limiter keeps step-up's guessing delay and removes the peer's reach.
- **A pass is used once**, removed under the lock after the password is accepted; of two requests with the same pass, only the one that removes it opens a session.

## 1. Plan

1. Red: integration tests in `tests/sign_in.rs`, unit tests in `console.rs`; `pass.rs` as a stub that compiles and refuses everything, the console showing nothing new. Commit; record the red run.
2. Fix: `pass.rs`, `claim.rs`, `console.rs`, `http.rs`, the claim screen in `apps/rikuri-control-plane/src/main.rs` if it needs the new variant.
3. UI: the page, its text, the generated type, the render tests.
4. Runbook line. Local checks; push; PR; CI; verifier.

## 3. Debug

- **Reproduced** by the red-team pass (#186) and here by the red tests below.
- **Red commit** `e988f00` (tests, and `pass.rs` as a stub that refuses everything). Red run on this host, `SAFE_RUN_ALLOW_NO_NAMESPACE=1 scripts/quality/safe-run.sh scripts/cargo.sh test --locked -p rikuri-control`:
  - lib: `FAILED. 209 passed; 3 failed`: `console::tests::a_claimed_node_offers_a_sign_in_pass_and_no_code`, `console::tests::a_pass_is_shown_with_how_long_and_how_often_it_works`, `console::tests::enter_on_a_claimed_node_shows_a_sign_in_pass_and_arms_no_claim`;
  - `--test sign_in`: `FAILED. 13 passed; 5 failed`: `a_pass_from_the_screen_lets_the_owner_past_a_peers_lockout_once`, `a_pass_needs_the_password_and_five_wrong_ones_retire_it`, `a_wrong_pass_is_refused_and_touches_neither_the_wait_nor_the_pass` (each: `no sign-in pass shown: Claimed`), `an_expired_pass_is_refused` (the stub cannot arm), `a_peers_lockout_never_holds_the_owners_step_up` (`left: 429, right: 201`, `{"error":"too many tries","retry_after_seconds":1}`).
- **Root cause, the class:** one shared counter that anyone on the network can fill, guarding the owner's only way in. The design choice (`limiter.rs:1-3`) stays for sign-in without a pass.
- **Siblings swept:** the claim's limiter (`claim_limiter`) has the same shape, but on an unclaimed node the console's re-arm already lifts it (`wrong_codes_are_counted_on_disk_delayed_and_lifted_by_a_console_re_arm`). Step-up: fixed here. No other limiter exists.

## 4. Verify

- **Tests changed after the red commit, with the reason:** `a_pass_from_the_screen_lets_the_owner_past_a_peers_lockout_once` also checks that the pass clears the wait (a plain sign-in then opens a session), and `one_pass_sent_twice_at_once_opens_one_session` was added: two hand mutants survived the first version (no `record_success` after a pass sign-in; `finish`'s answer ignored). Both are stricter; no assertion was removed. The concurrency test ran 25 times in a row on this host, 25 passes, because argon2id makes each password check far longer than the requests' start.
- **Two console unit tests replaced, with the reason:** `enter_on_a_claimed_node_arms_nothing` and `a_claimed_node_offers_no_code` said the old behaviour this task changes (the owner's option A): on a claimed node Enter now arms a pass. Their replacements keep the old checks that still hold: no claim code is armed or shown on a claimed node.
- **Hand mutations, each seen caught:** the pass's retirement check removed; its expiry check removed; `live` ignored; retirement writing the file instead of removing it; the wrong-password count removed; `finish`'s answer ignored; the limiter not cleared after a pass sign-in. CI's `Rust mutants (changed lines)` is the full run.
- **The generated type:** ts-rs copies a field's doc comment into `SignInRequest.ts` with a trailing space, which gate step 6 refuses; the field's comment is a plain one.

### Repair 1 (verifier round 1: FAIL, three Important findings)

Report: `/home/hermes/reviews/rikurinode/h7-owner-console-pass-verifier-r1.md`.

- **I1: one pass gave unlimited password guesses sent at once.** `check` took no lock and a wrong password was counted only after argon2id, so concurrent tries all passed the check (the verifier: 11 wrong and the right one at once gave `[401 ×11, 201]`). This also left argon2id's memory unbounded per pass. Fixed: `pass::begin` counts the try under the lock when it begins, before the password is checked, and the fifth is the last let through; `count_wrong_password` is gone (the count is taken at the start). The pass's file I/O now runs on `spawn_blocking`, as the claim's does (nit 3). Test: `five_guesses_sent_at_once_end_the_pass_before_any_more`, five wrong guesses together and the right password 200 ms after: the right one is refused and exactly five tries are on disk. Run against `40916dd`'s code in a scratch copy it fails (the pass file is removed after the fifth late count, so the on-disk check finds none). On this host the late right password was refused there too, because the five argon2id checks finished within 200 ms; the on-disk count is what tells the two apart. 15 runs in a row on the repaired code: 15 passes.
- **I2: `LIFETIME_SECS = 15 + 60` survived.** Test: `a_pass_lives_fifteen_minutes`, in literal seconds (899 live, 900 not).
- **I3: Full gate and Rust mutants red.** `text-keys.spec.ts` finds keys only in `t('…')` calls, so `t(withPass ? '…' : '…')` hid two keys: now `withPass ? t('…') : t('…')`. The second missed mutant was `PassError`'s `Display` (nit 1): `an_error_says_it_is_the_sign_in_pass`.
- **Nits:** 2 fixed (`main.rs`'s `claim_screen` doc and `rikuri-claim-screen.service`'s header comment name the pass; a comment-only change to an image file, not a protected path); 4 fixed: with the clock unreadable, Enter on the claim screen arms nothing and says why, instead of arming a code at time 0 that could never work (`main.rs`, which has no test harness; this changes the unclaimed node's case too, where the code armed at 0 was already expired); 5 put to the owner in the PR (the cost: anyone at the machine gets five password guesses per Enter, with no wait; step-up's limiter keeps sign-in's settings, 5 tries then doubling to a 300 s cap).
- **Tests changed after repair 1, with the reason:** `pass.rs`'s unit tests use `begin` where they used `check` and `count_wrong_password` (the function I1 removed); `wrong_passwords_count_and_the_fifth_retires_the_pass` became `each_try_is_counted_as_it_begins_and_the_fifth_is_the_last`, which is stricter: it checks the count as each try begins. Added: `a_wrong_pass_begins_nothing_and_counts_nothing`.

### Verifier round 2: PASS

Report: `/home/hermes/reviews/rikurinode/h7-owner-console-pass-verifier-r2.md`. I1–I3 fixed: with one pass and 11 wrong passwords plus the right one sent at once, five rounds each ran exactly five password checks and refused all twelve; the new concurrency test passed 40/40 idle, 30/30 under CPU overload and fails 3/3 on `40916dd`'s code; 17 of 17 hand mutants caught. CI on `caf16b0`: `Full gate (Ubuntu)` (607 render tests), `Rust mutants (changed lines)` (44 tested: 32 caught, 12 unviable, 0 missed), the OS image, the VM rollback drill and the USB install, all passed.

Nits, listed (not fixed, to keep the reviewed head): A, the concurrency test leans on a 200 ms head start; sending more than five wrong guesses at once and checking the on-disk count would drop it (its timing can only make it fail on a very slow runner, never pass without the fix). B, the PR body's Evidence section: updated.

## Done

DONE, with 1 repair and 2 review rounds. Not yet proven, by design: the pass on the N150's real console (the stage 1 drill on the N150 can include it), and the claim screen's unreadable-clock message (`main.rs` has no test harness).

## Evidence log

```
Host srv2208811 (no live node), worktree /home/hermes/wt/rn-h7-lockout, SAFE_RUN_ALLOW_NO_NAMESPACE=1 (AGENTS.md §7).

Gate steps run locally (step 1 needs docker; step 8's render tests run in CI):
 2  check_guard_wiring.py -> 0; guard_policy.py --check -> 0; unittest .claude/hooks -> 0
 3  unittest scripts/quality/tests -> 0 "OK (skipped=6)"; unittest image/tests -> 0 "OK"
 4  repo_hygiene.py . -> 0
 5  shellcheck -> 0
 6  git diff --check -> 0
 7  secret-scan.sh -> "no leaks found"
 8  (as AGENTS.md §7 says, under Node 22.23.4) npm ci --ignore-scripts; npm run check -> "svelte-check found 0 errors
    and 0 warnings"; npm run build -> built. Render tests (ui/tests/owner.spec.ts, two new): CI.
 9  cargo fmt --all --check; clippy --workspace --all-targets --locked --offline -D warnings -> 0;
    safe-run.sh cargo test --workspace --locked --offline -> 283 passed, 0 failed
10  cargo deny check -> "advisories ok, bans ok, licenses ok, sources ok"
11  advisory_audit_age.py: CI (no token here).
```
```
Repair 1, same host:
cargo fmt --all --check; clippy --workspace --all-targets --locked --offline -D warnings -> 0
safe-run.sh cargo test --workspace --locked --offline -> 287 passed, 0 failed
ui: npm run check -> 0 errors, 0 warnings; npm run build -> built
git diff --check -> 0; image/tests -> OK
```