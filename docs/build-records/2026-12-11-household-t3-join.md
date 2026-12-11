# Build Record — household task 3: "Start a new household" or "Join", and the join protocol (D29 P4, D31)

| | |
|---|---|
| **Date** | 2026-12-11 |
| **Author / session** | Claude (Hermes conductor, unattended build sessions) |
| **Branch** | `household/t3-join` (worktree `~/wt/rikurinode-household-t3`) |
| **Commits** | see the evidence log |
| **Status** | IN PROGRESS: part 1 of the task (the join protocol, `join.rs`) built in session 1; the transport, the pages, the console and the transfer are not built yet, so nothing is offered to the owner yet (standing rule (a)) |
| **Change type** | feature |

## Task Contract

1. **Outcome:** a second node joins the owner's household from a signed-in node's page with the 8-digit code its screen shows and a 6-digit check compared on both screens, after which it holds the household CA, the owner's password and the registry, and serves `https://<its name>.local` with no new install on any device.
2. **Scope:** household HTTPS plan §8 item 3 (P4, D31). High-risk (the household CA key and the owner's password hash cross the network; node-to-node authority). Files: a new `control-plane/crates/rikuri-control/src/join.rs` (the protocol), the node-to-node transport, the first page's "Start a new household" / "Join my household" choice, the console's join code and check, "Add a node" on each signed-in node's own page (owner's option A, 2026-12-11: task 4 moves it to `rikuri.local`), the registry's first write, the plan's §8 row 3, D31's row and §10 question 3, the threat model's T27 inventory and T29, help text for the pages. **Not included:** the election and `rikuri.local` hosting (task 4), devices (task 5), removal and re-key (task 6), finding the new node by mDNS (the owner types its address or name on the page until task 4).
3. **Done when:** (a) the join protocol's tests show: equal 6-digit checks and keys on an honest run; a relay with its own keys (even knowing the code) gives different checks on the two legs; a broken commitment, a tampered message, a different TLS channel, a wrong code and a reflected proof each refused; a code accepted at most once, five tries in all (also under concurrent tries), dead at 600 s; (b) hand mutants of each check killed and CI's `Rust mutants (changed lines)` green; (c) two real daemons on loopback complete a join through the pages and the console, and the joined node serves HTTPS under the household CA (a recorded run); every refusal shown on the page or the console, never swallowed; (d) the local full gate passes and CI's `Full gate (Ubuntu)` on the PR head.
4. **Authority:** files above; cargo and the repo's quality scripts, Docker only through them; Git on this branch, push, a draft PR. No new dependency (owner, 2026-12-11: "option 1, no new dependency: build the join from ring"). The independent verifier runs afterwards, by the conductor.
5. **Limits:** one task; at most two repair cycles and two review rounds; 90 minutes per session (several sessions expected; each hands off with the exact state).

## 0. Intent

- [x] Problem: plan P4: a second node needs the household CA and the owner's password, and the code that proves the owner stands at it must not be usable by a device in the middle.
- [x] Owner decisions (2026-12-11, relayed by the Hermes conductor):
  - §10 question 3: "option 1, no new dependency: build the join from ring (fresh key exchange inside TLS, commit-before-reveal, the 6-digit check derived from the exchange, the 8-digit code checked by an HMAC keyed by the code over the whole exchange, 5-wrong-tries limit on the new node); written up with its tests and mutation-checked."
  - Where "Add a node" lives: not answered; the conductor took the recommendation, option A: "task 3's 'Add a node' lives on each signed-in node's own page, task 4 moves it to rikuri.local (owner may change this)".
  - "all of this (node keys, CA, the join exchange) will be revisited when Bitcoin's post-quantum plan lands (January 2027, Bitcoin Optech #434); record it as a review trigger in THREAT_MODEL.md T27's algorithm inventory, naming each algorithm task 3 adds."
- [x] Owner approved the intent: owner directive 4, 2026-12-11. Started after #218 and #219 merged.

## 0b. Spec: the join protocol (`join.rs`)

Roles: the **host** is the signed-in node where the owner types the code; the **joiner** is the new node, whose screen shows the code. All messages travel inside one TLS connection (the transport, part 2); `channel` is that connection's TLS exporter value, which both sides feed in.

1. Host → joiner, **Commit**: SHA-384(`"rikuri-join-commit-v1\0"` ‖ host's ephemeral P-384 public key ‖ host nonce).
2. Joiner → host, **Offer**: the joiner's ephemeral P-384 public key and a 32-byte nonce.
3. Host → joiner, **Reveal**: the host's key and nonce; the joiner refuses one that does not match the commitment. Because the host committed before it saw the joiner's key, and the joiner sent its key before it saw the host's, neither side (nor a relay playing either side) can search for keys that make the two checks equal: a relay passes with chance one in a million per attempt.
4. Both: the transcript T = SHA-384 over a label, the channel, the commit, both keys and both nonces (each length-prefixed); the shared secret by ECDH P-384 (ring `agreement`); keys by HKDF-SHA-384 (salt T): the **6-digit check** (8 bytes as an integer, mod 10⁶), a **binding key**, and a 32-byte **session key** for the transfer.
5. The owner compares the 6 digits on both screens and confirms on the host's page (the host's state machine cannot prove the code before `confirm`).
6. Host → joiner, **host proof**: HMAC-SHA-384 keyed by the 8 code digits over `"host"` ‖ T ‖ binding key. The joiner counts the try **before** checking it, under a lock: 5 tries per code in all, single use, dead 600 s after it was made (or if the clock reads earlier than that). Only after the host's proof passes does the joiner send its own.
7. Joiner → host, **joiner proof**: the same with `"joiner"`; the host refuses a wrong one. Distinct role labels stop a proof being reflected back.

What each part buys, and what it does not:
- The binding key makes the proofs depend on the ECDH secret: someone who only watches cannot test code guesses against a recorded proof.
- A relay that runs the exchange with both sides learns each leg's secrets, and after it has seen a host proof it can find the code offline (10⁸ guesses). It never gets one unless the owner confirms a check that differs from the joiner's screen: **the 6-digit comparison is what stops a relay**, the code proves the owner stands at the new node, and the 5-try limit stops guessing against the new node. This is the protocol of the owner's option 1, weaker than a PAKE only in that one respect (a PAKE keeps the code secret even from a relay); recorded in the threat model.
- The code lives only in the joiner's memory: a restart makes a new code with five new tries, and restarting takes the person at the machine.

## Parts and their order

1. **The protocol** (`join.rs`, `tests/join.rs`): session 1. Done: see the evidence log.
2. **The transport:** the host opens TLS to the joiner's address (typed by the owner on the host's page until task 4 finds nodes by mDNS); the joiner has no household CA yet, so the host cannot authenticate its certificate and relies on the exchange instead; both sides feed rustls's `export_keying_material` value of that connection into `join.rs` as `channel`. To check before building: whether the workspace's rustls features allow a client verifier that accepts the joiner's certificate without a new feature or dependency, and the four messages' wire format (size-capped JSON, `deny_unknown_fields`, as `message.rs`).
3. **The joiner's side:** the first page's "Start a new household" / "Join my household" before any CA is made (today `boot.rs` makes the CA at the first start: this changes the first-start order, so the restart, first-start and greenboot rules of the verifier skill apply), the console's code (`CodeGate`) and 6-digit check.
4. **The host's side:** "Add a node" on each signed-in node's page (owner's option A), the code typed, the check shown and confirmed, the password confirmed (D31).
5. **The transfer** under the session key: the household CA, the owner's password hash, the registry (its first write: the lost-node-key boot refusal of task 2 must become a visible degraded answer first, task 2's flagged concern 2), the joiner's node key back; the joiner re-issues its certificate from the household CA and takes the next free name.
6. Help text, the recorded run of two real daemons, the full gate, the PR.

## Evidence log

- **Red** (`fc8d132`, refusing stub): `safe-run.sh cargo test --locked -p rikuri-control --test join` → `test result: FAILED. 0 passed; 21 failed` (every test fails as an assertion or an `unwrap` of the stub's refusal; the crate compiled). Clippy on the crate clean.
- **Green** (`d2b0e86`): the same command → `test result: ok. 21 passed; 0 failed ... finished in 1.13s`; `cargo test --lib join` → 3 passed (the leading-zero, draw-limit and lifetime unit tests); `cargo clippy --locked -p rikuri-control --all-targets -- -D warnings` clean; `cargo fmt --all` applied.
- **Hand mutants** of `join.rs` (`mutate.sh`, one per run, each against `--test join --lib`): see the table below.
