# Build Record — household task 2: the node key, the household registry and signed node-to-node messages (D29 P5)

| | |
|---|---|
| **Date** | 2026-12-11 |
| **Author / session** | Claude (Hermes conductor, unattended build session) |
| **Branch** | `household/t2-node-key` (worktree `~/wt/rikurinode-household-t2`) |
| **Commits** | `c809d1c` (red), `8c52e1b` (implementation), `10816a2`, `9e9699f` (docs), `80f6588` (two test repairs from hand mutants), `04e1579`, `108f266`, `9d5c5f9` (repair 1: tests for CI's seven missed mutants), `fe70f02`, `62461df` (record); merged as `30d5690`; closeout record on branch `household/t2-closeout` |
| **Status** | DONE: PR #218 merged by the owner (2026-12-11T21:24:57Z, merge commit `30d5690`) at head `62461df`; verifier round 2 PASS; CI green on that head |
| **Change type** | feature |

## Task Contract

1. **Outcome:** every node has its own P-384 node key, made once and never silently replaced, and the control plane can keep a household registry and accept a node-to-node message only when it is signed by a registered, not-removed node's pinned key, addressed to this node, fresh, and never seen before; so the later join, election and removal tasks build on proven node-to-node trust rather than on the household CA, which every node holds.
2. **Scope:** household HTTPS plan §8 item 2 (P5). High-risk (keys and node-to-node authority). Files: `control-plane/crates/rikuri-control/src/{node_key,household,message,boot,lib}.rs`, the daemon's start log line in `apps/rikuri-control-plane/src/main.rs`, this record, the plan's §8 row, the threat model's T28 and the lessons register's G10 where they state what exists. **Not included:** the network transport between nodes (mutual TLS with the peer accepted by its pinned key) and the 30-second heartbeats, because no second node exists until the join (task 3) and no message is sent before it; no message kind is defined here, so nothing in the running daemon sends or accepts one yet; no web page, API route or UI text; no registry is created by the daemon (a registry first exists when the owner starts or joins a household, task 3).
3. **Done when:** (a) the real daemon makes `node-key.der` (0600, PKCS#8 P-384) at its first start and on a node started before this change that has no household registry, keeps it across restarts (same public key logged), and refuses to start, saying why, when the key is missing, unreadable or of another curve while a registry exists; (b) a registry file is read only when whole and consistent (version-4 UUIDs, unique UUIDs and join numbers, P-384 points, this node present with its own key), any fault an error naming the file, never an empty household; (c) a message is accepted only when every check holds, and each refusal has its own test: forged signature, tampered body, signed by another key, unknown sender, removed sender, sender is this node, addressed to another node, older or newer than the window, replayed (also after a restart), the clock behind the last seen time, oversized, malformed; (d) hand mutants of each check killed and CI's `Rust mutants (changed lines)` green; (e) the local full gate passes and CI's `Full gate (Ubuntu)` on the PR head.
4. **Authority:** files above; `scripts/cargo.sh`/cargo, the repo's quality scripts and Docker only through them; Git on this branch, push, a draft PR. No new dependency (ring, base64ct, serde_json already in the lock). The independent verifier runs afterwards, by the conductor.
5. **Limits:** one task; at most two repair cycles and two review rounds; the session's 90-minute budget.

## 0. Intent

- [x] Problem: nodes of one household all hold the household CA's key (P1), so a certificate the CA signed proves nothing about which node is talking; the plan's P5 has nodes trust each other by pinned node keys, with signed, fresh, never-replayed messages (lessons register G10, EXEC-07).
- [x] Outcome: the node key, the registry and the message check, proven by tests and a run of the real daemon.
- [x] Who/what it affects: the control plane's state folder gains `node-key.der` (and, from task 3, `household.json` and `seen-messages.json`).
- [x] Open questions: the transport and heartbeats split (Task Contract, "Not included") is listed under "please confirm" in the PR.
- [x] Owner approved the intent: owner directive 3, 2026-12-11 ("household HTTPS build task 2: the node key, the household registry and signed node-to-node messages (P5)"); standing rule of 2026-12-11 (owner directive 1). Started after #217 merged (2026-12-11T19:50:59Z), as the owner's answer of 2026-12-11 required.

## 0b. Spec

- [x] Requirements: P5's node key (P-384, made at first start), registry (UUID, name, node key, join number, removed; copied to every node) and signed messages (time, nonce, refused if replayed or outside a window), with forged- and replayed-message tests (G10, EXEC-07).
- [x] Design:
  - `node_key.rs`: ring's `EcdsaKeyPair` (ECDSA P-384 SHA-384, fixed r||s signatures) in `node-key.der` (PKCS#8, 0600, written whole by `StateDir`). Made where the folder holds none **and no `household.json` exists**: until a registry exists no peer can have pinned the key, so a node started before this change gets one at its next start; with a registry it is `Lost`, an error, never re-made. The registry is read (not `exists`) so an unreadable one is an error. A damaged or other-curve key is `Unreadable` and left as it was.
  - `boot.rs`: the key is ensured right after the CA and before `node.json`, and `node-key.der` joins `FIRST_FILES`, so a power cut between the two still leaves a first start (the skill's "define first start by the whole state folder" rule). The daemon's start line logs `node_key_sha256` and `node_key_made`.
  - `household.rs`: `RegistryFile { version: 1, nodes: [Member { uuid, name, key (base64 uncompressed point), joined, removed }] }`, `deny_unknown_fields`, checked whole: version, at most 64 nodes, version-4 UUIDs, node names as `hostname::NodeName` parses them, join numbers from 1, keys that are P-384 points on the curve (an ECDH agreement with a throwaway key validates the point; ring offers no other public check), no UUID, join number or key twice, and this node listed, under its own key, not removed. `peer_key` answers `Unknown`, `Removed` or `ThisNode` otherwise. The daemon makes no registry: one first exists with "Start a new household" or "Join" (task 3).
  - `message.rs`: `Message { from, to, sent_unix, nonce (32 random bytes, hex), kind, payload }` serialized as the envelope's `body` string, signed over `"rikuri-node-message-v1\0" || body` (a domain-separation prefix, so a node-key signature over anything else never passes as a message). `open` checks, in order: at most 64 KiB; the envelope and body parse (`deny_unknown_fields`) and the nonce is 64 hex; the sender is a peer; the signature verifies under the sender's pinned key; this node is the recipient; the time within 60 s either way; then, under a lock, this node's clock not behind the latest accepted time; the (sender, nonce) not seen; fewer than 4096 seen; then the nonce is recorded in `seen-messages.json` (written whole, fsynced) and pruned of nonces whose message could no longer be accepted. A refusal records nothing.
  - Rejected: an in-memory replay cache (a restart would re-open the window: a captured message could be replayed after a restart); refusing all messages for a window after each start instead (60 s deaf after every restart); evicting old nonces when the list is full (an evicted nonce inside the window could be replayed: full refuses instead, visibly); signing the parsed message re-serialized (canonical JSON problems: the exact signed bytes travel instead).
- [x] Policy applied: no new dependency (ring, base64ct, serde_json already in the lock); every failure path returns a named error and is tested (standing rule (c)); nothing is offered that is not built: no message kind, sender or route exists yet (standing rule (a)).
- [x] Flagged concerns: (1) the transport and heartbeats split; (2) a lost node key with a registry stops the daemon at boot (exit 1, the error in the journal). Today no registry is ever written, so this cannot happen on a node; task 3, which first writes a registry, must turn it into a visible degraded answer at the node's screen (as #186 H8 did for a lost CA) before a registry ships, so that a failing boot check cannot roll an update back over a state problem. Both are under "please confirm" in the PR.

## 1. Plan

- [x] One sentence: a node key per node, a checked household registry, and a fail-closed message check, with no sender yet.
- [x] Blast radius: the state folder gains `node-key.der` at the next start of every node (and a node started before gets one); `boot` gains one step; no route, page or API changes; no existing file is rewritten.
- [x] Current behaviour: no node key, no registry, no node-to-node message (plan §3, "Peers"; `git grep -n 'node_key\|household.json'` on `origin/main` at `9ed399e` finds nothing in `control-plane/`).
- [x] Files and order: red tests with refusing stubs (commit `c809d1c`), then the implementation (`8c52e1b`), the docs, then two test repairs from hand mutants (`80f6588`, reasons in the mutant table).
- [x] Riskiest step: deciding when a key may be made (a quiet re-make would let a node change identity under its household); covered by the boot and node-key tests and the real-daemon run.
- [x] Verification: Task Contract "Done when".

## 2. Build

- [x] Typed, boundary-validated, size-capped: the envelope at 64 KiB before parsing, the registry at 64 nodes, the seen list at 4096; `deny_unknown_fields` on every file and message type.
- [x] Clean as you go: nothing replaced.
- [x] Security: touches keys and node-to-node authority (high-risk). Gate: the message check is the only way a peer's message is accepted; tests in `message.rs` cover each refusal; the key is never logged, only its SHA-256.

## 3. Debug

N/A: a feature, not a defect fix. The standing rule's "red tests first" is met by the red commit `c809d1c` (stubs that compile and refuse; 34 tests failed as assertions, see the evidence log).

## 4. Verify

- [x] Unit tests, failure paths included: 29 new tests (node key 7, registry 5, messages 14, boot 3); `rikuri-control --lib`: 345 passed, 0 failed.
- [x] Watched it work in the running system: the real daemon on a scratch state folder (evidence log, "Real daemon run").
- [x] Recovery path: the lost-key refusal triggered on the real daemon (step 4 of the run).
- [x] Regression guard fails on the old code: the red run at `c809d1c`.
- [x] Independent verification: round 1 (`108f266`, openai-codex/gpt-5.6-sol, report `~/reviews/rikurinode/pr218-108f266cb-r1.md`) FAIL on two Important findings, repaired in `9d5c5f9`; round 2 (`62461df`, same reviewer, report `~/reviews/rikurinode/pr218-62461dfa9-r2.md`) PASS, no open finding (see "Verifier round 2" in the evidence log).
- [x] Diff matches the plan.

## 5. Close Out

- [x] Full gate: passed locally at `04e1579`, all 11 steps (evidence log); CI on the PR head is the reference.
- [x] Scrap sweep: none (new modules only).
- [x] Reviewed per `REVIEW.md`: by the conductor's verifier, round 2 PASS at `62461df`.
- [x] Lesson loop: each of CI's seven missed mutants is now killed by a test ("Verifier round 1"). The lessons (a compound check needs inputs that fail only one half; a limit needs a test at exactly the limit; a value the log names something by needs literal vectors) are held by those tests and by CI's mutation run on every PR.
- [x] Knowledge layer: the plan's §8 row 2 and row 1 (merged), T28 in the threat model. No user-visible change, so no help page or runbook changes.
- [x] Commit messages explain why.

## Please confirm (owner)

1. **The split:** this task builds the node key, the registry and the message check; the transport between nodes (mutual TLS, peer accepted by its pinned key) comes with the join (task 3) and the 30-second heartbeats with the election (task 4), because no second node exists before them. Undo: fold them into this PR instead.
2. **A lost node key once a registry exists stops the daemon** (exit 1, the reason in the journal) rather than making a new key. Unreachable today (no registry is written); task 3 must give it a degraded answer at the node's screen before it writes a registry.
3. **Replay protection persists** seen nonces in `seen-messages.json` (one small write per accepted message) and refuses every message while this node's clock is behind the latest accepted time, so a replay is refused across a restart and a clock moved back cannot reopen the window. Undo: an in-memory cache, at the cost of replays after a restart.

## Skipped items — visible, never silent

- None. (Independent verification ran in the conductor's separate process with a different model; the builder did not grade its own work.)

## Evidence log

### Red run at `c809d1c` (stubs that refuse)

`cargo test --locked -p rikuri-control --lib` in `control-plane/`:

```text
test result: FAILED. 311 passed; 34 failed; 0 ignored; 0 measured; 0 filtered out; finished in 4.73s
```

The 34 failures are 26 of the 29 new tests and the 8 boot tests that existed before (the stubbed `ensure` refused every start). The three new tests that passed on the stub are the two that check error texts (`node_key::each_error_says_what_went_wrong`, `message::each_refusal_says_what_went_wrong`) and `with_a_registry_a_missing_key_is_lost_and_none_is_made` (the stub returns `Lost`); the hand mutant K1 below is what proves the last one.

### Green at `8c52e1b`

```text
test result: ok. 345 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 5.03s
```

`cargo clippy --locked --all-targets -- -D warnings`: finished with no warning (after renaming a test helper `from_peer` → `peer_says`, which clippy's `wrong_self_convention` refused).

### Real daemon run (2026-12-11, `8c52e1b`)

Script `$TMPDIR/t2-run.sh`: `cargo build -p rikuri-control-plane`, then the built binary with `RIKURI_STATE_DIR=<scratch>/state RIKURI_LISTEN=127.0.0.1:18443 RIKURI_HTTP_LISTEN=127.0.0.1:18080 RIKURI_NAMES=rikuri01.local`, started, waited for HTTPS, stopped with SIGTERM, four times; the log lines are grepped. Output:

```text
== 1. first start
[first] exit=0
node_key_made=true
node_key_sha256=3f63619d43cd… (64 hex; shortened here)
the node key was made
600 185 /home/hermes/.hermes/cache/scratch/t2-run.JXE4/state/node-key.der
ASN1 OID: secp384r1
NIST CURVE: P-384
== 2. second start: same key
[second] exit=0
node_key_made=false
node_key_sha256=3f63619d43cd… (64 hex; shortened here)
== 3. a node from before this change (no node key, no registry)
[upgraded] exit=0
node_key_made=true
node_key_sha256=b8b04b95ea1a… (64 hex; shortened here)
the node key was made
== 4. a household registry exists and the node key is lost
[lost] exit=1
2026-12-11T20:01:57.140941Z ERROR rikuri_control_plane: control plane cannot continue error=node-key.der is missing but household.json exists: the household knows this node by a key it no longer has, and a new one is never made by itself
0
```

(The last `0`: no `node-key.der` was made. Step 3 deletes the key by hand to stand for a node started before this change.)

### Hand mutants (2026-12-11, at `9e9699f`, in a copy of the worktree)

Each with the skill's `mutate.sh` (exact text replaced once, the file restored after), killed when `safe-run.sh cargo test -p rikuri-control --lib --locked --offline --no-fail-fast` failed. Every mutant compiles (each replaces a condition with `false`, a bound with `+ 1` or `<`, a statement with nothing, or a value with another of its type; the workspace denies no rustc warning, so an unused constant left behind is not a compile error).

| # | Mutant | Result |
|---|---|---|
| H1 | this node not refused as a peer (`uuid == self.me` → `false`) | caught |
| H2 | a removed node accepted as a peer | caught |
| H3 | the registry's version unchecked | caught |
| H4 | the 64-node cap off by one | caught |
| H5 | UUIDs unchecked | caught |
| H6 | node names unchecked | caught |
| H7 | join number 0 allowed | caught |
| H8 | a key checked by length only | caught |
| H9 | the `04` prefix check removed | **survived**: redundant with ring's own check; the check is removed and `a_key_in_another_form_is_refused` pins every form ring refuses (other prefixes, a real compressed point, 96 and 98 bytes, empty, an all-zero point), commit `80f6588` |
| H10 | the on-curve check off (`… .is_ok() \|\| true`) | caught |
| H11-H13 | a UUID, a join number, a key listed twice | caught (each) |
| H14 | this node's key not compared with `node-key.der` | caught |
| H15 | this node listed as removed allowed | caught |
| M1 | the 64 KiB cap off | caught |
| M2 | the nonce's form unchecked | caught |
| M3 | a bad signature accepted (`.or(Ok(()))`) | caught |
| M4 | the domain-separation prefix dropped (`&CONTEXT[..0]`) | caught |
| M5 | the recipient unchecked | caught |
| M6, M7 | the window one second wider, back and ahead | caught (each) |
| M8 | the clock-behind check off | caught |
| M9 | nonces pruned one second early (`<` for `<=`) | caught |
| M10 | nonces never pruned | caught |
| M11 | a replay accepted (the `return` removed) | caught |
| M12 | the 4096 cap off by one | caught |
| M13 | the latest accepted time not kept | caught |
| M14 | the seen-list lock removed | caught in the batch run, but **survived** three runs of `message::` alone: the first concurrency test passed because racing writers collide on the shared temporary file and only one is accepted. The test now asserts that every other copy is refused as `Replayed`, over 20 rounds of 8 threads behind a barrier (`80f6588`); with the lock removed it failed in 3 of 3 runs (`1 failed` each), and the real code passed 3 of 3 (60 rounds) |
| M15 | the window 61 s for 60 | caught |
| K1 | the registry ignored when making a key | caught |
| K2 | the key on disk ignored (always made anew) | caught |
| B1 | `node-key.der` not a first-start file | caught |

CI's `Rust mutants (changed lines)` is the required mutation evidence; its result on the PR head is for the conductor's verify step.

### Local full gate (2026-12-11, at `04e1579`, clean tree)

`RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh` in the worktree, on this server (no live node; Docker through the repo's scripts only): all 11 steps ran here, exit 0.

```text
smoke: RESULT PASS 29/29 checks
== 10/11 Rust dependencies: licences, advisories, bans and sources (control-plane/deny.toml)
advisories ok, bans ok, licenses ok, sources ok
full-gate: warning: advisory audit: no token (GITHUB_TOKEN or GH_TOKEN), so the last run was not checked
full-gate: all 11 steps passed
```

Step 11 only warns by design and could not read the audit's last run here (no token in the gate's environment). CI's `Full gate (Ubuntu)` on the PR head stays the reference run.

### Verifier round 1 (2026-12-11, `108f266`) and repair 1 (`9d5c5f9`)

Verdict FAIL, reviewer openai-codex/gpt-5.6-sol, report `~/reviews/rikurinode/pr218-108f266cb-r1.md`. CI's `Rust mutants (changed lines)` at `108f266` ([run](https://github.com/rikuripi/rikurinode/actions/runs/48866709850/job/150272064882)): 82 mutants, 63 caught, 12 unviable, 7 missed. The hand mutants above had not covered these seven forms.

| Finding | Disposition |
|---|---|
| I1 (Important): `message.rs:172` `&&` → `\|\|` in `is_nonce` survived | Fixed with a test: `an_oversized_or_malformed_envelope_is_refused` now sends nonces that fail only the length (32, 63, 65 hex) or only the alphabet (64 × `g`, 64 × `A`, one `z`, 64 bytes with a non-ASCII character), each refused as `Malformed`. Reason for the test change: the old single nonce (`short`) failed both halves, so it could not tell `&&` from `\|\|`. |
| I2 (Important): `node_key.rs:95` `fingerprint` → `String::new()` / `"xyzzy"` survived | Fixed with a test: `the_fingerprint_is_the_sha256_of_the_public_key` checks the SHA-256 vectors of `""` and `"abc"` as literals, that two node keys give different fingerprints, and that it equals `sha256_hex` of the public key. |
| Nit 1: `household.rs:128` `>` → `>=` | Fixed: `a_household_of_exactly_64_nodes_is_consistent` (64 distinct keys and join numbers, accepted). Fixed although a nit, because the required CI check stays red while any mutant is missed. |
| Nit 2: `message.rs:185` `>` → `>=` | Fixed: `an_envelope_of_exactly_the_limit_is_accepted` (a sealed envelope of exactly 65,536 bytes accepted; one byte more is `TooLarge`). |
| Nit 3: `SealError::fmt` empty | Fixed: `each_seal_error_says_what_went_wrong` (both variants' texts). |
| Nit 4: `NodeKey`'s `Debug` empty | Fixed: `the_debug_form_shows_only_the_fingerprint` (exact text `NodeKey { public_sha256: "<hex>", .. }`). |

No production code changed; tests were only added or extended, each with its reason above. The seven mutants replayed by hand with `mutate.sh` (script `$TMPDIR/t2-repair1-mutants.sh`; `safe-run.sh cargo test -p rikuri-control --lib --locked --offline -- household:: message:: node_key::`), first on the old tests (stashed), then on the new:

```text
== before repair (old tests, 108f266)
household.rs:128 > to >=: SURVIVED
message.rs:153 SealError fmt empty: SURVIVED
message.rs:172 && to || in is_nonce: SURVIVED
message.rs:185 > to >=: SURVIVED
node_key.rs:37 NodeKey Debug empty: SURVIVED
node_key.rs:95 fingerprint -> String::new(): SURVIVED
node_key.rs:95 fingerprint -> xyzzy: SURVIVED
== after repair (new tests)
household.rs:128 > to >=: CAUGHT
message.rs:153 SealError fmt empty: CAUGHT
message.rs:172 && to || in is_nonce: CAUGHT
message.rs:185 > to >=: CAUGHT
node_key.rs:37 NodeKey Debug empty: CAUGHT
node_key.rs:95 fingerprint -> String::new(): CAUGHT
node_key.rs:95 fingerprint -> xyzzy: CAUGHT
```

Surviving on the old tests proves each mutant compiles, so no CAUGHT above is a compile error. Targeted run after the repair: `test result: ok. 32 passed; 0 failed` (the three modules). Repair cycles used: 1 of 2; review rounds used: 1 of 2.

Local full gate after the repair, `RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh` at `fe70f02` (clean tree), all 11 steps ran here, exit 0:

```text
test result: ok. 351 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 5.22s
smoke: RESULT PASS 29/29 checks
advisories ok, bans ok, licenses ok, sources ok
full-gate: warning: advisory audit: no token (GITHUB_TOKEN or GH_TOKEN), so the last run was not checked
full-gate: all 11 steps passed
```

(A `smoke: RESULT FAIL` line in step 9's log comes from the smoke tool's own negative test, `a_failed_smoke_run_exits_one`.) CI's `Full gate (Ubuntu)` and `Rust mutants (changed lines)` on the pushed head are the reference.

### Verifier round 2 (2026-12-11, `62461df`) and CI on the merged head

Verdict PASS, reviewer openai-codex/gpt-5.6-sol, report `~/reviews/rikurinode/pr218-62461dfa9-r2.md` (base `9ed399e`, head `62461df`). The report confirms the correction from `108f266` to `62461df` changes tests and this record only, each test change with its reason, and that I1, I2 and the four round-1 nits are now caught. It raises no new Important finding and no new nit. Review rounds used: 2 of 2; repair cycles used: 1 of 2.

CI at `62461df` (observed with `gh pr checks 218`):

- `Full gate (Ubuntu)`: pass ([run](https://github.com/rikuripi/rikurinode/actions/runs/48872753800/job/150293339460)).
- `Rust mutants (changed lines)`: pass ([run](https://github.com/rikuripi/rikurinode/actions/runs/48872753635/job/150293339139)); its log: `82 mutants tested in 12m: 70 caught, 12 unviable` (0 missed). The 12 unviable are `Default` substitutions for types without a `Default`, refused at compile time.
- OS image workflow (image build and check, VM rollback drill, USB installer install): pass ([run](https://github.com/rikuripi/rikurinode/actions/runs/48872753596)).

The owner merged PR #218 at that head (2026-12-11T21:24:57Z, merge commit `30d5690`), with the three "Please confirm" points above as written. "Done when" (a) to (e) are proven: (a) to (c) by the tests and the real daemon run above, (d) by the hand mutants and CI's mutation run, (e) by the local full gate and CI's full gate. Revert: `git revert -m 1 30d5690`.
