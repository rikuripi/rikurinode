# Build Record — switch off the join and the election (household plan §11 R9, W1 and W2)

| | |
|---|---|
| **Date** | 2026-12-18 |
| **Author / session** | Claude (builder, Hermes conductor, unattended) |
| **Branch** | `rework/w1w2-switch-off` (worktree `~/wt/rikurinode-w1w2-switch-off`) |
| **Commits** | `dc02338` (red), `01da7f3` (switch-off), `760d810` (docs), `049614d` (repair 1), `70d658b` (record), `be85921` (repair 2: verifier r1 I1), this record update |
| **Status** | COMPLETE. Merged (PR #230, 2026-12-19T00:12:44Z, merge commit `e4b8af4`) at the final head `bc35169`; verifier round 2 PASS at `b57fcf3` (only this record changed after it); this status line updated by the closeout PR ([`2026-12-19-closeout-230-233.md`](2026-12-19-closeout-230-233.md)) |
| **Change type** | refactor (feature removal) |

## Task Contract

1. **Outcome:** the node the N150 drill runs on is the one Stage 1 ships: a single node, with nothing on its screen, pages, API or ports that offers joining a second node or hosting `rikuri.local`, and every such entry point refusing in words.
2. **Scope:** household-https-plan.md §11 R9's W1 (the join: the join desk and its screen socket, the join's ALPN, `POST`/`GET /api/household/join`, `POST /api/household/join/answer`, `/add-node` and its link, the screen's `JOIN` offer and handling, the `join*.rs` modules) and W2 (the peer desk, the host loop, the mDNS responder, the peer ALPN, `rikuri.local` admitted as a host and an origin, `GET /api/household`, `/household`, `front_page.rs`, the modules `election.rs`, `hosting.rs`, `host_loop.rs`, `responder.rs`, `mdns.rs`, `peer_link.rs`, `peer_tls.rs`, `peer_beat.rs`), their tests, pages, runbooks and threat-model rows; the plan's §8 status and §11.11 answers (owner, 2026-12-18); the R7a "No one" claim row and T29's takeover consequence (red-team H1, H2). **High-risk** (routes, the HTTPS listener, the boot path, the image's network services). **Not included:** W3 (the node key, the registry and signed messages, `key_lost.rs`, `LEAVE`, `rikuri.local` in the certificate): the owner answered §11.11 question 17 with (a) but did not lift W3 into this task (owner, 2026-12-18); the connection cap (red-team H4) and the smoke dechunk overflow (H6).
3. **Done when:** the red tests in `tests/single_node.rs` fail on `origin/main` (`26ced35`) and pass on the change; the refusals are shown on the real daemon binary (a recorded run: the routes, the pages, both ALPNs, no UDP 5353 socket, `Host: rikuri.local` refused); the smoke run passes; the local full gate's steps pass; CI's `Full gate (Ubuntu)` and the CI VM drill (`image.yml`) are green on the PR head.
4. **Authority:** files in this worktree; `scripts/cargo.sh`, `safe-run.sh`, `ui.sh` and `full-gate.sh` with `RIKURI_UI_LOCAL=1` (this server runs no node); push of the task branch and a draft PR. The independent verifier is required (high-risk), run by the conductor. The owner merges.
5. **Limits:** one task; at most two repair cycles and two review rounds; the conductor's 90-minute session budget (more sessions may follow under `CONTINUE`).

## 0. Intent — the owner's words

- [x] Problem: "switch off the merged join and election code as household-https-plan.md section 11 R9 lists it (W1 ... W2 ...), so the drill runs on the image Stage 1 ships" (owner, 2026-12-18, via the conductor).
- [x] Outcome: "Per the standing rule nothing dormant or half-working stays: each removed feature refuses and says a second node is not offered in Stage 1; red tests first; the smoke run and the CI VM drill prove the single-node path still works."
- [x] Red-team findings closed by this work (`~/reviews/rikurinode/redteam-pr226-b1dd713e7-glm-20261218T210129Z.md`): **H2** (a relay that learns the join code takes over the new node: the join is removed), **H3** (one spoofed mDNS answer withdraws the node from `rikuri.local` for 90 s: the responder is removed), **H5** (a peer without the code holds the join desk busy for 300 s: the join desk is removed). H5's red test is not carried: the code it tests does not survive (the owner: "carry H5's red test only if the code it tests survives").
- [x] Owner approved the intent: the conductor's owner answer of 2026-12-18 ("option 4"), lifting directive 5 for this one task.

