# Build Record — the host_loop withdraw test's flake: root cause and fix

| | |
|---|---|
| **Date** | 2026-12-16 |
| **Author / session** | Claude (Hermes conductor, build phase, unattended) |
| **Branch** | `fix/hostloop-withdraw-flake` (worktree `~/wt/rikurinode-hostloop-flake`) |
| **Commits** | (fill at close-out) |
| **Status** | IN PROGRESS |
| **Change type** | fix (test) |

## Task Contract

1. **Outcome:** `host_loop.rs`'s test that another device holding `rikuri.local` makes the node withdraw for a window no longer fails at random under load, for a root cause proven, so the gate stays trustworthy.
2. **Scope:** owner directive of 2026-12-16 (flaky test found by #227's verifier): `control-plane/crates/rikuri-control/tests/host_loop.rs` only, plus this record and the household plan's §8 row for task 4. **Routine** (a test-only change; BUILD-PROCEDURE "Risk tiers": no code path, key, funds or authority changes). Not included: any change to `host_loop.rs`, `responder.rs` or `mdns.rs` unless the cause is shown to be there; widening the 300 ms window alone (the owner ruled that out).
3. **Done when:** the root cause is named and reproduced deterministically (a red run); the fixed test passes 200 runs of the whole `host_loop` binary under CPU load where the old binary's rate is recorded from the same loop; targeted tests, clippy, fmt and the local full gate pass; CI's `Full gate (Ubuntu)` green on the PR.
4. **Authority:** this worktree and branch, commits, push, a draft PR; Docker only through the repo's scripts; no owner contact (the conductor relays questions). Independent check: the conductor's verifier run (not run by this session).
5. **Limits:** one task; two repair cycles, two review rounds; 90-minute session budget.

## 0. Intent
- [x] Problem (owner, 2026-12-16): `tests::another_device_holding_the_name_makes_it_withdraw_for_a_window` (host_loop.rs:397, "not announced within a 300 ms window") failed once on srv2208811 during #227's verifier gate and passes alone.
- [x] Outcome: the cause found (the test's timing or a real race in the withdraw path), proven by repeated runs before and after; not fixed by widening the window.
- [x] Who/what it affects: the gate's reliability; the node's behaviour only if the cause is in the withdraw path.
- [x] Open questions: none.
- [x] Owner approved the intent: standing directive 2, 2026-12-16 (conductor).

## 0b. Spec
- [x] Requirements: name the cause with evidence; a test that fails deterministically on the cause; a fix that removes the timing dependence rather than enlarging it.
- [x] Design: see §3.

## 1. Plan
- [x] One sentence: make the withdraw test's "does not try again" check count what the node sent over the whole window, so a claim that lands after the node's first run finished probing no longer fails a node that behaved correctly.
- [x] Blast radius: one test file.
- [x] Current behaviour characterized: the 200-run loop on the old binary (evidence log), and the diagnosis in §3.
- [x] Riskiest step: weakening the test. Each old assertion's purpose is kept; see §4.

## 3. Debug
- [x] **Reproduced:** under CPU load (evidence log), and deterministically by the new test `a_claim_heard_after_its_announcement_makes_it_withdraw_for_a_window`, written with the old checks: it waits until the node has announced, then sends the claim; the node withdraws (`!hosting` holds) and the old `announced(…, 300 ms)` check still fails, 5 of 5 runs, at the same kind of line as the flake.
- [x] **Root cause (a class: a test that reads an unread socket queue as "what happened after"):** the test answers the node's first probe with a claim and then expects no announcement in a 300 ms window 600 ms later. The node announces 3 × 40 ms after its first probe unless it reads the claim first; the claim reaches the node's socket at once, but the node reads it only when its task is polled, and `tokio::select!` picks at random among ready branches. When the test's single-threaded runtime is held up for more than about 120 ms between the first probe and the claim being read (CPU load; the gate runs the file's tests side by side, one of them an argon2 sign-in), the node's timers are all due at once and it can send probe 2, probe 3 and its announcement before it reads the claim. It then reads the claim and withdraws correctly, but the announcement it sent sits unread in the watcher's queue, and the "300 ms window" check, which reads that queue, counts it as a new try. The withdraw path itself is right: the claim is always read by the first run (it sits in that run's socket), the run ends `Conflict`, and the loop holds off for the window.
- [x] Siblings swept: the other tests of the file that read the watcher after a sleep (§4).

## Evidence log
```
(filled as the work happens)
```
