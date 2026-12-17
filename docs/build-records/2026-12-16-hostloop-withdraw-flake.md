# Build Record — the host_loop withdraw test's flake: root cause and fix

| | |
|---|---|
| **Date** | 2026-12-16 |
| **Author / session** | Claude (Hermes conductor, build phase, unattended) |
| **Branch** | `fix/hostloop-withdraw-flake` (worktree `~/wt/rikurinode-hostloop-flake`) |
| **Commits** | fe20dfa (red), bacfe9a (fix), ce275c7 (red), 2c203d0 (fix), 173c439 (repair 1, verifier r1 I1), this record |
| **Status** | PR #228; verifier round 2 PASS at `05c253e`; routine, merged by the agent under AGENTS.md §6 once `Full gate (Ubuntu)` is green on the final head |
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
- [x] **Reproduced:** deterministically by the new test `a_claim_heard_after_its_announcement_makes_it_withdraw_for_a_window`, written with the old checks: it waits until the node has announced, then sends the claim; the node withdraws (`!hosting` holds) and the old `announced(…, 300 ms)` check still fails, 5 of 5 runs, at the same kind of line as the flake.
- [x] **Root cause (a class: a test that reads an unread socket queue as "what happened after"):** the test answers the node's first probe with a claim and then expects no announcement in a 300 ms window 600 ms later. The node announces 3 × 40 ms after its first probe unless it reads the claim first; the claim reaches the node's socket at once, but the node reads it only when its task is polled, and `tokio::select!` picks at random among ready branches. When the test's single-threaded runtime is held up for more than about 120 ms between the first probe and the claim being read (CPU load; the gate runs the file's tests side by side, one of them an argon2 sign-in), the node's timers are all due at once and it can send probe 2, probe 3 and its announcement before it reads the claim. It then reads the claim and withdraws correctly, but the announcement it sent sits unread in the watcher's queue, and the "300 ms window" check, which reads that queue, counts it as a new try. The withdraw path itself is right: the claim is always read by the first run (it sits in that run's socket), the run ends `Conflict`, and the loop holds off for the window. Not observed directly: no loop run caught the line-397 failure, so the held-up runtime is the mechanism the red test reproduces, not a recorded trace of the owner's failure; the group-port cause below can produce the same failure.
- [x] Siblings swept: every check in the file that reads a watcher after a sleep. The other negative one, `without_an_address_on_the_lan_it_does_not_answer`, has a node that never starts a run, so its queue is empty and the check is not timing-bound; the rest are positive checks of packets that cannot have been sent earlier. The sweep found a second cause in the shared helper, below.
- [x] **Second cause (found by the sweep, same file):** `group_port()` drew a port by binding 127.0.0.1:0 and dropped that socket; a port held only as a group port (224.0.0.251 with `SO_REUSEADDR`, as `responder::open` binds it) is free again for a later 127.0.0.1:0 (`hl-port-reuse.py`: binding a held group port on 127.0.0.1 succeeds; 18 of 50 000 draws equalled one of 10 held group ports, the uniform rate). The file's tests run side by side, so two of them could share one group and hear each other's packets: the claim test's watcher then hears another test's node announcing 127.0.0.1 (a failure at the old line 397 with no load at all), or `two_hosts_…`' first node hears a probe or announcement of 127.0.0.2 and withdraws (a failure at its line 339, which the before loop hit once). About 1 run in 600 by the measured rate; whether the loop's 339 failure was this or the scheduler could not be told from its output. Red: `a_group_port_stays_taken_while_the_tests_run` (binding the drawn port on 127.0.0.1 must fail), commit `ce275c7`. Fix: keep the probe socket for the binary's life (`RESERVED`), commit `2c203d0`.
- [x] Red commits: `fe20dfa` (the claim after the announcement, old checks: fails 5 of 5 at its `announced` line while `!hosting` holds), `ce275c7` (the group port, fails 1 of 1). Fixes in their own commits: `bacfe9a`, `2c203d0`.
- [x] Test changes and why (AGENTS.md §5): the old `sleep(600 ms)` + `!announced(300 ms)` check in the withdraw test is replaced by counting the node's probes and announcements over the whole window (claim → `T + SILENT_AFTER - 1`). Each old assertion's purpose survives and is stricter: "not hosting" is still asserted at both ends of the window; "does not try again" was "no announcement in a 300 ms slice", and is now "at most one run's worth (≤ 3 probes, ≤ 2 announcements) over the whole second", which also catches a new try that only probes. The one thing given up is "no announcement at all when the claim lands during probing", because a held-up runtime legitimately produces one; the new test covers the announced-then-withdrawn path every time, and hand mutant M4 (a claim not heard while probing) is still caught by the withdraw test through `!hosting`.

## 2. Build
- [x] Test-only; no product code changed. The claim packet is one helper (`claim_name`) for both withdraw tests.
- [x] Security question: no auth, funds, keys or authority touched.

## 4. Verify
- [x] Hand mutants (`mutate.sh`, strict command: caught only on `test result: FAILED`), each test run alone (evidence log): M1 no hold-off, M2 hold-off ignored, M3 hold-off one second short: caught by both withdraw tests; M4 a claim not heard while probing: caught by `another_device_…`, survives `a_claim_heard_after_…` (it hears the claim after announcing, by design); M5 a claim not heard once announced: caught by `a_claim_heard_after_…`, survives `another_device_…` (its claim usually lands while probing). Every mutant is caught by the file.
- [x] Real entry point: the tests drive `host_loop::run` with the real responder on loopback, as before; no daemon behaviour changed, so no new smoke claim (the gate's smoke step runs).
- [x] Regression guards fail on the old code: the red commits above.
- [ ] Independent verification: the conductor's verifier run on the PR head (not run by this session).

## 5. Close Out
- [x] Knowledge layer: the household plan's §8 row 4 notes this follow-up and its PR.
- [x] Scrap: the diagnostic build (`hl-diag`, a temporary edit restored with `git checkout`) and the loop scripts live in the session's scratch folder, not in git.

## Evidence log
```
Diagnosis (temporary instrumented copy of the withdraw test, restored before
any commit; inside safe-run.sh):
  DIAG claim sent 4.76µs after the first probe was read
  DIAG packet from 0.0.0.0:44179 len 40 response true tail [0, 0, 0, 120, 0, 4, 10, 0, 0, 9]
  -> on an unloaded host the claim goes out microseconds after the probe;
     the only queued response is the test's own claim (10.0.0.9), looped back.

Red 1 (fe20dfa), 5 runs of the new test with the old checks, safe-run.sh:
  panicked at crates/rikuri-control/tests/host_loop.rs:429:9   (x5)
  test result: FAILED. 0 passed; 1 failed   (x5)

Port reuse (scratch hl-port-reuse.py, safe-run.sh):
  bind 127.0.0.1:<a held group port>: succeeded (the port is not reserved)
  held=10 draws=50000 draws_equal_to_a_held_group_port=18

Red 2 (ce275c7), safe-run.sh cargo test --test host_loop a_group_port:
  panicked at crates/rikuri-control/tests/host_loop.rs:185:9:
  group port 44701 can be handed out again
  test result: FAILED. 0 passed; 1 failed

Hand mutants (scratch hl-mutants.sh, at bacfe9a):
  == another_device
  M1 no hold-off (another_device): CAUGHT
  M2 hold-off ignored (another_device): CAUGHT
  M3 hold-off one second short (another_device): CAUGHT
  M4 a claim not heard while probing (another_device): CAUGHT
  M5 a claim not heard once announced (another_device): SURVIVED
  == a_claim_heard_after
  M1 no hold-off (a_claim_heard_after): CAUGHT
  M2 hold-off ignored (a_claim_heard_after): CAUGHT
  M3 hold-off one second short (a_claim_heard_after): CAUGHT
  M4 a claim not heard while probing (a_claim_heard_after): SURVIVED
  M5 a claim not heard once announced (a_claim_heard_after): CAUGHT
  (0 runs without a test result: every mutant compiled)

After both fixes (2c203d0), 3 runs of the whole binary, safe-run.sh:
  test result: ok. 8 passed; 0 failed   (x3)

200-run loops (scratch hl-loop.sh, inside safe-run.sh; failures by test:line
of the failing assertion, line numbers of each binary's own file):
  before (origin/main 5644ab3, the old binary): 200 runs, 8 busy loops on 4 cores
    runs=200 burners=8 failed=3
    two_hosts_that_hear_each_other_leave_the_name_to_the_earlier_joined:339  1
    the_earliest_joined_hosts_the_next_takes_over_and_none_takes_back:302     2
      (old 302: h[1].desk.beats()[UUIDS[0]].hosting after a 500 ms sleep)
    another_device_holding_the_name_makes_it_withdraw_for_a_window            0
  after (2c203d0): 4 x 50 runs side by side, 2 busy loops each, while the
  local full gate also ran (harsher than the before loop)
    runs=50 failed=3 / 6 / 5 / 1   (15 of 200)
    the_earliest_joined_hosts_the_next_takes_over_and_none_takes_back:366   13
      (= old 302, unchanged by this PR)
    the_earliest_joined_hosts_the_next_takes_over_and_none_takes_back:358    2
      (h[0].desk.beats().contains_key(UUIDS[1]) after a 500 ms sleep)
    another_device_… and a_claim_heard_after_…                               0
    two_hosts_…                                                              0

Red-state replay (answers verifier r1 NOT YET PROVEN, report
pr228-e0918d458-r1.md): each commit extracted with `git archive <c> | tar -x`
into its own new folder under the scratch dir (mktemp -d; nothing deleted),
ui/dist copied in, built in its own fresh CARGO_TARGET_DIR, every run
`SAFE_RUN_ALLOW_NO_NAMESPACE=1 scripts/quality/safe-run.sh cargo test --offline
--locked --manifest-path control-plane/Cargo.toml -p rikuri-control --test
host_loop -- <filter>` (script: scratch hl-replay.sh, output hl-replay2.out):
  fe20dfa red  (host_loop.rs 8edd6676…, binary 9ad546c2…) a_claim_heard_after_…:
    exit=101 panicked at host_loop.rs:429:9, FAILED 0 passed 1 failed   (5 of 5)
  bacfe9a fix  (host_loop.rs d6b2c10d…, binary 93dc9326…) same filter:
    exit=0  ok. 1 passed; 0 failed                                       (5 of 5)
  ce275c7 red  (host_loop.rs 242f9589…, binary bfe734f1…) a_group_port:
    exit=101 panicked at host_loop.rs:185:9: group port 48298 / 47978 /
    54384 can be handed out again, FAILED 0 passed 1 failed              (3 of 3)
  2c203d0 fix  (host_loop.rs 79a54fa5…, binary b396a46c…) same filter:
    exit=0  ok. 1 passed; 0 failed                                       (3 of 3)
  e0918d4 head (host_loop.rs 79a54fa5…, binary 9fefb6c6…) whole binary:
    exit=0  ok. 8 passed; 0 failed                                       (1 of 1)
  Pitfall met on the way (first attempt, hl-replay.out, discarded): with ONE
  target dir shared by all five extracted copies, every commit ran fe20dfa's
  binary (7 tests, fails at 429 on the fix commits too, no a_group_port test),
  because `git archive` stamps files with the commit time, older than the
  artifacts already built, so cargo treats the source as unchanged. A replay
  must use one fresh target per commit (or check each binary's hash differs).
```

## Result against "Done when" (honest)

- The two withdraw tests failed 0 times in 400 loop runs (200 before on the old binary, 200 after). The loop never reproduced the owner's line-397 failure, so the before/after loop does **not** prove the fix statistically; the proof is the deterministic red runs (`fe20dfa`, `ce275c7`) and the mutants.
- At `2c203d0` the whole binary did **not** pass 200 runs: `the_earliest_joined_hosts_…`'s heartbeat checks (each a fixed 500 ms sleep before reading `desk.beats()`, beats every 100 ms over debug-build TLS) fail under heavy load, 2 of 200 before and 15 of 200 under the harsher after conditions. The verifier failed round 1 on exactly this (I1); repair 1 below fixes it inside this PR and the whole binary then passed 200 of 200 runs, and 200 of 200 in the harsher loop.
- The local full gate was started on `2c203d0` with `RIKURI_UI_LOCAL=1` and **failed in step 2**, under the loops' load (16 busy loops and four test binaries on 4 cores): `FAIL: test_huge_inline_code_stays_inside_the_time_budget` (`AssertionError: 11.708848476409912 not less than 8.0`), a guard timing test that this test-only change does not touch; steps 3 to 11 did not run. There was no time left to rerun it unloaded. Run here by hand: `cargo fmt --check`, `cargo clippy --locked -p rikuri-control --all-targets -- -D warnings` (clean), the host_loop binary inside `safe-run.sh`. CI's `Full gate (Ubuntu)` on the PR is the reference.
- Scope deviation: the second cause's fix (`group_port()`) is in the same test file's helper, found by the sweep; no other file's code changed.

## Repair 1 (verifier round 1, report `pr228-b3036ceaa-r1.md`, FAIL)

- **I1 (Important), the whole `host_loop` binary did not pass 200 runs: fixed.** Third cause, same file and same class as the first (a check that looks once after a fixed sleep at something that arrives over the network): `the_earliest_joined_hosts_the_next_takes_over_and_none_takes_back` read `desk.beats()` once, 500 ms after the start and 500 ms after the host announced, for two positive facts (the nodes hear each other; the follower has heard the host's beat say `hosting`). Beats travel every 100 ms over debug-build TLS; under load the first one had not been recorded yet. Red run (recorded, not a commit; a deterministic red for "the host is slow" is impractical): the 4 x 50 loop on `2c203d0` failed 13 times at line 366 (`beats()[UUIDS[0]].hosting`) and twice at line 358 (`contains_key(UUIDS[1])`), and the before loop on `5644ab3` twice at the same check (old line 302).
- **Fix, commit `173c439`:** a helper `eventually(within, check)` polls every 20 ms up to a deadline (5 s); the three beat checks wait for their condition with it. Test change and why (AGENTS.md §5): no assertion is dropped or loosened in what it asserts; each positive check now passes when the state arrives within 5 s instead of having to be there at exactly 500 ms. The negative checks keep their sleeps (`!hosting` for both while listening, `!b.hosting` while the host holds the name, now asserted *after* the follower has observably heard the host's beat, so that check is stronger, not weaker). The follower's check reads the beat with `get(..).is_some_and(..)` so a missing beat fails the wait instead of panicking on the index.
- **Hand mutants on the new waits** (each the one test, safe-run.sh): the `hosting` wait inverted (`!b.hosting`): FAILED at host_loop.rs:382 after the deadline (5.78 s); the "hear each other" wait on a key no node has (`"nobody"`): FAILED at host_loop.rs:376 (5.60 s). So the waits still fail when the state never comes.
- **Not done:** the remaining fixed sleeps in this file guard negative checks ("still not hosting", "did not take the name back"); a slow host can only make those pass more easily, so they are not timing-bound failures. The guard's `test_huge_inline_code_stays_inside_the_time_budget` (failed once under the loops' load, see above) is outside this task.

```
Repair 1 evidence (head 173c439; binary host_loop-9cfb4dec00442a77, copied to
scratch hl-after3, sha256 c7083fc0c610750d82046ee29f7e0eb4be27f99f81b96ce50caaf4064a2ac601)

Whole binary once, safe-run.sh:
  test result: ok. 8 passed; 0 failed; ... finished in 3.70s

Same loop as the before run (hl-loop.sh, 200 runs, 8 busy loops on 4 cores,
inside safe-run.sh; script hl-r1.sh, 01:43:08 to 01:57:03 UTC):
  runs=200 burners=8 failed=0
  serial exit=0
  (before, 5644ab3: failed=3; after 2c203d0 in the harsher loop: 15 of 200)

Harsher loop (4 x 50 side by side, 2 busy loops each, inside safe-run.sh,
01:57:03 to 02:00:54 UTC; the full gate was not running alongside this time):
  runs=50 burners=2 failed=0   (x4: 0 of 200)
  4x50 exit=0

Local full gate on 173c439, unloaded (RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh,
log scratch hl-gate2.log):
  Running tests/host_loop.rs (control-plane/target/debug/deps/host_loop-9cfb4dec00442a77)
  full-gate: warning: advisory audit: no token (GITHUB_TOKEN or GH_TOKEN), so the last run was not checked
  full-gate: all 11 steps passed
  gate exit=0
```

- Rounds and repairs used: review round 1 (FAIL) consumed; repair 1 of 2. Round 2 is the conductor's verifier run on the pushed head.
- Lesson kept as a check: the `eventually` helper is the file's way to wait for a positive network-borne state; its doc comment says why a single look after a sleep is not.

## Verifier round 2 (PASS)

- Reviewer: `openai-codex/gpt-5.6-sol`, one-shot Hermes process, head `05c253e140ff8424d9c8b5c880f03fc183cdf247`, base `5644ab31ac324e63348eb93a2f509361dca1f148`, 718 s.
- Report: `~/reviews/rikurinode/pr228-05c253e14-r2.md` (prior: `~/reviews/rikurinode/pr228-b3036ceaa-r1.md`).
- I1 (whole `host_loop` binary did not pass 200 runs): corrected. The verifier ran its own 200 runs of the complete eight-test binary under eight CPU burners inside `safe-run.sh` (4 shards x 50): `runs=200 shards=4 burners=8 failed=0 elapsed_seconds=226.837`.
- CI `Full gate (Ubuntu)` at the reviewed head: pass, https://github.com/rikuripi/rikurinode/actions/runs/49958253148/job/153986782157 . The verifier's local gate stopped at step 8 (its process had no Docker); it reported that as steps run, not as a full-gate pass.
- Open Important findings: none. Nits: none, so no dispositions.
- Rounds and repairs used: two review rounds (r1 FAIL, r2 PASS), one repair of two. Only this Build Record changed after the PASS.