## 0b. Spec

- The refusal text, on every entry point: "Adding a second node is not offered in this version of Rikuri." (§11 R9's wording).
- API routes: `404` with the usual `ErrorReply` body (`{"error": "<the text>"}`), to anyone, before any sign-in check (refusing reveals nothing; a `401` would suggest signing in helps). Pages `/add-node` and `/household`: `404`, `text/plain`, the text. An accepted detail, not an owner question: which status a refusal returns changes no funds, data or authority.
- ALPN: the server offers `http/1.1` only; a client offering only `rikuri-join/1` or `rikuri-peer-v1` gets rustls's `no_application_protocol` alert at the handshake.
- The screen: no `JOIN` offer; `JOIN` typed shows the text and changes nothing; Enter goes back.
- The modules are removed, not left unused (standing rule (a)); the code stays in git history for R11.

## 1. Plan

1. Red tests (`tests/single_node.rs`, commit `dc02338`): the four API paths, the two pages, both ALPNs at the handshake, and the screen's `JOIN`, each through the real listener or the real `ClaimLoop`.
2. Remove W1 and W2 from the daemon (`main.rs`, `serve.rs`, `http.rs`, `console.rs`, `names.rs`, `tls.rs`, `boot.rs`, `access.rs`, `lib.rs`) and the modules and tests that only they used; add the refusals; drop `socket2` (its only user was the responder).
3. The UI: remove `AddNode.svelte`, `Household.svelte`, their links, texts and generated types; Playwright's household cases.
4. The image: the control plane's unit no longer starts after resolved; the CI VM drill's `rikuri.local` case now expects a claimed node to answer nothing at `rikuri.local` while resolved still runs; `check_image_root.py` and their tests.
5. Docs in the same change: `install-node.md` §4, the plan's §8 rows (3, 3b, 4, W1, W2, R) and §11.11 answers, R7a's claim rows (red-team H1) and its password-change row (Q15), D30 to D32, T27 (the post-quantum question), T29 and T30 withdrawn.

## 2. Build

Commit `01da7f3` (the switch-off), then this record and the docs. Test code changed beyond the red tests, with reasons (AGENTS.md §5): the tests of removed modules removed with them (`console_join.rs`, `election.rs`, `front_door.rs`, `front_page.rs`, `host_loop.rs`, `hosting.rs`, `join*.rs`, `mdns.rs`, `peer_*.rs`, `responder.rs`); `console_join.rs`'s cases for the screen that survive (claim, `NEW`, drill, node key lost) moved to `console_loop.rs`, with only the assertions about the join changed (`Shown::JoinProblem` after `JOIN` became `Shown::NotOffered`; `screen.linked()`, a join-link accessor that no longer exists, dropped; two tests renamed for it: `drill_while_joining…` → `drill_after_join…`, `after_leave_nothing_typed_joins_or_arms…` → `after_leave_nothing_typed_arms…`); the join-desk link tests went with the desk; `route_policy.rs` loses the four household rows because those routes are no longer under the access policy (they refuse before it, `single_node.rs` asserts that); `tests/common/mod.rs` serves through `serve_tls` (no join desk); `single_node.rs` itself only follows `ClaimLoop::new`'s new signature (the join's channel argument is gone), no assertion changed; `ui/tests/owner.spec.ts` loses the Add-a-node and household page cases; `image/tests/test_vm_drill.py` and `test_check_image_root.py` follow the drill's new case and the unit's `After=`. No assertion of a surviving behaviour was loosened.

Repair 1 of 2 (the local full gate, step 3): `scripts/quality/tests/test_smoke.py`'s `test_the_shared_file_still_says_what_ci_probed_before` pins `smoke.json`'s `secure_routes`, which this change shortens (the two pages are refused, not served; §11 R9's W1 "Done when" names the smoke run's routes updated). The pin follows, as the PRs that added the two routes did (`5ad3c4a`, `d251057`); the smoke run still probes every page that is served.

Repair 2 of 2 (verifier round 1, `~/reviews/rikurinode/pr230-70d658b20-r1.md`, reviewed head `70d658b`, openai-codex/gpt-5.6-sol), commit `be85921`:

- **I1 (Important), fixed.** `boot::finish_join` (moved here from `join_household.rs`, which W1 removed) lost its tests with `join_install.rs`, and CI's changed-lines mutants `finish_join -> Ok(true)` and `-> Ok(false)` survived (run 50401619756). Test code added, with reason: `tests/single_node.rs` gains three tests: `join_install.rs`'s two `finish_join` tests carried over onto a single booted node (the mark alone drives it, no household is needed), and one through the real boot (`boot::boot`, via `boot_only`): a node that has started before, then finds the mark, boots as a new unclaimed node with a new CA and a code armed, the mark gone. No existing assertion changed. Hand mutants in the evidence log, all caught. The lesson: when a module is removed but one of its functions moves, its tests move with it; CI's changed-lines mutation run is the deterministic check that catches a moved function left untested, so read it before handing off.
- **N1 (nit), not fixed:** `image/drill/vm_drill.py` lost its execute bit (`100755` → `100644`) in this change, not named in the plan. CI runs it through `python3`, so nothing breaks; the repair phase fixes only Important findings. Left for the owner: restore the bit in this PR or in a follow-up.

## 3. Debug

N/A: a feature removal, not a defect fix (the red tests prove the refusals that replace it).

## 4. Verify

- [x] Targeted and workspace tests (evidence log).
- [x] A recorded run of the real daemon binary (evidence log).
- [x] Hand mutants of the refusals (evidence log).
- [x] The local full gate at `049614d`: all 11 steps passed (evidence log).
- [x] CI at `70d658b`: `Full gate (Ubuntu)`, the image build and both VM drills passed; `Rust mutants` failed (two survivors, I1).
- [x] CI on the repaired head `b57fcf3`: `Full gate (Ubuntu)`, the image build, both VM drills, the guard tests and all eight `Rust mutants` shards passed; changed-lines mutants 15 caught, 0 missed, 8 unviable (https://github.com/rikuripi/rikurinode/actions/runs/50409160475).
- [x] The independent verifier (openai-codex/gpt-5.6-sol): round 1 FAIL (I1, report `~/reviews/rikurinode/pr230-70d658b20-r1.md`), repaired in `be85921`; round 2 PASS at `b57fcf333390677e85814135f71ed3008db2c20c` (report `~/reviews/rikurinode/pr230-b57fcf333-r2.md`): both `finish_join` survivors now caught, no production code changed after round 1. Used: 2 of 2 review rounds, 2 of 2 repair cycles.
- Nit disposition, N1 (`image/drill/vm_drill.py` mode `100755` → `100644`): not fixed. After the PASS only Build Records may change, and CI runs the file through `python3`. Left for the owner: restore the bit in a follow-up PR.

## 5. Close Out

The owner merges (high-risk). Revert: `git revert` of the merge commit brings the join and the election back as they were in `26ced35`.

## Skipped items — visible, never silent

- W3 (`rikuri.local` in the certificate, the node key, registry, messages, `key_lost.rs`, `LEAVE`): its own task, the owner's answer to question 17 notwithstanding. Until W3, the daemon still makes a node key and its lost-key mode stays.
- Red-team H4 (connection cap) and H6 (smoke dechunk overflow): issues owed, not in this task.
- R10's text still describes only the screen path for a password change; the split (Q15) lands in R10's build task.

## Evidence log

```
Red run, origin/main 26ced35 + tests/single_node.rs only (2026-12-18):
$ SAFE_RUN_ALLOW_NO_NAMESPACE=1 ../scripts/quality/safe-run.sh ../scripts/cargo.sh test --locked --offline -p rikuri-control --test single_node
tests::the_add_node_and_household_pages_refuse_as_not_offered: /add-node: <!doctype html> ... left: 200 right: 404
tests::the_join_and_household_api_refuse_as_not_offered: POST /api/household/join: {"error":"sign-in required"} left: 401 right: 404
tests::the_join_and_peer_protocols_are_refused_at_the_handshake: rikuri-join/1 was accepted: Ok(Some([114, 105, 107, ...]))
tests::the_screen_offers_no_join_and_refuses_it_in_words: panicked at single_node.rs:124 (the first screen contains "JOIN")
test result: FAILED. 0 passed; 4 failed

Green, 01da7f3 (ui/dist rebuilt from this tree with RIKURI_UI_LOCAL=1 scripts/quality/ui.sh build), 2026-12-18:
$ cargo fmt --all --check                                    -> no output, exit 0
$ ../scripts/cargo.sh clippy --workspace --all-targets --locked -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 5.64s
$ ../scripts/quality/safe-run.sh ../scripts/cargo.sh test --workspace --locked --offline   (user namespaces on)
EXIT=0; 16 test binaries "test result: ok", none FAILED; among them:
     Running tests/single_node.rs   test result: ok. 4 passed; 0 failed
     Running tests/console_loop.rs  test result: ok. 7 passed; 0 failed

Recorded run of the real daemon binary (target/debug/rikuri-control-plane at 01da7f3), scratch state,
RIKURI_LISTEN=127.0.0.1:18443 RIKURI_HTTP_LISTEN=127.0.0.1:18080, CA fetched from the plain port, curl --cacert:
== POST /api/household/join -> {"error":"Adding a second node is not offered in this version of Rikuri."} [404]
== GET /api/household/join -> {"error":"Adding a second node is not offered in this version of Rikuri."} [404]
== POST /api/household/join/answer -> {"error":"Adding a second node is not offered in this version of Rikuri."} [404]
== GET /api/household -> {"error":"Adding a second node is not offered in this version of Rikuri."} [404]
== DELETE /api/household -> {"error":"Adding a second node is not offered in this version of Rikuri."} [404]
== GET /add-node -> HTTP/1.1 404 Not Found / content-type: text/plain; charset=utf-8 / Adding a second node is not offered in this version of Rikuri.
== GET /household -> HTTP/1.1 404 Not Found / content-type: text/plain; charset=utf-8 / Adding a second node is not offered in this version of Rikuri.
== Host: rikuri.local -> {"error":"host is not this node"} [421]
== Origin: https://rikuri.local POST /api/session -> {"error":"origin is not this node"} [403]
== ALPN rikuri-join/1 only:  tlsv1 alert no application protocol (SSL alert number 120); No ALPN negotiated
== ALPN rikuri-peer-v1 only: tlsv1 alert no application protocol (SSL alert number 120); No ALPN negotiated
== ALPN http/1.1: ALPN protocol: http/1.1; Verify return code: 0 (ok)
== the setup page still answers: {"claimed":false,"claim":"armed","ca_fingerprint_sha256":"C3:78:...:05:13","names":["localhost","srv2208811.local"]} [200]
== sockets the daemon holds: tcp 127.0.0.1:18443 and 127.0.0.1:18080 only (ss -tulpn, pid filter); udp :5353 lines in /proc/<pid>/net/udp: 0
== daemon log lines naming rikuri.local, join, peer or heartbeat: 3: the node-identity line and the two refusals above (the refusals match on their `peer=loopback` field); none from a join desk, responder or heartbeat
== the screen, JOIN typed (claim-screen on the same state folder):
  Adding a second node is not offered in this version of Rikuri.
state before: ca.crt.der ca.key.der claim.json claim.lock clock-floor heartbeat install.lock leave.lock node-key.der node-key.lock node.json server.crt.der server.json server.key.der
state after:  (the same fourteen files)
== daemon exit 0
Script: $TMPDIR/w1w2-run.sh (not in git). Not exercised here: the image (CI's image.yml VM drill is the evidence for the unit and the drill's rikuri.local case).

Hand mutants (mutate.sh, one at a time, file restored after each; the test command
safe-run.sh cargo test -p rikuri-control --no-fail-fast, wrapped so only "test result: FAILED" counts as caught):
ALPN offers rikuri-join/1 again (tls.rs)       CAUGHT  tests::the_join_and_peer_protocols_are_refused_at_the_handshake
ALPN offers rikuri-peer-v1 again (tls.rs)      CAUGHT  tests::the_join_and_peer_protocols_are_refused_at_the_handshake
API refusal 404 -> 401 (http.rs)               CAUGHT  tests::the_join_and_household_api_refuse_as_not_offered
/api/household not refused (http.rs)           CAUGHT  tests::the_join_and_household_api_refuse_as_not_offered
/add-node page not refused (http.rs)           CAUGHT  tests::the_add_node_and_household_pages_refuse_as_not_offered
JOIN not recognised at the screen (console.rs) CAUGHT  console::tests::join_is_asked_by_the_word_alone, tests::drill_after_join_or_with_the_identity_lost_starts_nothing, tests::the_screen_offers_no_join_and_refuses_it_in_words
refusal words changed (console.rs)             CAUGHT  console::tests::the_not_offered_screen_says_so_in_plain_words_that_fit and three single_node tests
No compile errors among them (each mutant compiled; the strict wrapper records a compile error separately and none was recorded).

Local full gate, first run at 760d810: FAILED at step 3, verbatim:
FAIL: test_the_shared_file_still_says_what_ci_probed_before (test_smoke.SharedDefinition...)
AssertionError: Lists differ: ['/setup', '/claim', '/signin', '/home', '/name'] != ['/setup', '/claim', '/signin', '/home', '/name', '/add-node', '/household']
Ran 271 tests ... FAILED (failures=1)      -> repair 1 (section 2), commit 049614d

Local full gate at 049614d (this server: user namespaces on, Docker for ui.sh, RIKURI_UI_LOCAL=1):
$ RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh      -> exit 0
== 2/11 ... Ran 91 tests OK;  == 3/11 ... Ran 271 tests OK
== 8/11 the setup pages ... Running 611 tests using 2 workers / 611 passed (2.2m)
== 9/11 Rust ... smoke: RESULT PASS 29/29 checks
== 10/11 advisories ok, bans ok, licenses ok, sources ok
== 11/11 full-gate: warning: advisory audit: no token (GITHUB_TOKEN or GH_TOKEN), so the last run was not checked
full-gate: all 11 steps passed
(Step 9's "smoke: RESULT FAIL 1/1 ... /ca.crt" line is the negative test a_failed_smoke_run_exits_one.)
Not run here: image.yml's CI VM drill (CI only). CI's Full gate (Ubuntu) is the reference run.

Repair 2 (verifier r1 I1), be85921, 2026-12-18:
$ ../scripts/quality/safe-run.sh cargo test --locked --offline -p rikuri-control --test single_node
test tests::finish_join_forgets_every_file_but_the_locks_and_only_under_the_mark ... ok
test tests::a_forget_that_stops_part_way_keeps_the_mark ... ok
test tests::a_join_cut_short_by_an_earlier_build_is_forgotten_at_the_next_boot ... ok
test result: ok. 7 passed; 0 failed
$ ../scripts/cargo.sh clippy --workspace --all-targets --locked --offline -- -D warnings  -> Finished, exit 0
Hand mutants of boot.rs (mutate.sh, strict wrapper: only "test result: FAILED" counts; no compile error recorded):
M1 finish_join -> Ok(true)  (CI survivor)   CAUGHT  all three new tests
M2 finish_join -> Ok(false) (CI survivor)   CAUGHT  all three new tests
M3 no mark returns Ok(true)                 CAUGHT  finish_join_forgets_every_file_but_the_locks_and_only_under_the_mark
M4 the forget call removed                  CAUGHT  all three new tests
M5 is_none -> is_some                       CAUGHT  all three new tests
M6 the boot no longer calls finish_join     CAUGHT  a_join_cut_short_by_an_earlier_build_is_forgotten_at_the_next_boot
Not mutated: dropping the install lock (no concurrent caller is left since W1; a single-threaded test cannot tell it apart).
Script: $TMPDIR/w1w2-repair1-mutants.sh (not in git).
Local full gate at 449a851 (record commit over be85921):
$ RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh      -> EXIT=0
Ran 91 tests OK; Ran 271 tests OK; Ran 945 tests OK; 611 passed (2.1m); tests/single_node.rs: running 7 tests;
smoke: RESULT PASS 29/29 checks; advisories ok, bans ok, licenses ok, sources ok; "test result: FAILED" lines: 0
full-gate: all 11 steps passed (step 11 warns: no token, the advisory audit's last run not checked)
```
