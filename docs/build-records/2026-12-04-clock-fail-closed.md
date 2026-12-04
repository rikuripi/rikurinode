# Build Record — sign-in fails closed when the clock moves back or cannot be read (stage 1; #186 H6)

| | |
|---|---|
| **Date** | 2026-12-04 |
| **Author / session** | Hermes agent (Claude Opus 5.5), owner's Hermes chat, on `srv2208811` (no live node) |
| **Branch** | `stage1/clock-fail-closed`, from `main` at `a5db18e`; worktree `/home/hermes/wt/rn-h6-clock` |
| **Commits** | (filled at close-out) |
| **Status** | IN PROGRESS |
| **Change type** | fix |

## 0. Intent — the owner's words

- Issue #186, H6, found by the whole-tree red-team pass on `main` @ `a5db18e` (2026-11-30): a backward or unreadable wall clock revives expired claim codes and sessions. The owner decided on 2026-11-30 to look at it before stage 1 closes.
- The owner, 2026-12-04, in the Hermes chat, after the explanation of options A ("refuse when the clock looks wrong ... the node treats the record as expired. Cost: after a clock reset you may have to sign in again") and B (a clock that cannot go backward): **"We'll implement A on all 3 issues."** Recorded on #186 (issuecomment-7401781652).

## Task Contract

1. **Outcome:** a session or claim code that has expired never works again because the node's clock moved back, and nothing time-based is admitted while the clock cannot be read; the cost is that after a clock rollback the owner signs in again.
2. **Scope:** stage 1 / B0's sign-in (5c.3b), **high-risk** (authentication).
   - `control-plane/crates/rikuri-control/src/session.rs`: a record admits only from its issue time (`issued_unix <= now`) to its expiry; `Store::revoke_all`.
   - `claim.rs`: a claim read before its creation time is `Expired`; `retire` (under the claim lock).
   - `clock.rs` (new): the floor, the latest time the node has seen, seeded at start from the heartbeat file (written every minute, D22) and kept in memory; a reading more than 5 minutes under it is "moved back".
   - `http.rs`: every time-based path reads the clock through the floor. On "moved back": every session revoked, an armed claim code retired, the floor rebased to the new time, a warning logged; then the request goes on. On "unreadable": 503, nothing admitted.
   - `boot.rs`, `apps/rikuri-control-plane/src/main.rs`: the floor built at boot; the heartbeat beats only after the floor has read the clock, so a rollback is handled before the heartbeat records the earlier time, and an unhandled one is never written down.
   - `heartbeat.rs`: its log line for a missing reading says the clock could not be read or trusted.
   - Tests red first; `docs/security/THREAT_MODEL.md` (T5's control, if it names the clock) and `docs/runbooks/install-node.md` only if they describe this behaviour.
   - **Not included:** H7 and H8 (their own tasks); a monotonic or boot-ID clock (option B); a message on the page saying why a session ended (backlog); the claim screen's own arming with an unreadable clock (it arms a code already expired under any readable clock, which fails closed); NTP or chrony configuration.
3. **Done when:**
   - unit: a session record verified before its issue time is refused; a claim read before its creation is `Expired`; the floor reports "moved back" beyond 5 minutes, "unreadable" without a reading, and advances otherwise;
   - through the real HTTPS entry point: a node restarted with its heartbeat 10 days ahead of the clock (the clock moved back 10 days) refuses the session it issued before, retires its armed claim code, and still lets the owner sign in again;
   - the red tests are committed first and seen failing; the fix in its own commit; the local Rust steps pass under `safe-run.sh`; `Full gate (Ubuntu)` passes on the PR; one verifier pass with no open Important finding.
4. **Authority:** the files above; commit, push, a PR to `main`. High-risk: the owner merges. Verifier required.
5. **Limits:** one task; at most two repair cycles and two review rounds. No budget configured; time is reported.

## 0b. Spec

- **Fail closed (T5, EXEC-05).** An unknown or regressed clock never admits more than a correct one would.
- **Why the floor, not only the issue-time check.** A rollback that lands inside a record's lifetime (issued day 1, expired day 30, clock moved from day 45 back to day 20) passes `issued <= now < expires`. Only the node's memory of the latest time it saw catches it.
- **Why revoke on a rollback rather than pause sign-in.** Pausing every sign-in until the clock is ahead of the floor again would lock out an offline node whose clock reset for good. Revoking every session and retiring the claim code removes everything a rollback could revive, then the node works on the new clock; this is the cost the owner accepted ("you may have to sign in again").
- **The heartbeat as the persisted floor.** It already records the latest time every minute (D22) and is read by the boot service as untrusted input; here too only digits and a newline are accepted, anything else gives no floor (logged). No new state file.
- **Slack of 5 minutes.** chrony's small boot-time steps must not sign the owner out; a rollback under 5 minutes can revive at most a record that expired in those 5 minutes.

## 1. Plan

1. Red: the unit tests in `session.rs` and `claim.rs`, and the integration test in `tests/sign_in.rs`. Commit alone; record the red run.
2. Fix: `clock.rs`, the session and claim checks, `http.rs`, `boot.rs`, `main.rs`, `heartbeat.rs`. Commit alone.
3. Local Rust steps under `safe-run.sh`; push; PR; CI; verifier.

## Evidence log

```
(filled as the work happens)
```
