# Build Record — W3: `rikuri.local` out of the certificate; the node key, registry and signed messages removed (household plan §11 R9)

| | |
|---|---|
| **Date** | 2026-12-22 |
| **Author / session** | Claude (builder, Hermes conductor, unattended) |
| **Branch** | `rework/w3-node-key-out` (worktree `~/wt/rikurinode-w3`) |
| **Commits** | `fd798da` (red), `5c0ca13` (the removal), `625639b` (docs, record, evidence), `ba6642a` (verifier round 1 at this head), then repair 1: the `BootError` display test (evidence phase) |
| **Status** | COMPLETE: PR #236 merged by the owner 2026-12-22T22:16:26Z (merge commit `11da0f5`) at head `90462b6`; verifier round 1 PASS at `09c8712` (no Important finding; its one nit closed by the closeout record [`2026-12-22-closeout-234-236.md`](2026-12-22-closeout-234-236.md)); every PR check green on `90462b6` (`Full gate (Ubuntu)` run 51175128369) |
| **Change type** | refactor (feature removal) |

## Task Contract

1. **Outcome:** the node the N150 drill runs on carries nothing of the cut multi-node design that tasks 1 and 2 left: its certificate no longer names `rikuri.local` (a name nothing answers, which a stolen key could only pose as), and it makes, reads and guards no node key, household registry or signed message, so a missing or damaged node key file no longer stops it serving.
2. **Scope:** household-https-plan.md §8 row W3 and §11 R9's W3 row, with §11.11 question 17 answered (a) (owner, 2026-12-18). Files: `tls.rs` (`HOUSEHOLD_NAME`, `san_names`), `node_key.rs`, `household.rs`, `message.rs`, `key_lost.rs` (the lost-key mode, `LEAVE` at the screen) and their tests, `boot.rs`, `console.rs`, `main.rs`, `lib.rs`; the greenboot required check `image/rootfs/usr/lib/greenboot/check/required.d/50-rikuri-control-plane` and its test; the threat model's rows that state the old properties (T27, T28, T30) and the plan's §8 status. **High-risk** (certificates, the boot path, the boot check). **Not included:** task 1's name constraints and the LAN address in the certificate (kept, question 4 and R3); `tls::household_ca_problem` (the join's check, a W1 leftover, noted for the backlog); every other directive (the 2026-12-11 hold stays in force for everything but W3).
3. **Done when:** red tests fail on `origin/main` (`be7f8be`) and pass on the change: a new server certificate does not name `rikuri.local` (read from the DER served over the real TLS handshake), a certificate made by an earlier build that names it is re-issued without it, a node whose node key is missing or damaged (beside a registry, the case that stopped it) serves its pages as usual and its screen shows the usual screen, and greenboot's check no longer passes on a `x-rikuri-node-key: lost` answer; an update over a state folder made by the old binary, run on the real binaries; the smoke run; the local full gate's steps; CI's `Full gate (Ubuntu)` and the image's VM drill on the PR head.
4. **Authority:** files in this worktree; `scripts/cargo.sh`, `safe-run.sh`, `ui.sh` and `full-gate.sh` with `RIKURI_UI_LOCAL=1` (this server runs no node); push of the task branch and a draft PR. The independent verifier is required (high-risk), run by the conductor. The owner merges.
5. **Limits:** one task; at most two repair cycles and two review rounds; the conductor's 90-minute session budget (more sessions may follow under `CONTINUE`).

## 0. Intent — the owner's words

- [x] Problem: "Build rework task W3 of docs/architecture/household-https-plan.md section 8: rikuri.local out of the certificate; remove the node key, registry and signed messages (section 11.11 question 17 (a)), including the node-key-lost mode and greenboot's acceptance of it." (owner directive 8, 2026-12-22, via the conductor).
- [x] Owner approved the intent: the conductor's owner answer of 2026-12-22 ("'1' = option 1: lift the 2026-12-11 hold for W3 only, as for W1/W2; build W3 now, before the N150 drill. High-risk: the owner merges.").
- [x] Question 17 (a), owner 2026-12-18: "remove the node key, the registry and the signed messages".

## 0b. Spec

- `san_names` no longer pushes `rikuri.local`. A server certificate whose recorded names differ from the wanted ones is already re-issued at boot (`tls::load`, the `m.names == wanted` test), so a node made by an earlier build gets a new server certificate, under the same CA, at the update's first boot. Devices trust the CA, not the server certificate, so nothing is installed again.
- The modules `node_key.rs`, `household.rs`, `message.rs` and `key_lost.rs` are removed, not left unused (standing rule (a)); the code stays in git history for R11. The boot no longer makes or reads a node key; `boot::Lost` and the daemon's lost-key branch go, the identity's lost mode (#186 H8) stays as it was.
- **Accepted detail (please confirm in the PR): files an earlier build wrote are left on disk, unread.** `node-key.der`, `household.json`, the replay record and the `node-key-lost` mark are neither read nor removed. Reason: roll back software, never data. If W3's image were rolled back, the older image would find its files as it left them; deleting `node-key.der` beside a `household.json` would put the older image into its lost-key mode. Nothing in the new daemon reads them, so they change nothing served (the red tests show it). Undo: a later task may remove them once no older image can be booted.
- **Kept:** a `LEAVE` an earlier build began at the screen and a power cut ended (`leaving-household` still there) is finished at boot, as `boot::finish_join` finishes an install cut short: the owner asked for it, so the next boot honours it. It moves into `boot.rs` with `forget`; `LEAVE` itself can no longer be typed (the screen that offered it is gone).
- `first_start` still counts `node-key.der` among a first boot's files, as an earlier build's: an older first start cut short after the node key, then updated, stays a first start instead of a lost identity.
- The screen: `Shown::NodeKeyLost`, `Left`, `LeaveFailed` go; `DRILL` no longer depends on the node key.
- greenboot: the `x-rikuri-node-key` case and `node_key_wrong` go; the plain port is asked only when a CA file is missing (the identity's case), so a `503` with `x-rikuri-node-key: lost` now fails the boot as any other wrong answer.

## 1. Plan

1. Red tests (one commit): `tests/no_node_key.rs` (planned as `tests/single_node.rs`, written as a file of its own; verifier round 1 nit 1) (the certificate over the real handshake, the re-issue, the lost or damaged node key beside a registry through the real boot and listeners, no node key made at a first start) and `image/tests/test_greenboot_control_plane.py` (the node key's answer fails the check).
2. The removal (one commit), with the tests of removed code removed with it and every change of a surviving test given its reason here.
3. Docs: THREAT_MODEL T27, T28, T30; the plan's §8 rows 1, 2 and W3; this record's evidence.
4. The upgrade drill on the real binaries, the smoke run, the local full gate, push, draft PR.

## 2. Build

Commits: `fd798da` (red), `5c0ca13` (the removal), then the docs and this record.

- [x] Clean as you go: the four modules and `tests/key_lost.rs` removed, not left unused; `boot::Lost` and the daemon's lost-key branch gone; `forget` moved from `key_lost.rs` into `boot.rs` with `finish_leave`, unchanged.
- [x] Security question: this touches the certificate (fewer names), the boot path and the boot check. Covered by `tests/no_node_key.rs` (through the real boot, HTTPS and plain listeners and the claim screen loop), `tls.rs`'s unit tests, `NoNodeKeyCase` in the greenboot test, the hand mutants and the upgrade run below. Nothing added; no dependency changed (every crate in `rikuri-control`'s `[dependencies]` is still used, checked by `grep`).

Test code changed beyond the red tests, with reasons (AGENTS.md §5):

- Removed with the code they tested: `tests/key_lost.rs`; `boot.rs`'s `the_first_start_makes_the_node_key_and_later_starts_keep_it`, `with_a_registry_a_lost_node_key_refuses_the_start_and_makes_none`, `lost_is_the_identity_or_the_node_key_and_nothing_else` (the `Lost` enum is gone; the identity's half stays covered by `identity_lost_names_what_is_missing_and_nothing_else_is_lost`); `console.rs`'s household task 3 block (the lost-key screen, `LEAVE`, `Left`, `LeaveFailed`); `console_loop.rs`'s `after_leave_nothing_typed_arms_until_the_daemon_started_over`; the greenboot test's `LostNodeKey` class and its `SHAPED_KEY`/`key_lost` helpers.
- Rewritten, the behaviour reversed by the task: `tls.rs`'s `every_server_certificate_names_rikuri_local` became `no_server_certificate_names_rikuri_local` (asserts the absence, at issue and after a re-issue); the three name lists that held `"rikuri.local"` lose it; three `verifies(…, "rikuri.local")` assertions now name `localhost` or `rikuri01.local`, so each still checks a name the certificate carries. `console_loop.rs`'s drill test: an earlier build's lost-key files now leave `DRILL` wanted (it was `!wants_drill`). `boot.rs`'s `a_first_start_cut_short_after_the_node_key_is_still_a_first_start` became `a_first_start_of_an_earlier_build_cut_short_after_its_node_key_is_still_a_first_start` (the key file written by hand, as an earlier build left it).
- Added: `console.rs`'s `an_earlier_builds_lost_key_files_change_nothing_and_leave_is_enter` and `drill_no_longer_asks_about_a_node_key`.
- Added in repair 1: `boot.rs`'s `a_boot_error_says_its_cause` (each `BootError` variant's text names its cause), for the mutant CI missed. A test added; none loosened.
- `no_screen_offers_a_join_or_another_node` loses the two removed variants from its list; no assertion changed.

No assertion of a surviving behaviour was loosened.

## 3. Debug

N/A: a feature removal, not a defect fix (the red tests prove the behaviour that replaces it).

## 4. Verify

- [x] Red first: on `fd798da` (the old code with the new tests) 4 of `tests/no_node_key.rs`'s 5 tests fail (the carried `LEAVE` test passes, as it should) and `NoNodeKeyCase` fails; all pass on `5c0ca13` (evidence log).
- [x] Workspace tests, clippy and fmt on the change (evidence log).
- [x] The real binaries: an update over a state folder the old binary made, and a node with its node key lost, both on the real daemons (evidence log, `evidence/2026-12-22-w3-node-key-out/upgrade-drill.*`).
- [x] Hand mutants of the changed code, all caught, with the strict command's baseline green (evidence log).
- [x] The local full gate at `625639b` (`RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh`, all 11 steps; step 8's pinned images ran on this server's Docker, which is not a live node's, as the conductor's rules for this host allow; verifier round 1 nit 2): `full-gate: all 11 steps passed`, exit 0; the smoke run `smoke: RESULT PASS 29/29 checks` (evidence log). CI stays the reference run.
- [x] Repair 1 of 2 (evidence phase, after verifier round 1's NOT YET PROVEN): CI's changed-lines mutants at `ba6642a` missed `boot.rs:59` `replace <impl fmt::Display for BootError>::fmt -> fmt::Result with Ok(Default::default())` (shard 0/8, job 157988595838: "3 mutants tested in 82s: 1 missed, 1 caught, 1 unviable"). The diff touched that impl (its `NodeKey` arm went), and no test read a boot error's text, which is what the daemon reports when a boot fails (`main.rs`, `return Err(error.into())`). Added `boot::tests::a_boot_error_says_its_cause`; CI's mutant and one per arm are now caught (evidence log). No production code changed.
- [x] CI's changed-lines mutants on `6fe0da7` (after repair 1): `Rust mutants (changed lines)` pass, shards 0–7 pass; shard 0/8 (run 51164112394, job 158016740639): `3 mutants tested in 74s: 2 caught, 1 unviable` (the mutant missed at `ba6642a` now caught). `Full gate (Ubuntu)` pass on `6fe0da7` (job 158016740162). At `ba6642a` the image build and both VM drills passed; their result on the new head is read from `gh pr checks`.
- [x] The independent verifier, run by the conductor (openai-codex/gpt-5.6-sol, one-shot, 701 s): round 1 at `ba6642a` NOT YET PROVEN (CI's changed-lines mutant missed; supplied by repair 1); round 1 re-run at `09c8712`: **PASS**, `Important: none`, one nit (below). Report: `~/reviews/rikurinode/pr236-09c87127e-r1.md` (outside git). Consumed: 1 of 2 repair cycles, 1 of 2 review rounds (the NOT YET PROVEN run corrected nothing in production code and was re-run as round 1). At `09c8712` every PR check passes, including the image build, both VM drills and `Rust mutants (changed lines)` (`gh pr checks 236`).

## 5. Close Out

- [x] Full gate: locally at `625639b`, all 11 steps passed (smoke 29/29); CI's run on the PR head is recorded when it finishes.
- [x] Knowledge layer: THREAT_MODEL T27, T28 and T30 no longer state the node key, the registry, the messages, the lost-key mode or `rikuri.local` in the certificate as current; the plan's §8 rows 1, 2, 4 and W3. No help page, runbook or UI text named the node key, `LEAVE` or the lost-key screen (`git grep` outside `docs/build-records` and the plan).
- Backlog, not started: `tls::household_ca_problem` is now used only by its own tests (the join's check, a W1 leftover); a later task may remove it.

## Skipped items — visible, never silent

- Verifier nit (round 1 at `09c8712`): `docs/architecture/household-https-plan.md:154` still says PR #236 is "waiting for CI and the verifier". Not fixed in this PR, because only Build Records may change after the verifier's PASS. Disposition: the plan's §8 W3 row moves to "merged with evidence" in the next docs change that touches the plan, after the owner merges; status wording only, no behaviour or evidence claim. Done after the merge by the closeout PR (record [`2026-12-22-closeout-234-236.md`](2026-12-22-closeout-234-236.md)).

## Evidence log

**Red run, `fd798da`** (`safe-run.sh cargo test --locked --offline -p rikuri-control --test no_node_key`):

```
test tests::a_first_start_makes_no_node_key ... FAILED
test tests::a_missing_or_damaged_node_key_changes_nothing_served ... FAILED
test tests::a_certificate_from_an_earlier_build_is_reissued_without_rikuri_local ... FAILED
test tests::a_leave_cut_short_by_an_earlier_build_is_finished_at_the_next_boot ... ok
test tests::the_served_certificate_does_not_name_rikuri_local ... FAILED
test result: FAILED. 1 passed; 4 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.16s
```

`python3 -m unittest image.tests.test_greenboot_control_plane.NoNodeKeyCase` on `fd798da`: `Ran 1 test … FAILED (failures=1)` (the old check passed the boot on the node key's answer).

**Green, `5c0ca13`:** `cargo fmt --all` (no change after), `cargo clippy --locked --offline --workspace --all-targets -- -D warnings` (clean), `safe-run.sh cargo test --locked --offline --workspace`: every binary `ok`, among them `rikuri_control` 334 passed, `no_node_key` 5 passed, `console_loop` 6, `single_node` 7, `rename` 25, `sign_in` 21. `python3 -m unittest image.tests.test_greenboot_control_plane`: `Ran 23 tests … OK`.

**The real binaries** (`evidence/2026-12-22-w3-node-key-out/upgrade-drill.sh`, output `upgrade-drill.out`): the old binary built from `fd798da` (sha256 `cff48042…`), the new from `5c0ca13` (`e57f5da4…`), each started in `unshare -Urm` with an empty `/run` (no system bus; the hostnamed path not exercised), on loopback ports 18443 and 18080, with `RIKURI_NAMES=rikuri01.local`. Case A, an update: the old binary's certificate names `DNS:rikuri.local`; the new binary on the same folder re-issues it (`server_certificate_issued=true`), the served SANs no longer name it, `/api/setup` answers `200` over HTTPS verified against the node's own CA, the CA's sha256 and `node-key.der`'s are unchanged, and the new daemon's log never mentions a node key; the old binary started again on the folder (a rollback) answers `200`. Case B, a node in a household with its node key lost: the old binary answers `503` with `x-rikuri-node-key: lost` on the plain port and no HTTPS; the new binary on the same folder serves `200` on both, and leaves `household.json` and `node-key-lost` where they were.

```
old: SANs: IP Address:127.0.0.1, IP Address:0:0:0:0:0:0:0:1, DNS:localhost, DNS:rikuri.local, DNS:rikuri01.local, DNS:srv2208811.local
new: SANs: IP Address:127.0.0.1, IP Address:0:0:0:0:0:0:0:1, DNS:localhost, DNS:rikuri01.local, DNS:srv2208811.local
new: CA sha256 0035fe4ff905cbb5; node-key.der sha256 51b0d57a026617f3 (left as it was)
old: plain port: HTTP/1.1 503 Service Unavailable x-rikuri-node-key: lost
new: plain port: HTTP/1.1 200 OK
new: /api/setup over HTTPS: 200 {"claimed":false,"claim":"armed",...
```

**Hand mutants** (`evidence/2026-12-22-w3-node-key-out/mutants.sh`, output `mutants.out`; each through `mutate.sh`, the test command strict: CAUGHT only on `test result: FAILED`; the baseline on the unmutated tree, `mutants-baseline.sh`, 448 passed, 0 failed, exit 0):

| Mutant | Result | The test written for it (mutate.sh does not keep the failing test's name, so this column is the intent, not an observation) |
|---|---|---|
| m1 `finish_leave` never finishes | CAUGHT | `no_node_key::a_leave_cut_short_by_an_earlier_build_is_finished_at_the_next_boot` |
| m2 `finish_leave` on every boot (`is_none` → `is_some`) | CAUGHT | the same, its second boot arming no code; and every restart test |
| m3 `EARLIER_NODE_KEY` not among the first files | CAUGHT | `boot::a_first_start_of_an_earlier_build_cut_short_after_its_node_key_is_still_a_first_start` |
| m4 `DRILL` with a lost identity (`&&` → `\|\|`) | CAUGHT | `console_loop`'s drill test |
| m5 `rikuri.local` pushed back in `san_names` | CAUGHT | `tls::no_server_certificate_names_rikuri_local`, `no_node_key`'s certificate tests, the name lists |
| m6 `finish_join` forgetting under `LEAVING` | CAUGHT | `single_node`'s `finish_join` tests |

**The local full gate at `625639b`** (`RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh`): steps 1 to 11 ran, step 8 in the pinned images; step 9's smoke run `smoke: RESULT PASS 29/29 checks`; last lines `full-gate: all 11 steps passed`, exit 0. Step 11 (warn-only) did not check the advisory audit locally: `full-gate: warning: advisory audit: no token (GITHUB_TOKEN or GH_TOKEN), so the last run was not checked`; CI's run checks it. (A `smoke: RESULT FAIL` line inside step 9's `cargo test` output is a smoke unit test's expected negative case, as are step 3's "FAILED to" lines.)

**Repair 1, CI's missed mutant** (`evidence/2026-12-22-w3-node-key-out/mutants-display.sh`, output `mutants-display.out`; strict, test command `safe-run.sh cargo test --locked --offline -p rikuri-control --lib boot::tests`). Red: CI's `Rust mutants shard 0/8` at `ba6642a` (run 51155905318, job 157988595838) reported `MISSED crates/rikuri-control/src/boot.rs:59:9: replace <impl fmt::Display for BootError>::fmt -> fmt::Result with Ok(Default::default())`. Green, with `a_boot_error_says_its_cause` added:

```
baseline:
baseline green
m7 BootError::fmt -> Ok(Default::default()) (CI's missed mutant): CAUGHT
m8 State arm says nothing: CAUGHT
m9 Random arm says nothing: CAUGHT
m10 Tls arm says nothing: CAUGHT
m11 Claim arm says nothing: CAUGHT
```

`boot::tests`: `test result: ok. 11 passed; 0 failed`.

**The local full gate after repair 1, at `2edd144`** (`RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh`, run again because the repair touched what it checks): exit 0, `smoke: RESULT PASS 29/29 checks`, `full-gate: all 11 steps passed`; step 11 warned as before (no token locally).
