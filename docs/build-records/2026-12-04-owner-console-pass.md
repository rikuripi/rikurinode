# Build Record — the owner gets past a LAN peer's sign-in lockout with a pass from the node's screen (stage 1; #186 H7)

| | |
|---|---|
| **Date** | 2026-12-04 |
| **Author / session** | Hermes agent (Claude Opus 5.5), owner's Hermes chat, on `srv2208811` (no live node) |
| **Branch** | `stage1/owner-console-pass`, from `main` at `af188bc`; worktree `/home/hermes/wt/rn-h7-lockout` |
| **Commits** | (filled at close-out) |
| **Status** | IN PROGRESS |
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

## Evidence log

```
(filled as the work happens)
```
