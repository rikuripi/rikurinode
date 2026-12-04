# Build Record — sign-in fails closed when the clock moves back or cannot be read (stage 1; #186 H6)

| | |
|---|---|
| **Date** | 2026-12-04 |
| **Author / session** | Hermes agent (Claude Opus 5.5), owner's Hermes chat, on `srv2208811` (no live node) |
| **Branch** | `stage1/clock-fail-closed`, from `main` at `a5db18e`; worktree `/home/hermes/wt/rn-h6-clock` |
| **Commits** | (filled at close-out) |
| **Status** | VERIFIED (repair 2 in PR #189: verifier PASS; #188 merged at its round-2 head) |
| **Change type** | fix |

## 0. Intent — the owner's words

- Issue #186, H6, found by the whole-tree red-team pass on `main` @ `a5db18e` (2026-11-30): a backward or unreadable wall clock revives expired claim codes and sessions. The owner decided on 2026-11-30 to look at it before stage 1 closes.
- The owner, 2026-12-04, in the Hermes chat, after the explanation of options A ("refuse when the clock looks wrong ... the node treats the record as expired. Cost: after a clock reset you may have to sign in again") and B (a clock that cannot go backward): **"We'll implement A on all 3 issues."** Recorded on #186 (issuecomment-7401781652).

## Task Contract

1. **Outcome:** a session or claim code that has expired never works again because the node's clock moved back, and nothing time-based is admitted while the clock cannot be read; the cost is that after a clock rollback the owner signs in again.
2. **Scope:** stage 1 / B0's sign-in (5c.3b), **high-risk** (authentication).
   - `control-plane/crates/rikuri-control/src/session.rs`: a record admits only from its issue time (`issued_unix <= now`) to its expiry; `Store::revoke_all`.
   - `claim.rs`: a claim read before its creation time is `Expired`; `expire` (under the claim lock).
   - `clock.rs` (new): the floor, the latest time the node has seen, kept in memory and saved in its own state file, `clock-floor`, with every heartbeat (D22); loaded at start as the later of that file and a heartbeat still on disk. A reading more than 5 minutes under it is "moved back". (Repair 1: the first version used only the heartbeat, which the boot service removes at every boot; verifier I-1.)
   - `http.rs`: every time-based path reads the clock through the floor. On "moved back": every session revoked, an armed claim code expired, the floor rebased to the new time, a warning logged; then the request goes on. On "unreadable": 503, nothing admitted. `App::clock_tick`: the reading, then the floor saved.
   - `boot.rs`: the floor loaded at boot; `boot_with_clock`, so tests can move the clock back or make it unreadable (repair 1, verifier I-2). `apps/rikuri-control-plane/src/main.rs`: the heartbeat beats through `clock_tick`, so a rollback is handled before the heartbeat records the earlier time, an unhandled one is never written down, and the floor is saved for the next boot.
   - `heartbeat.rs`: its log line for a missing reading says the clock could not be read or trusted.
   - Tests red first; `docs/security/THREAT_MODEL.md` (T5's control, if it names the clock) and `docs/runbooks/install-node.md` only if they describe this behaviour.
   - **Not included:** H7 and H8 (their own tasks); a monotonic or boot-ID clock (option B); a message on the page saying why a session ended (backlog); the claim screen's own arming with an unreadable clock (it arms a code already expired under any readable clock, which fails closed); NTP or chrony configuration.
3. **Done when:**
   - unit: a session record verified before its issue time is refused; a claim read before its creation is `Expired`; the floor reports "moved back" beyond 5 minutes, "unreadable" without a reading, and advances otherwise;
   - through the real HTTPS entry point, across a restart with the heartbeat removed as the boot service does: a node whose clock moved back 10 days refuses the session it issued before, and still refuses it once the clock is right again (revoked); expires its armed claim code; still lets the owner sign in; a clock 1 minute back signs nobody out; an unreadable clock answers 503 to every time-based route, the same to the right and the wrong password;
   - the red tests are committed first and seen failing; the fix in its own commit; the local Rust steps pass under `safe-run.sh`; `Full gate (Ubuntu)` passes on the PR; one verifier pass with no open Important finding.
4. **Authority:** the files above; commit, push, a PR to `main`. High-risk: the owner merges. Verifier required.
5. **Limits:** one task; at most two repair cycles and two review rounds. No budget configured; time is reported.

## 0b. Spec

- **Fail closed (T5, EXEC-05).** An unknown or regressed clock never admits more than a correct one would.
- **Why the floor, not only the issue-time check.** A rollback that lands inside a record's lifetime (issued day 1, expired day 30, clock moved from day 45 back to day 20) passes `issued <= now < expires`. Only the node's memory of the latest time it saw catches it.
- **Why revoke on a rollback rather than pause sign-in.** Pausing every sign-in until the clock is ahead of the floor again would lock out an offline node whose clock reset for good. Revoking every session and retiring the claim code removes everything a rollback could revive, then the node works on the new clock; this is the cost the owner accepted ("you may have to sign in again").
- **The floor's own file, saved with the heartbeat.** The heartbeat cannot carry it: `rikuri-boot-cause` reads and removes it at every boot, before the control plane starts (its test `test_the_heartbeat_is_read_once_and_removed`). `clock-floor` holds the floor itself, not the reading, so restarts cannot walk it down by the slack. Both files are read as untrusted input: only digits and a newline, anything else gives no floor (logged).
- **Slack of 5 minutes.** chrony's small boot-time steps must not sign the owner out; a rollback under 5 minutes can revive at most a record that expired in those 5 minutes.

## 1. Plan

1. Red: the unit tests in `session.rs` and `claim.rs`, and the integration test in `tests/sign_in.rs`. Commit alone; record the red run.
2. Fix: `clock.rs`, the session and claim checks, `http.rs`, `boot.rs`, `main.rs`, `heartbeat.rs`. Commit alone.
3. Local Rust steps under `safe-run.sh`; push; PR; CI; verifier.

## 3. Debug

- **Reproduced** by the red-team pass (#186) and again here by the red tests below, on `main`'s code.
- **Red commit** `0725c47` (tests only). Red run on this host, `SAFE_RUN_ALLOW_NO_NAMESPACE=1 scripts/quality/safe-run.sh scripts/cargo.sh test --locked -p rikuri-control`:
  - lib: `test result: FAILED. 200 passed; 3 failed`: `claim::tests::a_claim_read_before_its_creation_is_expired`, `session::tests::a_record_read_before_its_issue_time_is_refused`, `session::tests::a_session_expired_then_read_with_the_clock_moved_back_stays_refused`;
  - `--test sign_in`: `10 passed; 2 failed`: `a_clock_moved_back_revokes_every_session_and_sign_in_still_works` (`the old session is revoked: {"csrf_token":…,"issued_unix":1796360401,…}`, status 200) and `a_clock_moved_back_retires_the_armed_claim_code` (`left: "armed"`). `a_clock_a_minute_behind_the_heartbeat_keeps_the_session` passed, as a guard of the slack should.
- **Root cause, the class:** expiry judged against a wall clock taken on trust: no check that time only moves forward, and an unreadable clock read as 0 (`unwrap_or(0)`).
- **Siblings swept:** every `unix_now()` caller. `http.rs` (all routes) now goes through the floor. `boot.rs` (the node file's `created_unix`, the first claim) and `main.rs` (`rearm-claim`, the claim screen's Enter) keep `unwrap_or(0)`: with an unreadable clock they arm a code created and expiring in 1970, which every readable clock reads as expired, so it fails closed; the node file's date is informational. Step-up grants use `Instant` (monotonic) and are unaffected. The sign-in limiter uses `Instant` too.

## 4. Verify

- **Fix commit** `10b13ba` (tests unchanged after the red commit, except `clock.rs`'s own new tests).
- During the fix, `a_clock_moved_back_retires_the_armed_claim_code` still failed once (`left: "armed"`): `/api/setup` and `/api/claim` loaded the claim before reading the clock, so the rollback retired the file on disk after the old copy was read. Both now read the clock first. Sign-in also reads it before the password, so a 503 never says the password was right.

### Repair 1 (verifier round 1: FAIL, two Important findings)

Report: `/home/hermes/reviews/rikurinode/h6-clock-fail-closed-verifier-r1.md`.

- **I-1: the floor did not survive a reboot.** `rikuri-boot-cause` removes the heartbeat at boot, so `Floor::from_heartbeat` found none and the floor started at 0; the verifier reproduced a revived session with the real boot step between two runs. Fixed: `clock-floor`, saved by `App::clock_tick` with each heartbeat; `Floor::load`.
- **I-2: a surviving mutant**, `Reading::Unreadable => Some(0)`, because no test could make the clock unreadable. Fixed: `boot::boot_with_clock`, and the HTTPS test `an_unreadable_clock_admits_nothing_and_says_nothing_about_the_password`.
- **Tests changed after the red commit, with the reason:** the two rollback tests in `tests/sign_in.rs` now restart through `Node::start_over_with_clock` with a clock 10 days back, after a heartbeat tick and with the heartbeat removed (`reboot`), instead of writing a heartbeat ahead of the clock: the old setup stood in for a floor the real boot removes, which is how I-1 went unseen. The two rollback tests are stricter than before: the session test also checks the old session is still refused with the clock right again, before any sign-in (a sign-in prunes records it does not admit, which would hide a missing revocation); the claim test expects `expired` (nit 3: `retired` made the page say "too many wrong codes"). The slack test became `a_clock_a_minute_back_keeps_the_session`, which was looser, not stricter: it made no request on the moved clock (verifier round 2, R2-I1; repaired in repair 2).
- **Hand mutations of the repair, each seen caught:** `Floor::load` reading only the heartbeat → `a_clock_moved_back_revokes_every_session_and_sign_in_still_works` and `a_clock_moved_back_expires_the_armed_claim_code` FAILED; `Reading::Unreadable => Some(0)` → `an_unreadable_clock_admits_nothing_and_says_nothing_about_the_password` FAILED.
- **Nits:** 1 (the heartbeat wrote the reading, so restarts could lower the floor) fixed by saving the floor itself; 3 fixed (`expire`, not `retire`); 4 fixed in this record; 2 goes to the owner in the PR (the floor, revoke-all and the 5-minute slack go beyond "earlier than the record's issue time"); 5 accepted: if the claim cannot be expired the floor is not rebased, so every time-based route answers 503 until the state folder is writable again, which fails closed and is logged as an error. Also accepted: a code the claim screen arms on a moved-back clock in the minute before the daemon notices is expired with the rest; Enter arms another.

### Verifier round 2 and repair 2

Report: `/home/hermes/reviews/rikurinode/h6-clock-fail-closed-verifier-r2.md`. I-1 and I-2 fixed (I-1 reproduced fixed with the real `rikuri-boot-cause` step between runs). New Important finding **R2-I1**: the rewritten slack test asked nothing on the moved clock, so `SLACK_SECS = 0` survived, and CI's `Rust mutants (changed lines)` missed `clock.rs:25:31` `*→+` and `*→/` (and `claim.rs:242:21` `||→&&`, an equivalent mutant of `expire`'s guard). Under AGENTS.md §5 a new Important finding in the follow-up goes to the owner; asked in the Hermes chat (timed out) and on Telegram, 2026-12-04.

Owner's answer (Telegram, 2026-12-04): push repair 2 and run one more verifier pass. #188 had already been merged at its round-2 head (`ad78f48`), so repair 2 went to `main` as its own PR, #189 (branch `stage1/clock-slack-test`, cherry-picked unchanged).

Repair 2:
- `a_clock_a_few_minutes_back_keeps_the_session`: the session is asked on a clock 4 minutes back (inside the 5-minute slack, beyond the 65 s of the `*→+` mutant), then with the clock right again. Reason for the test change: R2-I1.
- That request showed the issue-time check had no slack: a session issued moments before a small step back was refused, against the slack's purpose ("chrony's small steps at boot must not sign the owner out"). `verify_record` and `ClaimFile::state` now allow the same `SLACK_SECS` before the issue or creation time; the unit tests check both edges (`NOW - SLACK_SECS` admits, one second more refuses). A rollback beyond the slack is still refused by these checks, and any rollback beyond it by the floor.
- `claim::expire`'s guard is only `retired` (the `expires_unix == 0` half was equivalent: expiring twice writes the same file).
- Hand mutations, each seen caught by `a_clock_a_few_minutes_back_keeps_the_session`: `SLACK_SECS = 5 + 60`, `5 / 60`, `0`.
- `cargo fmt --check`, clippy `-D warnings`: 0. `safe-run.sh cargo test --workspace --locked --offline`: 269 passed, 0 failed.
- Round-2 nits 1 and 2 (no test of `main.rs`'s wiring to `clock_tick`; none of boot's own `now` under a moved clock) are listed for the backlog: `main.rs` has no test harness today.

### Verifier pass on repair 2 (PR #189, owner-approved)

Report: `/home/hermes/reviews/rikurinode/pr189-650bee4f4-r1.md`, head `650bee4`, base `85e2f85`. **VERDICT: PASS**, no Important findings. The verifier reproduced R2-I1's red run independently (a 401 on the moved clock without the slack) and ran cargo-mutants on the diff: 17 mutants, 16 caught, 1 unviable, none missed. CI on #189: `Full gate (Ubuntu)` pass, `Rust mutants (changed lines)` pass.

- **Nit 1** (this record stale): fixed here.
- **Nit 2** (no separate red commit for repair 2; the red run described, not quoted): accepted; the verifier's independent reproduction stands in for it.
- **Nit 3** (`expire` writes again for an already-expired claim, so http.rs:158 logs `claim_expired = true` for a code already expired; log only): for the backlog.
- **Nit 4** (carried from round 2: no test of `main.rs`'s wiring to `clock_tick`, nor of boot's own `now` on a moved clock): for the backlog.

## Evidence log

```
Host srv2208811 (no live node), worktree /home/hermes/wt/rn-h6-clock, SAFE_RUN_ALLOW_NO_NAMESPACE=1 (AGENTS.md §7).
ui/dist copied from the main checkout's build of 2026-11-29 (after the last ui/ change, 2026-11-27); this change touches no ui/ file.

Gate steps run locally (step 1 needs docker and step 8 is ui.sh: CI runs both):
 2  check_guard_wiring.py -> 0; guard_policy.py --check -> 0; unittest .claude/hooks -> 0
 3  unittest scripts/quality/tests -> 0 "OK (skipped=6)"; unittest image/tests -> 0 "OK"
 4  repo_hygiene.py . -> 0
 5  shellcheck --severity=style ... -> 0
 6  git diff --check (history and worktree) -> 0
 7  secret-scan.sh -> "no leaks found"
 9  cargo fetch --locked; fmt --all --check; clippy --workspace --all-targets --locked --offline -D warnings -> 0;
    safe-run.sh cargo test --workspace --locked --offline -> 267 passed, 0 failed
10  cargo deny check -> "advisories FAILED, bans ok, licenses ok, sources ok":
    error[yanked]: pin-project-lite 0.2.17, on main's unchanged lockfile. Not this change: repaired by its own
    routine task, docs/build-records/2026-12-04-pin-project-lite-yanked.md (PR #187); this branch takes main after it.
11  advisory_audit_age.py -> warning only: no GITHUB_TOKEN in the shell.
```
```
Repair 1, same host:
cargo fmt --all --check -> 0; clippy --all-targets -D warnings -> 0
safe-run.sh cargo test --workspace --locked --offline -> 269 passed, 0 failed
```
```
```
Repair 2 (PR #189), worktree /home/hermes/wt/rn-h6-slack on origin/main 85e2f85, RIKURI_UI_DIR from the #188 worktree (ui/ identical):
cargo test -p rikuri-control -> all passed (210 unit + 59 integration), 0 failed
Verifier (independent): fmt, clippy -D warnings -> 0; safe-run.sh cargo test --workspace --locked --offline -> 269 ok, 0 failed;
cargo deny -> advisories ok, bans ok, licenses ok, sources ok; cargo-mutants --in-diff -> 16 caught, 1 unviable, 0 missed
```
