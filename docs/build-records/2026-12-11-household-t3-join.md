# Build Record — household task 3: "Start a new household" or "Join", and the join protocol (D29 P4, D31)

| | |
|---|---|
| **Date** | 2026-12-11 |
| **Author / session** | Claude (Hermes conductor, unattended build sessions) |
| **Branch** | `household/t3-join` (worktree `~/wt/rikurinode-household-t3`) |
| **Commits** | see the evidence log |
| **Status** | DONE pending the owner's merge (high-risk): verifier round 2 PASS at `a65c748`, CI green there (see "Verifier round 2" at the end); PR #220 marked ready for review. Earlier status: parts 1 to 6 built (the join protocol `join.rs`; the wire format and channel value `join_wire.rs`; the drivers over one connection `join_link.rs`; the new node's join desk `join_desk.rs`, the join on the HTTPS port by ALPN, and the screen's JOIN; the host's attempt `join_host.rs`; the API for adding a node behind a step-up; the "Add a node" page at `/add-node`; part 5a (a node with an owner joins nothing), 5b (a lost or damaged node key answered, never a stop, and its recovery `LEAVE`), 5c (the transfer: the sealed channel, the hello and admission, the registry's format 2, the `Household`/`Installed` messages and the new node's checks, its install under a mark, the drivers, the new node's side wired with its name and its start again under the household CA, and the host's side wired with the page's added, not added and unsure words), and part 6 (help text in `install-node.md` §4, T29, and the recorded run of two real daemons through the page: the new node joined and serves HTTPS that verifies under the host's CA and not its old one). Each red first and hand-mutated, in draft PR #220. The owner answered the two questions before part 3 (1a and 2A, 2026-12-11) and the two after part 5b (1a; 2a by the conductor's recommendation). The local full gate passed at `c47ba53`; the verifier's round 1 at `9ee371f` FAILED on one Important finding (I1, a claim racing a join), repaired in repair cycle 1 of 2 (see "Verifier round 1 and repair 1" at the end); the PR stays a draft until round 2 and CI on the repaired head |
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

## 0c. Draft spec: the transfer (part 5c, not built yet)

Written 2026-12-12 for the session that builds it; builder-level choices, each to be listed under "please confirm" in the PR when built.

1. **When:** only after both code proofs passed, on the same TLS connection, both sides holding the 32-byte session key `K`. Each message is sealed with AES-256-GCM (ring `aead`) under a key per direction from HKDF-SHA-384 over `K` (labels `rikuri-join-transfer-v1 host` / `... joiner`), a 96-bit counter nonce per direction, the message kind as additional data; size-capped JSON with `deny_unknown_fields`, as `join_wire.rs`. A message that does not open, or comes out of order, ends the join on both sides with words.
2. **Joiner → host, `Hello`:** its node id (`node-uuid.json`, `node_id.rs`, the registry's `uuid`) and its node key's public point.
3. **Host:** refuses a node id or key already in its registry (not removed); picks the next free name (`rikuriNN`, the lowest number no member uses); writes its registry first, the new member marked pending (a new field in task 2's registry format: a versioned format change, with `household::check`'s tests) (a host with no registry yet first writes itself as member 1); a write failure ends the join, said on the page. (Built 2026-12-12, the checks only: a removed member's id or key is refused too, see part 5c's second piece in the evidence log. The write built 2026-12-12 as `household::add_pending`, with the format change to version 2; see part 5c's third piece.)
4. **Host → joiner, `Household`:** the household CA certificate and key, `owner.json` (the password hash only, never the password), the registry, the name given. (Built 2026-12-12 with `Installed`, `join_household.rs`; see part 5c's fourth piece.)
5. **Joiner, before writing anything:** refuses if it now has an owner (5a, looked at again here), if the CA's key does not match its certificate, is not P-384 or not name-constrained, or if the registry does not pass `household::check` with this node's id and key (these checks built 2026-12-12 as `join_household::check_household`, with the name and the hash's form; the writes built 2026-12-12 as `join_household::install`, under a `joining-household` mark whose cut is forgotten by the next start; the name and `Installed` not yet); then replaces `ca.key.der`/`ca.crt.der`, deletes `server.crt.der`, `server.key.der` and `server.json` (re-issued under the new CA: a new key invalidates what the old one signed), writes `owner.json` and `household.json` last, deletes `claim.json`, sets its name, and sends `Installed`. A cut before `household.json` leaves a node that boots under the household CA without a registry: it is still unclaimed only if `owner.json` was not written, so the order and its crash cases need their own tests and a run on the real binary.
6. **Host, on `Installed`:** marks the member joined (no longer pending) and the page says the node was added, with its new name and address; without `Installed` the page says it was not added and the pending member stays visible until "Remove a lost node" (task 6) or a later join of the same node replaces it. (Built 2026-12-12, part 5c (b), with one change, **please confirm**: once the host has written the new node down as pending, a failure no longer says "not added" but `unsure`: the household may have reached the new node, which may have installed it and started again, so the page says this node cannot tell, points at the new node's screen, and names the pending entry; a failure before that write says "not added". The page shows the name, not the address: the address is the one the owner typed.)
7. **The joiner restarts its HTTPS identity** under the household CA (today the identity loads at boot only: the daemon re-boots in-process, as after the screen's `NEW`), and its screen shows "joined" with its new name.

Tests to write first: an honest transfer between two nodes over loopback TLS (the joiner's new chain verifies under the host's CA and the old CA does not verify it); each refusal in 5; a tampered and a replayed message; a cut after each write on the joiner; a host write failure; the name taken when two joins race.

## Parts and their order

1. **The protocol** (`join.rs`, `tests/join.rs`): session 1. Done: see the evidence log.
2. **The transport:** the host opens TLS to the joiner's address (typed by the owner on the host's page until task 4 finds nodes by mDNS); the joiner has no household CA yet, so the host cannot authenticate its certificate and relies on the exchange instead; both sides feed rustls's `export_keying_material` value of that connection into `join.rs` as `channel`. To check before building: whether the workspace's rustls features allow a client verifier that accepts the joiner's certificate without a new feature or dependency, and the four messages' wire format (size-capped JSON, `deny_unknown_fields`, as `message.rs`).
3. **The joiner's side** (owner's answers 1a and 2A: the console's `JOIN`, and today's start order kept):
   - 3a. **The join desk** (`join_desk.rs`, `tests/join_desk.rs`): done this session (red `f82819c`, green `d3ad56e`). The daemon's in-memory code, armed by the screen over `join.sock`, withdrawn when the screen lets go, one join at a time, the check and each refusal sent to the screen.
   - 3b. **The join through the HTTPS port**: done this session (red `f29d0f8`, green `9f10245`). The host's join client offers only ALPN `rikuri-join/1` (`join_wire::host_client_config`), the node's TLS config accepts it after HTTP/1.1 (`tls.rs`), `serve_tls_with_join` hands such a connection to the desk with its exporter value, from loopback, link-local and private addresses only, and `main.rs` binds `join.sock` (mode 0600) and serves the desk. Until part 5, a proven code ends with a warning in the log that the node did not join (no transfer exists yet), and the screen has shown `proven`: part 5 replaces this.
   - 3c. **The screen's JOIN**: done this session (red `00096f6`, green `d2be96b` and `11dec04`). On an unclaimed node with its identity whole, the claim screen offers "type JOIN"; JOIN opens a blocking link to the desk (`console::JoinLink`) and shows the join code, then each host's check (as `123 456`) and how each join ended; Enter stops joining and the daemon withdraws the code; no daemon, a closed link or an unknown line is shown as a problem. A claimed node never offers or accepts JOIN. The text points at "Add a node", which part 4 builds. Owner directive 11 (the screen on tty1) stays its own task: this part did not touch the units.
4. **The host's side:** "Add a node" on each signed-in node's page (owner's option A), the code typed, the check shown and confirmed, the password confirmed (D31).
   - 4a. **The host's attempt** (`join_host.rs`, `tests/join_host.rs`): done this session (red `3e6b10e`, green `ec90685`, then the repair below). `HostJoins`: one attempt at a time to a typed `host:port`, connecting with the join's TLS client, refusing a server that negotiates no join protocol before any step, holding the check for the owner's answer (no answer within five minutes is no), and ending with `Proven` or `Refused(words)`; the slot is freed before the end is published.
   - 4b. **The API** (`http.rs`, `access.rs`, `join_host.rs`'s `parse_target` and `state`; `tests/join_route.rs`): done (red `700b396`, green `11c22d9`). `POST /api/household/join` (`{address, code}`, a signed-in owner with the CSRF token and a step-up bound to this action: D31's password confirm, consumed only after the address and the code are read, so a typing mistake does not ask for the password again; `202`, or `400`/`403`/`409` with words), `GET /api/household/join` (the latest attempt since the node started: `idle`, `connecting`, `check` with its digits, `confirmed`, `proven`, `refused` with why), `POST /api/household/join/answer` (`{same}`; `204`, or `409` when no check waits). The typed address is an IP address with an optional port (443 when none), `http://` or `https://` and one trailing slash allowed, as the new node's screen shows it; only home-network addresses (private, link-local, loopback) are taken, so the join stays on the LAN. **Builder's narrowing, please confirm:** names (`rikuri02.local`) are refused for now with words pointing at the address on the new node's screen: resolving a `.local` name from the daemon is not testable on this host or in CI, and finding nodes by name comes with task 4's mDNS. Still to do in 4b: hand mutants of the page. The page itself: done (red `d6858b3`, green `5ad3c4a`; evidence below). **Builder's narrowing, please confirm:** the password is confirmed when the owner starts (the step-up is spent by the start), not again at the answer to the check: one password per added node.
5. **The transfer** under the session key: the household CA, the owner's password hash, the registry (its first write: the lost-node-key boot refusal of task 2 must become a visible degraded answer first, task 2's flagged concern 2), the joiner's node key back; the joiner re-issues its certificate from the household CA and takes the next free name.
   - 5a. **A node with an owner joins nothing**, refused by the daemon itself: done (red `57c7c5f`, green `ef61c50`).
   - 5b. **A lost or damaged node key is answered, never a stop** (the common core: the plain port's `503` with `x-rikuri-node-key`, the screen, the greenboot check, the boot once the key is whole): done (red `675b97f`, `90b0ed0`, `eddd3a6`; green `1874eca`, `c2808ea`, `ce00b17`). The recovery at the screen, asked in the handoff of 2026-12-12 and answered (below): done (red `b678da6`, green `95cf6a2`).
   - 5c. **The transfer itself** (spec §0c): its sealed channel done (red `468b047`, green `6d60481`, known answer `719234c`); the new node's `Hello` and the host's admission done (`join_hello.rs`, red `5a4ca55`, green `ad0e1a4`); the registry's format 2 (pending members) and the host's registry write and mark done (`household::add_pending`/`mark_joined`, red `9b48fa2`, green `717c865`, not yet called by the join); the `Household` and `Installed` messages and the new node's checks before it writes done (`join_household.rs`, red `cf7d549`, green `56cc87d`, not yet called by the join); the new node's ordered writes and the start that forgets an install cut short done (`join_household::install`/`finish_join`, red `6ba48d3`, green `ad11bbc`, the install not yet called by the join); the transfer drivers over one connection done (`host_transfer`/`joiner_transfer`, red `e470a1b`, green `a42590a`); the daemon's calls: the new node's side (serve.rs's join connection, the name, the in-process re-boot, the screen's words) done in part 5c (a), and the host's side (`join_host.rs`'s attempt sends the household, its state and the page's words) done in part 5c (b) (red `940f568`, green `046bf1c`, tests `1cc40c8`).
6. Help text, the recorded run of two real daemons, the full gate, the PR: help text (`install-node.md` §4) and the run done (part 6 in the evidence log); the full gate before the PR is marked ready.

## Open owner questions (asked 2026-12-12, after part 5b)

1. **What the owner can do at the screen when the node key is lost or damaged.** **Answered** (owner, 2026-12-11 in the owner's time, relayed by the Hermes conductor): "1a. The screen offers the typed word LEAVE: the node makes a new key, forgets the household (registry, household CA, owner password), starts over as a new unclaimed node with its Bitcoin data kept, and is re-added with 'Add a node'; other nodes keep a dead entry until task 6."
2. **A node that never joined a household, with its node key damaged.** **Not answered by the owner**; the conductor took the recommendation, **2a**: "a node that never joined a household makes a new key at startup when its key is damaged, and logs it", which the owner may change. Undoing it is one branch in `node_key::ensure` (and its line in `key_lost::problem` and greenboot's `node_key_wrong`).

How it was built (part 5b's recovery in the evidence log): `LEAVE` forgets every file in the control plane's state folder (`/var/lib/rikuri/control-plane`) but its `.lock` files. That folder holds no Bitcoin data (none exists yet in this stage), so "its Bitcoin data kept" holds by construction, and the node's name file (`/etc/hostname`, outside the folder) is kept too. "Other nodes keep a dead entry until task 6" needs nothing here: no node writes a registry until the transfer (part 5c) exists.

## Open owner questions (asked 2026-12-11, before part 3)

1. **Where the new node asks "Start a new household" or "Join".** (a) **On its own screen (console)**: it shows "type JOIN to join your household", then the 8-digit code; the first web page stays today's claim flow for a new household. Only the person at the machine can choose, and nothing about the choice crosses the network (recommended). (b) **On its first web page**, as P4 step 1 drafts it: easier to find, but anyone on the home network who opens the page first could pick an answer (a stranger's "Join" only delays the owner; a stranger's "Start new" is still stopped by the console-only claim code).
2. **The new node's own CA before it joins.** (A) **Keep today's start order**: every node makes its own CA at its first start, as now; "Join" replaces it with the household CA and re-issues the certificate. No device ever installed the replaced CA (the owner joins from an already-trusted node), and the first-start, recovery and greenboot code stage 1 already tested stays as it is; cost: one new, owner-triggered case where a node's CA is replaced, with its own tests (recommended). (B) **No CA until the choice is made**, as P4 step 1 drafts it: the node serves only its screen and plain HTTP until then; cost: the first-start order, the greenboot check and the smoke run all change, on code already drilled.

**Answered 2026-12-11** (owner, relayed by the Hermes conductor): "1a and 2A. Q1 (a): the new node asks on its own screen (console): 'type JOIN to join your household', then the 8-digit code; the first web page stays today's claim flow for a new household. Q2 (A): keep today's start order; every node makes its own CA at first start, and 'Join' replaces it with the household CA and re-issues the certificate, with its own tests." Recorded in the plan's §10 and D31. The owner also asked that the setup screen be the monitor's first screen (owner directive 11, its own task after this one unless this task's console work makes it the smaller change), and that CI's missed mutants be killed before the verifier (done: rows 34 to 40).

**How part 3 reaches the new node's daemon (builder's design, within the answers above; please confirm in the PR):** the claim screen runs as its own unit with `IPAddressDeny=any`, so it cannot serve the join itself. The daemon serves it, on its existing HTTPS port (443), chosen by TLS ALPN (`rikuri-join/1`, offered only by the host's join client): no new port and no firewall change. The screen asks the daemon over a Unix socket in the state folder (both units already share it and allow `AF_UNIX`) to arm a code; the code lives only in the daemon's memory while the screen keeps that socket open, and the daemon streams the check and the outcome back to the screen. Nothing is written to disk, so the spec's "the code lives only in the joiner's memory" holds.

## Evidence log

- **Red** (`fc8d132`, refusing stub): `safe-run.sh cargo test --locked -p rikuri-control --test join` → `test result: FAILED. 0 passed; 21 failed` (every test fails as an assertion or an `unwrap` of the stub's refusal; the crate compiled). Clippy on the crate clean.
- **Green** (`d2b0e86`): the same command → `test result: ok. 21 passed; 0 failed ... finished in 1.13s`; `cargo test --lib join` → 3 passed (the leading-zero, draw-limit and lifetime unit tests); `cargo clippy --locked -p rikuri-control --all-targets -- -D warnings` clean; `cargo fmt --all` applied.
- **Hand mutants** of `join.rs` (`mutate.sh`, one per run, each against `--test join --lib`): see the table below.

| # | Mutant | Result | Test that kills it, or why it is equivalent |
|---|---|---|---|
| 1 | The reveal's commitment check skipped | Caught | `a_reveal_that_does_not_match_the_commitment_is_refused`, `a_reveal_with_a_changed_nonce_or_key_is_refused` |
| 2 | The commitment leaves out the host's nonce | Caught | `a_reveal_with_a_changed_nonce_or_key_is_refused` |
| 3 | The transcript leaves out the channel | Caught | `a_different_tls_channel_makes_the_proof_fail_and_the_checks_differ` |
| 4 | The transcript leaves out the joiner's nonce | Caught | `a_tampered_offer_makes_the_joiner_refuse_the_hosts_proof` |
| 5 | The transcript leaves out the host's nonce, the host's key or the joiner's key | Survived at first | Bound anyway (the host's nonce and key by the commitment the joiner checks, both keys by the ECDH secret the proofs depend on), so no run of the protocol can tell; kept in the transcript as the owner's "over the whole exchange". Killed now at unit level by `the_transcript_covers_every_part_of_the_exchange` (commit `54b52eb`), which also pins the length prefixes |
| 6 | The proof leaves out the transcript | Caught (after `117331a`) | `a_proof_depends_on_the_binding_key_and_the_transcript` |
| 7 | The proof leaves out the binding key (so an observer could test code guesses) | Caught | `a_proof_depends_on_the_binding_key_and_the_transcript` |
| 8 | The proof leaves out the role label | Caught | `the_host_refuses_a_wrong_or_reflected_joiner_proof` (the reflected proof) |
| 9 | The host accepts any joiner proof, or checks it under the host's role | Caught | `the_host_refuses_a_wrong_or_reflected_joiner_proof` |
| 10 | The joiner skips the host proof check | Caught | `a_wrong_code_is_refused_and_counted` and others |
| 11 | `used` never set, or never checked | Caught | `a_code_is_used_once`, `two_concurrent_right_tries_admit_exactly_one` |
| 12 | Expiry `>=` → `>`; the clock-behind check dropped; `10 * 60` → `10 + 60` | Caught | `a_code_lives_ten_minutes_and_not_before_it_was_made` (599 live, 600 dead, made−1 dead) |
| 13 | Tries `>=` → `>`; the try counted after the check; `MAX_TRIES` 6 | Caught | `five_tries_in_all_then_even_the_right_code_is_refused`, `concurrent_wrong_tries_count_five_and_no_more` |
| 14 | The check `mod 10⁷`; its zero padding dropped; the check from fixed bytes | Caught | `the_check_is_six_digits_with_leading_zeros` (20 runs), the unit test `a_check_below_100000_keeps_its_leading_zeros`, `every_exchange_has_its_own_check_and_key` |
| 15 | The session key all zeros | Survived at first | Killed by the session-key assertions added to `every_exchange_has_its_own_check_and_key` (`117331a`) |
| 16 | The session key from the check's HKDF output | Survived | Killed by `the_session_key_is_not_the_checks_source` (`54b52eb`) |
| 17 | The public-key length check dropped | Caught | `an_offer_whose_key_is_not_a_p384_point_is_refused` |
| 18 | The code parser takes any separator, or skips the digit check | Caught | `a_typed_code_is_read_with_or_without_its_separator` |
| 19 | The code draw's rejection dropped (a biased code) | Survived at first | Not observable by drawing codes; the draw was split into `Code::from_draw` and pinned by `a_draw_at_or_above_the_limit_is_drawn_again` (`117331a`); `>=` → `>` and the check dropped both caught |
| 20 | The code's display without the dash; `Debug` printing the digits | Caught | `a_new_code_is_eight_digits_shown_as_two_groups_of_four`, `a_code_and_a_session_key_are_never_printed` |
| 21 | The transcript without its length prefixes | Survived at first | Killed by the shifted-byte case added to `the_transcript_covers_every_part_of_the_exchange` (`43f7823`): a byte moved from the channel through the commitment into the joiner's key |

Part 2 (`join_wire.rs`, `join_link.rs`; red `54b52eb` and `43f7823`, green `78f7aa6` and `a07ccfd`):

| # | Mutant | Result | Test that kills it, or why it is equivalent |
|---|---|---|---|
| 22 | The message size cap off, or `>` → `>=` | Caught | `a_message_over_the_size_cap_is_refused_before_it_is_parsed` (2049 refused, 2048 read) |
| 23 | `deny_unknown_fields` dropped | Caught | `a_message_of_the_wrong_shape_is_refused` (the `extra` field) |
| 24 | A wrong length reported as malformed | Caught | `a_message_of_the_wrong_shape_is_refused` |
| 25 | The host's proof encoded as the joiner's | Caught | `every_step_survives_the_wire`, `the_host_and_joiner_proofs_are_different_steps` |
| 26 | The exporter under another label | Survived at first | Both ends used the same wrong label, so they still agreed; killed by `the_channel_value_is_the_exporter_under_the_join_label` (`43f7823`), which pins the label's bytes |
| 27 | The host's client allows TLS 1.2 as well | Survived: equivalent | The verifier refuses every TLS 1.2 handshake signature, so the connection still fails (`the_host_refuses_tls_1_2`); two guards, one masking the other. rustls keeps `ClientConfig::supports_version` private, so the version list cannot be read in a test |
| 28 | The TLS 1.3 handshake signature not checked | Not run (pattern changed by `rustfmt`); not testable here | Needs a TLS server that sends a certificate whose key it does not hold, which rustls cannot be made to do. The check is defence in depth: the join's exchange, bound to the channel, is what authenticates. Recorded as not proven |
| 29 | The owner's confirmation ignored | Caught | `a_check_the_owner_does_not_confirm_sends_no_proof` (no try counted on the new node) |
| 30 | The frame cap off | Caught | `the_new_node_refuses_steps_out_of_order_and_oversized_frames` |
| 31 | A closed connection after the host's proof not shown as a refusal; end of file reported as an I/O error | Caught | `a_wrong_code_ends_the_join_on_both_sides_and_counts_one_try`, `a_check_the_owner_does_not_confirm_sends_no_proof` |
| 32 | The host takes any step after its proof as a refusal | Survived at first | Killed by `the_host_refuses_a_step_other_than_the_joiners_proof_after_its_own` (this commit) |
| 33 | The new node sends no proof; the check not shown on its screen | Caught | `an_honest_join_over_tls_ends_with_one_key_and_one_check` |

CI's `Rust mutants (changed lines)` at `a0d760a` (run 48891496889) reported 7 missed of 111 (72 caught, 32 unviable). The owner asked (2026-12-11) that they be killed before the verifier. Each got a test, then the same mutant was run by hand (`~/.hermes/cache/scratch/join-mutants5.sh`, `mutate.sh` against `--test join --test join_wire --test join_link`); all compile. **Test-code change, with its reason:** one assertion made stricter (`a_code_and_a_session_key_are_never_printed` now compares the whole `Debug` text with `"Code(..)"` instead of only checking the digits are absent, which an empty output also passed); nothing loosened.

| # | Mutant (CI's) | Result | Test that kills it |
|---|---|---|---|
| 34 | `join.rs:71` `Debug for Code` → `Ok(())` | Caught | `a_code_and_a_session_key_are_never_printed` |
| 35 | `join.rs:193` `Display for JoinError` → `Ok(())` | Caught | `every_join_error_says_what_happened` (each variant's words as literals) |
| 36, 37 | `join_link.rs:25` `CONFIRM_TIMEOUT` `5 * 60` → `5 + 60`, `5 / 60` | Caught | `the_waits_are_ten_seconds_per_step_and_five_minutes_to_confirm` (300 s as a literal) |
| 38 | `join_link.rs:49` `Display for LinkError` → `Ok(())` | Caught | `every_link_error_says_what_happened` |
| 39 | `join_link.rs:105` `len > MAX_BYTES` → `>=` | Caught | `the_new_node_refuses_steps_out_of_order_and_oversized_frames` (a frame of exactly 2048 bytes is read, then refused as out of order, not as too large) |
| 40 | `join_wire.rs:57` `Display for WireError` → `Ok(())` | Caught | `every_wire_error_says_what_happened` |

Part 3a, the join desk (`join_desk.rs`; red `f82819c`, green `d3ad56e`):

- **Red** (`f82819c`, a stub that compiles and refuses everything): `safe-run.sh cargo test --locked -p rikuri-control --test join_desk` → `test result: FAILED. 1 passed; 11 failed` (the one that passed, `nothing_joins_without_an_armed_code`, asserts a refusal, which the stub gives).
- **Green** (`d3ad56e`): the same command → `test result: ok. 12 passed; 0 failed ... finished in 0.03s`; `cargo clippy --locked -p rikuri-control --all-targets -- -D warnings` clean. **Test-code change after the red commit, with its reason:** the `join` helper now moves each end of the in-memory pipe into its side's future, so an end closes when its side is done, as a real connection does; before, both ends lived until the helper returned and the host waited out its 10-second step timeout instead of seeing the new node close (3 tests failed on that, not on the desk). No assertion changed.
- The socket tests bind a real Unix socket in a scratch state folder (a leftover file named `join.sock` is replaced) and talk to it as the screen will (`join_desk::ask`).

| # | Mutant of `join_desk.rs` (`join-mutants6.sh`, `join-mutants7.sh`, against `--test join_desk`) | Result | Test that kills it |
|---|---|---|---|
| 41 | Dropping a ticket never withdraws the code; or withdraws whatever code is armed | Caught | `dropping_the_ticket_withdraws_the_code`; `a_new_code_replaces_the_old_one_and_the_old_ticket_withdraws_nothing` |
| 42 | The one-join-at-a-time check skipped; never released; the refused second join not shown | Caught | `a_second_join_while_one_runs_is_refused_and_shown`; `an_armed_code_joins_once_...` (a stuck flag answers `Busy`, not the used code's refusal) |
| 43 | The check, `proven`, or a refusal not sent to the screen | Caught | `an_armed_code_joins_once_...`, `a_wrong_code_is_refused_on_the_screen_with_the_tries_left` |
| 44 | An unreadable clock arms a code (as 0) | Caught | `an_unreadable_clock_arms_no_code`, `the_socket_tells_the_screen_when_no_code_can_be_armed` |
| 45 | The code not sent to the screen first | Caught | every test through `code_of` |
| 46 | Any request arms a code; `JOIN` case-sensitive | Caught | `the_socket_refuses_anything_but_join_and_arms_nothing` |
| 47 | The request read without the 16-byte cap (or with a 65-byte one) | Survived at first | The over-long cases still ended in a newline and were refused anyway; killed by the 64-byte request with no newline added to `the_socket_refuses_anything_but_join_and_arms_nothing` (this commit), which must be answered, not read without end. **Test-code change, with its reason:** one case added; nothing loosened |
| 48 | An unknown request or a failed arm not answered on the socket | Caught | `the_socket_refuses_...`, `the_socket_tells_the_screen_when_no_code_can_be_armed` |
| 49 | The screen closing does not withdraw the code | Caught | `the_screen_asks_over_the_socket_and_holds_the_code_while_it_stays` |
| 50 | A leftover `join.sock` kept (bind fails) | Caught | `the_screen_asks_over_the_socket_...` |
| 51 | `proven` parsed by prefix; the newline not stripped | Caught | `the_screen_lines_round_trip` |

Part 3b, the join through the HTTPS port (`serve.rs`, `tls.rs`, `join_wire.rs`, `main.rs`; red `f29d0f8`, green `9f10245`, then `a8801dc` and the socket-mode fix):

- **Red** (`f29d0f8`: `serve_tls_with_join` and `join_allowed` as stubs that ignore the desk and refuse every address): `safe-run.sh cargo test --locked -p rikuri-control --test join_serve` → `test result: FAILED. 2 passed; 4 failed` (the two that passed check that the pages and a browser's HTTP/1.1 are unchanged, which the stub keeps). **Test-harness change, with its reason:** `tests/common`'s `Node` now serves its HTTPS listener through `serve_tls_with_join` with a desk, as `main.rs` does, so every existing integration test now runs against the join-capable listener (all still pass, below).
- **Green** (`9f10245`): `join_serve` 6 passed. **Test-code change after the red commit, with its reason:** the two "closed" cases accepted only `LinkError::Closed`; on a real TCP connection the node closes with the host's commitment unread, so the host may see a reset (`Io`) instead of the end of the stream. Both mean the node closed without answering; the test now accepts either and nothing else, which still fails if the listener read the frame as a page request (the host would read an HTTP answer as a malformed step).
- **Whole workspace** at `9f10245`: `safe-run.sh cargo test --locked --workspace --no-fail-fast` → 18 test binaries, every one `ok` (lib 358, `join` 22, `join_desk` 12, `join_link` 8, `join_serve` 6, `join_wire` 9, `sign_in` 20, `rename` 22, `smoke` 8, and the rest), exit 0; `cargo clippy --locked --workspace --all-targets -- -D warnings` clean.
- **The socket's mode** (`a8801dc` red, then the fix): `the_screen_asks_over_the_socket_...` now asserts the socket is `0600`; red: `left: 509 right: 384` (0775 under this host's umask 002); green after `bind_console` sets `0600`. On the node the unit's `UMask=0077` and the 0700 state folder already kept it private; the explicit mode makes it hold whatever the umask.
- **The real binary** (`~/.hermes/cache/scratch/t3-run.sh`: the debug daemon on a fresh `RIKURI_STATE_DIR`, loopback ports 18443/18080, the screen's side played by `join-sock-client.py`, which masks the code's digits):

  ```text
  srw------- join.sock
  --- JOIN:
  code DDDD-DDDD
  --- HELLO:
  refused unknown request
  --- pages still served:
  200 1.1
  daemon exit=0
  INFO rikuri_control_plane: join desk: the screen's socket socket="join.sock"
  INFO rikuri_control::join_desk: join code armed and shown on the node's screen (never logged)
  INFO rikuri_control::join_desk: join code withdrawn: the screen let it go
  ```

  A join over the real binary's HTTPS port waits for part 4's host side; the same path is exercised in-process by `a_host_joins_through_the_nodes_https_port` against the real composition's listener and identity.

| # | Mutant of part 3b (`join-mutants8.sh`, `join-mutants9.sh`) | Result | Test that kills it, or why |
|---|---|---|---|
| 52 | The join's ALPN never dispatched; or every connection dispatched | Caught | `a_host_joins_through_the_nodes_https_port`; `the_pages_are_unchanged_on_the_same_port` |
| 53 | The LAN check inverted; `join_allowed` always true, or `==` | Caught | `a_host_joins_...` (loopback refused); `a_join_is_taken_from_the_lan_and_this_machine_only` |
| 54 | The desk not run on a join connection | Caught | `a_host_joins_...` |
| 55 | The node's TLS config without the join's protocol | Caught | `a_host_joins_...` |
| 56 | The join's protocol before HTTP/1.1 in the node's list | Survived at first | No client offered both, so the server's order never decided; killed by the second offer in `a_browser_still_gets_http_1_1` (the join's protocol beside HTTP/1.1 gets the pages), which pins that only a client offering the join alone reaches the desk |
| 57 | The host's client offers no ALPN, or HTTP/1.1 as well | Caught | `a_host_joins_...` |

Not testable over loopback, recorded: a join from a public address reaching `join_connection` (the unit test pins `join_allowed`, and the call is killed by mutant 53's inversion); the exporter-failure branch (rustls gives an exporter value on every TLS 1.3 connection).

Part 3c, the screen's JOIN (`console.rs`, `main.rs`'s `claim_screen`; red `00096f6`, green `d2be96b`, fix `11dec04`):

- **Red** (`00096f6`, stubs: `wants_join` false, `on_desk` unchanged, `JoinLink::open` refusing, no join text): `cargo test --lib console::` → `FAILED. 28 passed; 4 failed`; `--test console_join` → `FAILED. 0 passed; 2 failed`.
- **Green** (`d2be96b`): `console::` 32 passed; `console_join` 2 passed. Then the link-drop case was made stricter (**test-code change, with its reason:** it dropped the link and the reader together, so it could not see that the reader, a clone of the socket kept by the screen's reader thread, held the socket open; it now drops the link alone and waits for the desk to withdraw the code). Red on `d2be96b`: `the desk never became armed=false`, a real defect: Enter on the screen would have left the code armed. Fix `11dec04`: `JoinLink`'s `Drop` shuts the socket down for every clone; green: `console_join` 2 passed.
- `cargo clippy --locked --workspace --all-targets -- -D warnings` clean (one test loop over a single element became two cases, the prompt and a claim code's screen).
- **The real binary** (`~/.hermes/cache/scratch/t3c-run.sh`: the debug daemon on a fresh state folder, then `claim-screen` fed `JOIN`, a pause, Enter, and the end of input; the join code's digits and the CA fingerprint lines masked by the script; this host's public address replaced by `A.B.C.D` here):

  ```text
  === screen redrawn ===
  Rikuri Node

    Address:  http://A.B.C.D

    Certificate fingerprint (SHA-256), to compare with your browser's.
    It is not the claim code: never type it.

    Joining your household. On a node of your household, open its page,
    choose "Add a node", and type this code there:

      Join code:  DDDD-DDDD

    Both screens will then show a 6-digit check.

    Press Enter to stop joining; the code then stops working.

    Ctrl+Alt+F1 returns to the login screen.
  (after Enter: the first screen again, with "type JOIN")
  ##### claim-screen exit=0
  INFO rikuri_control_plane: join desk: the screen's socket socket="join.sock"
  INFO rikuri_control::join_desk: join code armed and shown on the node's screen (never logged)
  INFO rikuri_control::join_desk: join code withdrawn: the screen let it go
  daemon exit=0
  ##### JOIN with the daemon stopped
    This node could not start joining your household. Press Enter to
    go back; type JOIN to try again.
    the control plane's join desk could not be reached: Connection refused (os error 111)
  ```

  The first screen before JOIN showed "Already have a Rikuri household? To add this node to it, type JOIN / and press Enter." below the claim prompt.

| # | Mutant of part 3c (`join-mutants10.sh`, against `--lib --test console_join`) | Result | Test that kills it |
|---|---|---|---|
| 58 | JOIN accepted on a claimed node; while the identity is lost; any word; only in capitals | Caught | `join_is_asked_only_on_an_unclaimed_node_with_its_identity_whole`, `join_is_not_asked_while_the_identity_is_lost` |
| 59 | A new check keeps the last join's outcome | Caught | `the_desks_lines_build_the_join_screen` |
| 60 | A refusal before any code shown as a join screen | Caught | `the_desks_lines_build_the_join_screen` |
| 61 | Letting go of the link leaves the socket open; the link never sends `JOIN` | Caught | `the_screen_gets_a_code_holds_it_and_withdraws_it_by_letting_go` |
| 62 | No JOIN offer on the claim code's screen | Caught | `the_prompt_offers_join_on_an_unclaimed_node_only` |
| 63 | The check not grouped `123 456`; "proved" or "refused" not shown | Caught | `the_join_screen_shows_the_code_the_check_and_how_it_ended` |

`main.rs`'s input loop (keys and desk lines on one channel, a link generation so a let-go link's lines are never shown) has no harness; it is exercised by the real-binary run above (JOIN, the code, Enter, the withdrawal; and no daemon).

Part 4a, the host's attempt (`join_host.rs`; red `3e6b10e`, green `ec90685`, repair in the next commit):

- **Red** (`3e6b10e`, a stub refusing everything): `safe-run.sh cargo test --locked -p rikuri-control --test join_host` → `FAILED. 0 passed; 7 failed`.
- **Green** (`ec90685`): 7 passed, three runs in a row; clippy clean. **Test-code change after the red commit, with its reason:** the `settled` helper, waiting for an attempt's end after the owner's answer, also skips `Check` now: after a "no", the check stays published until the new node has closed, and the old helper returned that `Check` as if it were the end. No assertion changed.
- **Hand mutants** (`join-mutants11.sh`, then `join-mutants12.sh` after the repair):

| # | Mutant of `join_host.rs` | Result | Test that kills it, or why |
|---|---|---|---|
| 64 | Two attempts at once; the slot never freed | Caught | `one_attempt_at_a_time_and_no_answer_without_a_check`; `an_address_where_nothing_listens_is_refused_in_words` |
| 65 | The owner's answer ignored (always yes; always no) | Caught | `a_check_the_owner_does_not_confirm_proves_nothing`; `the_owner_confirms_...` |
| 66 | The end not published; `Proven` published as a refusal | Caught | every test through `settled` |
| 67 | `confirm` taken without a check shown (the state test dropped) | Survived: redundant | The answer's sender is put in place only when the check is published and taken by the first answer, so the state test could never decide; it was removed, and `no_answer_is_taken_while_connecting` (new) pins that no answer is taken before a check |
| 68 | `Confirmed` not published | Survived at first | Killed by the assertion added to `the_owner_confirms_...`: right after `confirm(true)` the page reads `Confirmed` or `Proven`, never the check |
| 69 | The join protocol not checked after the handshake | Survived at first | No test had a TLS server without the join protocol; killed by `a_server_that_does_not_take_joins_is_refused_in_words` (new), which also checks the host sent no step |
| 70 | The check not published; the answer's sender never put in place | Caught | `the_owner_confirms_...`, `one_attempt_at_a_time_...` |

- **Repair found while killing mutant 68 (reasoned, not reproduced):** `confirm(true)` sent the answer and then published `Confirmed`; once the answer is sent the attempt may finish and publish `Proven` first, which the late `Confirmed` would then overwrite, leaving the page waiting forever. `Confirmed` is now published before the answer is sent. The race needs the whole proof round trip to finish between two statements, so no test reproduced it; the new assertion pins the order's visible effect.

- **Part 2 runs** (`a07ccfd` plus the test above): `safe-run.sh cargo test --locked -p rikuri-control --test join --test join_wire --test join_link --lib` → lib 358 passed, `join` 21, `join_link` 6, `join_wire` 8, none failed; clippy with `-D warnings` clean. `join_link`'s tests run both drivers over a real loopback TLS 1.3 connection (rcgen's self-signed certificate on the new node's side, `host_client_config` on the host's), so the channel value is the real exporter value.
- **Local full gate, first run** (at `8e37f9f`): failed at step 3, `test_debt_ratchet`: `rust_lint_allows: 14 (floor 11)`: the three new test files each opened with `#![allow(clippy::unwrap_used, clippy::expect_used)]`. **Test-code change, with its reason:** the three files now hold their tests in a `#[cfg(test)] mod tests` (as `tests/route_policy.rs` does), so clippy.toml's `allow-unwrap-in-tests` covers them with no `#[allow]`; no assertion changed (a re-indent only; the same 35 tests pass). `debt_ratchet.py` → `ok, 10 counters at their floors`.
- **Local full gate, second run** (at `b912d69`, `RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh` on this server, Docker available): `full-gate: all 11 steps passed`, exit 0 (the "FAILED to ..." lines in step 3 are the negative tests' expected output). CI's `Full gate (Ubuntu)` remains the reference run.
- **Local full gate, third run** (at `c694bfa`, parts 3a to 3c in, same command): `full-gate: all 11 steps passed`, exit 0; Playwright `607 passed`; the Rust test step's lib `364 passed` and every integration binary `ok` (including `join_desk` 12, `join_serve` 6, `console_join` 2); step 9's smoke run against the built daemon passed. The `FAIL plain ... /ca.crt` line in the log is the expected output of `main.rs`'s `a_failed_smoke_run_exits_one` test; the advisory-audit warning is the no-token case. CI's `Full gate (Ubuntu)` remains the reference run.

Part 4b, the API for adding a node (`http.rs`, `access.rs`, `join_host.rs`; red `700b396`, green `11c22d9`):

- **Red** (`700b396`: the three routes declared and routed, handlers answering `503 not built`, `parse_target` refusing everything, `state` always none): `safe-run.sh cargo test --locked -p rikuri-control --test join_route` → `FAILED. 1 passed; 8 failed` (the one that passed, `a_signed_out_or_forged_request_reaches_nothing`, checks refusals the shared access check already gives before any handler).
- **Green** (`11c22d9`): `join_route` 9 passed, `route_policy` 8, `join_host` 9. Whole workspace: `safe-run.sh cargo test --locked --workspace --no-fail-fast` → every binary `ok` (lib 364, `join_route` 9, `route_policy` 8, `sign_in` 20, `rename` 22, `smoke` 8, `ui_pages` 9 and the rest), 0 failed; `cargo clippy --locked --workspace --all-targets -- -D warnings` clean; `cargo fmt --all` applied. The ts-rs types `JoinStart`, `JoinAnswer`, `JoinReport` are committed under `ui/src/generated` as `the_ui_types_are_the_rust_types` prints them.
- **Test-code changes, with their reasons:** `tests/route_policy.rs`'s pinned route surface gains the three routes (EXEC-05: a route is added on purpose, here); after the red commit one test's wrong-code construction was rewritten for clippy's `manual_strip` (same code, no assertion changed).
- `tests/join_route.rs` runs two real nodes on loopback through `tests/common`'s `Node` (the real composition: `api_router` and `serve_tls_with_join` with a desk): the host signed in by its claim, the new node's code armed on its desk as its screen arms it. It covers the honest join through the page (the page's check equals the new node's screen, `proven` on both), the step-up (none, one minted for another action, a wrong password, a token used twice), signed-out and CSRF-less calls, a check the owner says differs (refused on both, no proof sent), a wrong code (refused on both), an answer with no check (`409`), a second start while one runs (`409` with words), a bad address or code (`400` with words, nothing started, the step-up kept for the corrected try), an unreachable address (`refused`, "could not reach ..."), and the address forms (`parse_target`: 13 taken, 4 public refused, 11 malformed refused).

| # | Mutant of part 4b (`join-mutants13.sh`, `join-mutants14.sh`, against `--test join_route`) | Result | Test that kills it, or why |
|---|---|---|---|
| 71 | `parse_target`: no `https://` prefix; the trailing slash kept; no trim; no brackets; port 0 taken; `0.0.0.0` taken; public taken; the class test inverted; default port 80 | Caught | `a_typed_address_is_read_as_the_new_nodes_screen_shows_it`; `a_bad_address_or_code_is_refused_before_anything_starts` |
| 72 | `state` always none; the latest attempt never kept | Caught | every test that reads the state |
| 73 | The address not checked in the handler | Caught | `a_bad_address_or_code_...` |
| 74 | The step-up looked at but not consumed in `join_start` | Caught (`join-mutants14.sh`) | `starting_needs_the_password_again_for_this_action` (the token's second use is `403`). In `join-mutants13.sh` the same pattern hit `change_password`'s identical line first, so that run (SURVIVED) mutated the wrong handler and is not evidence |
| 75 | The handler's step-up refusal skipped | Survived: masked | The shared access check (`step_up_check`) refuses any token not live for this action and session before the handler runs; the handler's own refusal matters only when two requests with one token race between that check and the handler, which a test cannot make happen reliably (no slow step between them). Same layering as `change_password` (B0.4) |
| 76 | The step-up consumed before the address and the code are read | Caught | `a_bad_address_or_code_...` (the same token must start the corrected try) |
| 77 | Busy answered `400`; a start answered `200` | Caught | `one_node_is_added_at_a_time`; every start |
| 78 | The check reported as `connecting`; `refused` without why; `proven` as `confirmed` | Caught | `the_owner_adds_a_node_through_the_page`, `a_check_the_owner_says_differs_adds_nothing` |
| 79 | The answer always yes; always no; no check answered `400`; an answer `200` | Caught | `a_check_the_owner_says_differs_...`, `the_owner_adds_...`, `an_answer_without_a_check_is_refused` |

Part 4b, the "Add a node" page (`ui/src/secure/AddNode.svelte`, `ui/src/lib/api.ts`, the link on `Home.svelte`, `/add-node` in `ui.rs`'s `SECURE_PAGE_ROUTES` and the smoke definition; red `d6858b3`, green `5ad3c4a`):

- **What it does:** the node's page (`/home`) gains a "Your household" card with an "Add a node" link. `/add-node` reads the session (signed out: to `/signin`) and the latest attempt (one still running is shown again after a reload; an ended one leaves the form). The form takes the new node's address (as its screen shows it), the 8-digit join code (`inputmode="numeric"`, `autocomplete="one-time-code"`, placeholder `1234-5678`, accepted with or without the hyphen or a space and sent as `1234-5678`; anything else is said and nothing is sent) and the owner's password. The password goes only to `POST /api/step-up` for `POST /api/household/join` (D31's confirmation), whose token travels in `x-step-up` beside the start; a wrong password is said and cleared, a wait is counted. The page then polls `GET /api/household/join` each second: connecting, the check as `123 456` with "Same digits" and "Different" (`POST /api/household/join/answer`), confirmed, and the end. A reply that is not exactly the API's shape (`parseJoin`: a check that is not 6 digits, a refusal without why, extra fields) is said ("Couldn't read how adding the node is going. Still trying…") and never shown as a state. Every start refusal has its own words (off the home network, a code the node refuses, not an address, no step-up, another join running, the node failing, no answer), and a join refused shows the node's reason.
- **Until part 5, the page says a proven code added nothing** (standing rule (a), (b)): "The new node proved its join code and the checks matched. This version of Rikuri Node can't yet hand your household to the new node, so it was not added." Part 5 replaces this text with the transfer's end.
- **Red** (`d6858b3`: the tests and the texts, against the UI built before the page): the Playwright run (`RIKURI_UI_LOCAL=1 scripts/quality/ui.sh test` on the earlier `ui/dist`) failed every "adding a node" test it reached and nothing else (13 failures seen, all `adding a node`, 286 other tests passed, at the phone and phone-webkit widths), and was stopped there because each missing page waits out its 30 s timeout (log kept at `~/.hermes/cache/scratch/addnode-red.log`, outside git). The Rust side: with `ui.rs` and `smoke.json` at their earlier lists, `safe-run.sh cargo test --locked -p rikuri-control --test ui_pages add_node` → `the_add_node_page_is_the_secure_app_over_tls_only ... left: 404 right: 200`, `FAILED. 0 passed; 1 failed`.
- **Green** (`5ad3c4a`): `RIKURI_UI_LOCAL=1 scripts/quality/ui.sh build` (audit, type check, build) passed; `RIKURI_UI_LOCAL=1 scripts/quality/ui.sh test` → `723 passed (2.9m)`, exit 0 (every test at phone, phone-webkit, tablet and desktop, the 29 new "adding a node" tests among them at each of the four widths, 116 runs, plus the text-keys check). `cargo fmt --all --check` clean; `safe-run.sh cargo test --locked -p rikuri-control --test ui_pages --test smoke` → 10 and 8 passed; `--lib smoke` → 21 passed; `python3 -m unittest scripts/quality/tests/test_smoke.py` → 27 OK. Whole workspace at `5ad3c4a`: `cargo clippy --locked --workspace --all-targets -- -D warnings` exit 0; `safe-run.sh cargo test --locked --workspace --no-fail-fast` → exit 0, 21 test binaries, 529 passed, none failed. The local full gate was not re-run this session (last run at `b912d69`); it runs before the PR is marked ready.
- **Test-code changes, with their reasons:** `scripts/quality/tests/test_smoke.py`'s `test_the_shared_file_still_says_what_ci_probed_before` pins the secure routes CI probes; it gains `/add-node` because the page is added on purpose and the smoke run must probe it (the same list `ui.rs` and `smoke.json` hold, which `smoke.rs`'s tests compare). No assertion was removed. `tests/ui_pages.rs` gains a test for `/add-node` (secure app over TLS, `308` to HTTPS on the plain port, `405` for a POST), as for `/name`.
- **The real binary, two daemons, through the page in a browser** (`~/.hermes/cache/scratch/t3d-run.sh`: the debug daemon built with this `ui/dist`, the host on `127.0.0.1:18443` claimed with its own screen's claim code, the new node on `127.0.0.2:28443` with its screen's side played by `desk-client.py`, which sends `JOIN` and logs every line with the code's digits masked; the browser tool on `https://localhost:18443`, the node's CA not installed so certificate errors were set aside for this run only). Screenshots in [`evidence/2026-12-12-add-node-page/`](evidence/2026-12-12-add-node-page/):
  - `01-add-node-form.png`: the form from the node page's "Add a node" link.
  - `02-add-node-check.png`: address `127.0.0.2:28443`, the screen's code typed without its hyphen, the password; the page shows `989 044`; the new node's screen side received `check 989044` (the same digits).
  - `03-add-node-proven.png`: after "Same digits", the page says the code was proven and the node was not added; the new node's screen side: `proven`.
  - `04-add-node-refused.png`: "Start again" with the wrong code `0000-0000`: the page shows "The node was not added. Why: the new node refused the code: its screen says why (a wrong, used or expired code, or no tries left)"; the new node's screen side: `refused this code has already been used` (the code was used up by the proven join, so the wrong code was never even tried).
  - The new node's screen side, as logged: `0.0s code DDDD-DDDD`, `56.7s check 989044`, `73.2s proven`, `88.2s check 456594`, `90.0s refused this code has already been used`.
  - The host's log: `step-up granted for one action method=POST path=/api/household/join`, `join: adding a node target=127.0.0.2:28443`, `the owner answered the join's check same=true`, `join: the new node accepted the code`, then for the second try `join: adding the node failed ... why=the new node refused the code: ...`.
  - The new node's log: `join code armed and shown on the node's screen (never logged)`, `join: the host proved the code`, `WARN ... join: the host proved the code, but this build does not receive a household: the node did not join`, `WARN ... join refused error=this code has already been used`.
- **Not yet done for the page:** the help text beyond the page's own (part 6). The hand mutants of the page follow.

| # | Mutant of the page (`~/.hermes/cache/scratch/addnode-mutants.sh`: each one `RIKURI_UI_LOCAL=1 scripts/quality/ui.sh build` then `ui.sh test`, the whole Playwright suite at four widths) | Result | What kills it |
|---|---|---|---|
| 80a | `startJoin` sends no `x-step-up` header | Caught | the "adding a node" tests that start a join (the mocked API refuses a start without the step-up's token) |
| 80b | `parseJoin` takes a 5-digit check | Caught | the test that a reply not of the API's shape is said and never shown as a state |
| 80c | `joinCode` sends the code as typed, not as `1234-5678` | Caught | the tests that type the code without its hyphen or with a space |
| 80d | Polling stops once a check is shown | Caught | the tests that follow the check to `confirmed` and the end |
| 80e | A `409` (another join running) not given its own words | Caught | the busy refusal's test |
| 80f | A wrong password not cleared from the field | Caught | the wrong-password test |

Each mutant's run took 3.3 to 3.9 minutes (log times 00:51:41 to 01:12:48), the length of a full build plus the whole suite, so each was killed by a failing test, not by a type check or build that stopped early (which ends within a minute). After the last mutant the script rebuilt a clean `ui/dist` (`clean build ok`).

Part 5a, the daemon refuses a join on a node with an owner (`join_desk.rs`, `main.rs`, `tests/common`; red `57c7c5f`, green `ef61c50`):

- **Why:** the screen offers `JOIN` only on an unclaimed node (part 3c), but the daemon armed a code for anything that asked over `join.sock`, and a code armed before the owner claimed the node (the claim needs only the claim code, typed in a browser) stayed good for a join afterwards. A claimed node taking a household would replace its owner and CA, so the daemon now refuses by itself: `JoinDesk::for_node(dir, now)` (what `main.rs` and the tests' real composition use) arms no code while `owner.json` exists (`owner::exists`, as the claim screen reads it) and `serve` refuses a join on such a node before any step, telling the screen "this node already has an owner, so it cannot join a household". `JoinDesk::new(now)` (no state folder) stays for the protocol's own tests. Part 5's transfer must look again when it writes (an owner could claim the node during a join), and will be tested for it.
- **Red** (`57c7c5f`, `for_node` a stub that ignored the folder): `safe-run.sh cargo test --locked -p rikuri-control --test join_desk` → `FAILED. 12 passed; 2 failed`: `a_claimed_node_arms_no_code_and_takes_no_join` (`left: None right: Some(Claimed)`) and `the_socket_tells_the_screen_a_claimed_node_joins_nothing` (the screen got a code).
- **Green** (`ef61c50`): `join_desk` 14 passed, `join_route` 9, `join_serve` 6, `console_join` 2; `cargo clippy --locked --workspace --all-targets -- -D warnings` clean (built with `RIKURI_UI_DIR` at the main checkout's `ui/dist` while the page's mutants rebuilt this worktree's; these tests serve no pages).
- **Test-code change, with its reason:** `tests/common/mod.rs`'s `Node` builds its desk with `for_node` over its own state folder, as `main.rs` now does, so the real composition is what the route tests drive.
- **The real binary** (`~/.hermes/cache/scratch/t5a-run.sh`, one daemon on `127.0.0.1:18543`, the screen side played by `desk-client.py`, digits masked):

```
== 1. unclaimed: the screen's JOIN
   0.0s  code DDDD-DDDD
== 2. the owner claims the node (claim code from its screen, then POST /api/claim)
claim: HTTP 201
owner.json present
== 3. claimed: the screen's JOIN again
   0.0s  refused this node already has an owner, so it cannot join a household
   0.0s  (the daemon closed the link)
== the daemon's log (join lines)
... INFO rikuri_control::join_desk: join code armed and shown on the node's screen (never logged)
... INFO rikuri_control::join_desk: join code withdrawn: the screen let it go
... WARN rikuri_control::join_desk: join code not armed error=this node already has an owner, so it cannot join a household
```

| # | Mutant of part 5a (`desk-mutants.sh`, against `--test join_desk --test join_route --test join_serve --test console_join`) | Result | Test that kills it |
|---|---|---|---|
| 81a | `arm`'s owner check removed | Caught | `a_claimed_node_arms_no_code_...`, `the_socket_tells_the_screen_a_claimed_node_...` |
| 81b | `serve`'s owner check removed (`if false`) | Caught | `a_claimed_node_arms_no_code_and_takes_no_join` |
| 81c | `serve`'s refusal not sent to the screen | Caught | the same (the screen's line) |
| 81d | `claimed()` always false | Caught | both new tests |
| 81e | `claimed()` always true | Caught | `join_route`'s joins (the unclaimed new node arms no code) |
| 81f | `for_node` keeps no folder | Caught | both new tests |

Part 5b, a lost or damaged node key is answered, never a stop (task 2's flagged concern 2; `key_lost.rs`, `boot.rs`, `main.rs`, `console.rs`, the greenboot required check; red `675b97f`, `90b0ed0`, `eddd3a6`; green `1874eca`, `c2808ea`, `ce00b17`, then `95dee9c`):

- **Why first:** part 5 writes the first household registry. With a registry, task 2's `node_key::ensure` refuses to make a new key (`Lost`), and a damaged key is `Unreadable`; either stopped the daemon at boot (exit 1). On an update's boot that fails greenboot's required check, which rolls the image back over a state problem no image can repair. The damaged case could already happen before any registry (task 2 left a damaged key "as it was", and the boot stopped).
- **What the node does now:** `BootError::node_key_lost()` names both cases, and `main.rs` then serves `key_lost::serve_until_whole` instead of exiting: the plain port answers every request `503`, `cache-control: no-store`, `x-rikuri-node-key: lost` and words ("This node's household key was lost or damaged, so it serves no pages: a new one is never made by itself, because your other nodes know this node by its key. At the node, press Ctrl+Alt+F2 and read its screen."); HTTPS is not served; the state folder gets `node-key-lost` for the screen; every 5 s it looks again and boots once the key is whole (`key_lost::problem`: a key that loads, or none missing that a registry needs), and the boot clears the mark. The screen (`console::initial`, `line`, `wants_join`) shows the problem first once the daemon has marked it, with what is wrong (or, if the folder cannot be read, that the key could not be checked: never taken for a whole key), and nothing typed there arms a claim code, a sign-in pass or a join. The greenboot check passes on that answer only when the files show the problem: `node-key.der` missing while `household.json` exists, or a key file not of the shape ring writes (185 bytes, its fixed head and middle); the shape is pinned to keys the daemon makes (`the_greenboot_checks_key_shape_is_the_shape_ring_writes`) and the check's copy to the daemon's constants (the image test `test_the_key_shape_is_the_daemons`). A key damaged inside the private value with its shape intact is not told by the check; the daemon still serves the answer, but greenboot fails that boot as it does today (listed under "please confirm").
- **Not decided here (owner question, asked with this handoff):** what the owner can do at the screen to recover. The common core every option needs is built; the screen offers nothing to type until the owner chooses.
- **Red:** `--test key_lost` on the stub (no problem ever found, an empty router, a wait that only stopped) → `FAILED. 0 passed; 5 failed`; the image test on the stub check → `FAILED (failures=3)` (`test_a_lost_node_key_passes_and_says_where_to_look`, `test_the_header_is_read_in_any_case`, `test_node_key_wrong_reads_the_key_and_the_registry`); `--lib console` on the stub screen → `FAILED. 34 passed; 1 failed` (`a_lost_node_key_is_the_first_thing_shown_and_nothing_typed_arms_anything`).
- **Green:** `--test key_lost` 6 passed, `--test identity` 2, `--lib console` 38; `python3 -m unittest image/tests/test_greenboot_control_plane.py` → 30 OK; clippy with `-D warnings` clean. Two screen tests were added after their green commit: `a_folder_that_cannot_be_read_is_shown_never_taken_for_a_whole_key` (in `ce00b17`: the first green swallowed a read error as "no problem", found while writing it, and fixed in the same commit) and `the_screen_shows_a_lost_key_only_once_the_daemon_has_marked_it` (`95dee9c`, written before the mutants ran, to pin the mark's gate that no test reached).
- **The real binary** (`~/.hermes/cache/scratch/t5b-run.sh`: one daemon on `127.0.0.1:18643`/`18280`, its screen run as `claim-screen`, and the image's greenboot check loaded from this tree with its paths and ports pointed at the test daemon by `t5b-greenboot.py`):

```
== 1. lost: start
plain /: HTTP/1.1 503 Service Unavailable x-rikuri-node-key: lost
body: This node's household key was lost or damaged, so it serves no pages: a new one is never made by itself, because your other nodes know this node by its key. At the node, press Ctrl+Alt+F2 and read its screen.
https /api/setup: 000
  This node's household key was lost or damaged, so it serves no pages.
  It makes no new key by itself: your other nodes know this node by
  its key. If you did not expect this, stop and report it.
  What is wrong: node-key.der is missing but household.json exists: the household knows this node by a key it no longer has, and a new one is never made by itself
rikuri-control-plane: the node key is lost or damaged and the node serves no pages; an image cannot restore it, so this boot is not failed. The node's screen (Ctrl+Alt+F2) says what happened; see journalctl -b -u rikuri-control-plane
greenboot exit: 0
== 2. the key comes back: the waiting daemon boots by itself
https /api/setup: 200
mark cleared
== 3. damaged (no registry needed)
plain /: HTTP/1.1 503 Service Unavailable x-rikuri-node-key: lost
...
  What is wrong: node-key.der does not hold a P-384 key
...
greenboot exit: 0
== 4. the greenboot check with a whole key and the daemon stopped: it fails (no lost answer to accept)
rikuri-control-plane: no answer on 127.0.0.1:18643 ([Errno 111] Connection refused): the node cannot be set up or managed; see journalctl -b -u rikuri-control-plane
greenboot exit: 1
== the daemon's log (key lines)
... ERROR rikuri_control_plane: the node key is lost or damaged: the node serves no pages and makes no new node key by itself; its screen (Ctrl+Alt+F2) says what happened wrong=node-key.der is missing but household.json exists: ...
... INFO rikuri_control::key_lost: the node key is whole again: starting
... ERROR rikuri_control_plane: the node key is lost or damaged: ... wrong=node-key.der does not hold a P-384 key
```

| # | Mutant of part 5b (`key-mutants.sh` against `--test key_lost --test identity --lib`; `greenboot-mutants.sh` against the image test) | Result | Test that kills it |
|---|---|---|---|
| 82a | `problem`: a whole key reported | Caught | `the_problem_is_named_only_when_...`; every boot test |
| 82b | `problem`: a damaged key not reported | Caught | `the_problem_is_named_...`; `the_wait_ends_...` (damaged) |
| 82c | `problem`: a lost key with a registry not reported | Caught | the same (lost) |
| 82d | `problem`: a missing key without a registry reported | Caught | `the_problem_is_named_...` (fresh folder) |
| 82e | The screen not marked | Caught | `while_the_node_key_is_lost_every_answer_says_so_...` |
| 82f | The wait never ends | Caught | `the_wait_ends_once_the_key_is_whole_again` |
| 82g | The marker header says `gone` | Caught | `while_the_node_key_is_lost_...` |
| 82h | `200` instead of `503` | Caught | the same |
| 82i | `no-store` dropped | Caught | the same |
| 82j | No listener served | Caught | the same |
| 82k | The boot: `Unreadable` not its own case | Caught | `the_boot_reports_a_lost_or_damaged_node_key_as_its_own_case` |
| 82l | The boot: `Lost` not its own case | Caught | the same |
| 82m | The boot leaves the mark | Caught | `a_boot_with_a_whole_key_clears_the_screens_mark` |
| 82n | The screen: `initial` ignores the key | Caught | `a_lost_node_key_is_the_first_thing_shown_...` |
| 82o | The screen: a line arms a code or pass with the key lost | Caught | the same |
| 82p | The screen: JOIN taken with the key lost | Caught | the same |
| 82q | The screen: the mark not looked at | Caught | `the_screen_shows_a_lost_key_only_once_the_daemon_has_marked_it` |
| 82r | The screen: an unreadable folder taken for a whole key | Caught | `a_folder_that_cannot_be_read_is_shown_...` |
| 83a | The check: a missing key never wrong | Caught | `test_node_key_wrong_reads_the_key_and_the_registry` |
| 83b | The check: a missing key always wrong | Caught | the same |
| 83c | The check: the length not checked | Caught | the same (one byte short, one byte long) |
| 83d | The check: the head not checked | Caught | the same |
| 83e | The check: the middle not checked | Caught | the same |
| 83f | The check: the identity's header accepted for a lost key | Caught | `test_each_answer_counts_only_for_its_own_problem` |
| 83g | The check: the key branch without the files' check | Caught | `test_the_answer_with_a_whole_key_on_disk_fails` |
| 83h | The check: passes without saying why | Caught | `test_a_lost_node_key_passes_and_says_where_to_look` |

The Rust mutants of parts 5a and 5b were run twice: first with `mutate.sh` as it is (which counts a mutant that does not compile as caught), then again with every test command wrapped in `~/.hermes/cache/scratch/strict.sh`, which reports a mutant as caught only when the output holds `test result: FAILED` and as survived when it did not compile. Both runs: every one caught (logs `desk-mutants-strict.log`, `key-mutants-strict.log` in scratch).

- **Local full gate, fourth run** (at `2053a88`, parts 5a and 5b in, `RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh` on this server): `full-gate: all 11 steps passed`, exit 0; Playwright `723 passed (3.2m)`; the Rust test step's binaries all `ok` (among them `key_lost` 6, `join_desk` 14, `identity` 2); the image tests (the greenboot check's 30) in step 3; the advisory-audit warning is the no-token case. The commit after it adds only the record's draft spec of part 5c and this line. CI's `Full gate (Ubuntu)` remains the reference run.

Part 5c, first piece: the transfer's sealed channel (`join_transfer.rs`, spec §0c item 1; red `468b047`, green `6d60481`, known answer `719234c`):

- **What it is:** `Channel::new(&session_key, Role)` derives one AES-256-GCM key per direction by HKDF-SHA-384 over the join's session key (salt `rikuri-join-transfer-v1`, info `host` or `joiner`); `seal(kind, plain)` uses the message number as the nonce (four zero bytes, then the number big-endian) and the kind as additional data; `open(kind, sealed)` expects the next number, so a message opens once, in order, only in the direction it was sent, only as its kind and only under its own join; a failed open uses up nothing; both are capped at 64 KiB sealed; at the counter's end both refuse. Nothing uses it yet: the transfer's messages (spec items 2 to 7) come next, so no behaviour of the node changed.
- **Red** (`468b047`, a stub that sent in the clear): `safe-run.sh cargo test --locked -p rikuri-control --test join_transfer` → `FAILED. 2 passed; 7 failed` (the two that passed: the honest round trip, which a clear channel also passes, and the error texts).
- **Green** (`6d60481`): `--test join_transfer` 9 passed; the module's unit tests (the counters' end, set directly since 2^64 messages cannot be sent; the nonce's layout) pass; clippy with `-D warnings` clean. `SessionKey::from_test_bytes` is `#[cfg(test)]` and crate-private, for those unit tests only.
- **Known answer** (`719234c`, a test added after green, with its reason): every other test runs the same code on both sides, so a change to the labels, the salt, the nonce or the additional data would pass them all while breaking the wire between two versions. `a_known_key_seals_a_known_message_to_known_bytes` pins three sealed messages for the key `[5; 32]`; the values were computed independently of ring by `~/.hermes/cache/scratch/kat-transfer.py` (Python's `cryptography` AES-GCM, and HKDF written from RFC 5869 with `hmac`/`hashlib`), whose output was:

```
KAT_HOST 9a53a6eb72eea17d73eb38f7273e0162b6879d
KAT_HOST_2 9aaa08897eddd7c97157e523438df80153fa31
KAT_JOINER 0a804df799088d1bcb3c9fc7bb75c61e9ca8b5
```

| # | Mutant of part 5c's channel (`transfer-mutants.sh`, strict: caught only on a failing test) | Result | Test that kills it |
|---|---|---|---|
| 84a | The joiner sends with the host's key | Caught | `both_sides_talk_both_ways_in_order`; the known answer |
| 84b | The host opens with its own key | Caught | `both_sides_talk_...`; `a_message_sent_back_to_its_sender_does_not_open` |
| 84c | Both directions under one key | Caught | `a_message_sent_back_...`; the known answer |
| 84d | Another salt | Caught | the known answer (only it) |
| 84e | The seal's cap off by one | Caught | `the_size_is_capped_both_ways` |
| 84f | The seal's cap without the tag | Caught | the same |
| 84g | The open's cap off by one | Caught | the same |
| 84h | The open's cap removed | Caught | the same (`Opened` instead of `TooLarge`) |
| 84i | The send counter not advanced | Caught | `both_sides_talk_...`; the known answer |
| 84j | The receive counter not advanced | Caught | `a_message_opens_once_and_in_order` |
| 84k | A failed open advances the counter | Caught | `a_changed_or_cut_message_does_not_open` |
| 84l | The kind not sealed | Caught | `a_message_opens_only_as_its_kind`; the known answer |
| 84m | The nonce in the first eight bytes | Caught | the nonce test; the known answer |
| 84n | The nonce little-endian | Caught | the same |
| 84o | The seal's end not checked | Caught | `a_channel_at_its_counters_end_seals_and_opens_nothing` |
| 84p | The open's end not checked | Caught | the same |

A first run of this table filtered the tests with `--lib join_transfer`, which cargo applied to the integration binary as well (its tests are named `tests::...`), so only the unit tests ran and five mutants survived; that run is not evidence. The table above is the second run, with the integration tests unfiltered. The same mistake was checked for in parts 5a and 5b: their commands carried no name filter.

Part 5b's recovery: `LEAVE` at the screen and a damaged key made again with no household (the owner's answers of 2026-12-12 in the conductor's state, "Open owner questions (asked 2026-12-12, after part 5b)" above; `key_lost.rs`, `node_key.rs`, `boot.rs`, `console.rs`, `main.rs`, the greenboot check; red `b678da6`, green `95cf6a2`, then `4119acb` and `874e3e0` after hand mutants):

- **What the node does now:** on the lost-key screen, `LEAVE` (any case, spaces aside) is the one word that does anything; any other line keeps the screen as it was. `key_lost::leave` is refused while the key is whole (the daemon has not marked it, or it loads); otherwise, holding `leave.lock`, it writes `leaving-household`, removes every other file of the state folder in name order but the `.lock` files, and removes `leaving-household` last. The screen shows that the node left, and until the daemon has written a new `node.json` no line arms a code or opens a join (`console::after_left`: a claim file written before the daemon's first start would make that start not a first one). The waiting daemon sees the folder forgotten (no key, no node record), logs at WARN that the node left its household, and boots as a new node: a new CA, a new node key, a new instance, no owner, a claim code armed. A leave cut short (power cut) leaves `leaving-household`: `key_lost::problem` then says so ("type LEAVE again, or restart the node"), the daemon keeps serving the lost answer, and the next boot finishes the leave first and logs it. A file that cannot be removed stops the leave with its path on the screen ("could not leave its household ... type LEAVE"), the mark stays, and nothing boots over the half-left folder. **2a:** where no `household.json` exists, `node_key::ensure` replaces a damaged key and logs a WARN naming the new key's fingerprint; `key_lost::problem` and greenboot's `node_key_wrong` count a damaged key only beside a registry. With a registry, a damaged key is still refused and kept as it was.
- **Accepted details (builder's, no change to funds, data or authority beyond the owner's answer):** the `.lock` files stay (removing one another process holds would let a second holder in); removal in name order (so a failure stops at the same file every time); the leave is logged by the daemon, not by the screen, which has no log. `node-uuid.json`, `sessions.json`, the heartbeat and the claim state are forgotten with the rest, as "a new unclaimed node" needs.
- **Red** (`b678da6`, stubs: `leave` forgot nothing, `finish_leave` finished nothing, the screen ignored LEAVE, `ensure` and the check unchanged): `safe-run.sh cargo test --locked -p rikuri-control --test key_lost` → `FAILED. 6 passed; 6 failed`; `--lib` → `FAILED. 372 passed; 5 failed` (the four LEAVE screen tests and `with_no_registry_a_damaged_key_is_replaced_and_the_log_says_so`); `python3 -m unittest image/tests/test_greenboot_control_plane.py` → `FAILED (failures=1)`. `leave_does_nothing_unless_the_node_key_is_lost` passed on the stub, as a guard test does.
- **Tests changed, with their reason:** `a_damaged_or_other_curve_key_is_refused_and_never_replaced` became `with_a_registry_...` (the no-registry half is now the opposite rule, 2a, tested by its own new test); `the_lost_key_screen_says_what_happened_and_offers_nothing` became `..._offers_leave_only` (1a: the screen now offers LEAVE; every old assertion kept); `damaged_folder()` in `tests/key_lost.rs` now writes a registry (with none, 2a boots); the greenboot test's damaged-key loop now asks for "not wrong" without a registry and "wrong" with one (2a). `the_waiting_daemon_starts_over_once_the_screen_has_left` first asserted `Whole` and asserts `Left` since `874e3e0`, which added that variant.
- **Green:** `--test key_lost` 15 passed, `--lib` 378 passed, the image test 30 OK; `cargo test --workspace --locked` inside `safe-run.sh`: every binary `ok`; clippy `--workspace --all-targets -D warnings` clean; `cargo fmt --all` clean.
- **The real binary** (`~/.hermes/cache/scratch/t5r-run.sh`, at `874e3e0`: one daemon on `127.0.0.1:18743`/`18380`, its screen run as `claim-screen`, the image's greenboot check loaded from this tree by `t5r-greenboot.py`; instance ids cut to 16 digits, the doubled screen lines are the two renders before and after Enter):

```
== 0. first start; the owner claims it (code from its screen, POST /api/claim)
claim: HTTP 201
CA de92e634a9af6c17  node key 3f0c7c8b0ee98973  node.json "instance_id": "5ca54fd8ce7bb91a..."
files: ca.crt.der ca.key.der clock-floor heartbeat join.sock node-key.der node-uuid.json node.json owner.json server.crt.der server.json server.key.der sessions.json
== 1. it is in a household (a registry) and its node key is damaged: start
plain /: HTTP/1.1 503 Service Unavailable x-rikuri-node-key: lost
  This node's household key was lost or damaged, so it serves no pages.
  What is wrong: node-key.der does not hold a P-384 key
  To make it a new node instead, type LEAVE and press Enter. It then
  forgets your household, its certificate and the owner's password, and
  starts over with no owner; its Bitcoin data is kept. Then add it again
  with "Add a node" on another node of your household.
== 2. LEAVE at the screen; Enter at once; Enter again after the daemon started over
screen 0: This node's household key was lost or damaged, so it serves no pages.
screen 1: This node left its household. It starts again as a new node within a | few seconds, with no owner and a new certificate. To add it back, | type JOIN on this screen, then choose "Add a node" on a node of your
screen 2: (the same: Enter at once, before the daemon started over)
screen 3: Press Enter to show a claim code. Whoever types it on the setup page | Already have a Rikuri household? To add this node to it, type JOIN
after: CA 7fc8e5498c47c35c  node key bb31abd83c82d68c  node.json "instance_id": "b99bf8986383eeee..."
files: ca.crt.der ca.key.der claim.json clock-floor heartbeat join.sock node-key.der node.json server.crt.der server.json server.key.der
{"claimed":false,"claim":"armed","ca_fingerprint_sha256":"7F:C8:E5:49:...","names":["localhost","rikuri01.local","srv2208811.local"]} (HTTP 200)
plain /: HTTP 200
greenboot exit: 0
== 3. (2a) a damaged key with no household: the start makes a new one and says so
CA kept: yes  node.json kept: yes  node key 87e4a8afcc7f438c
{"claimed":false,"claim":"armed","ca_fingerprint_sha256":"7F:C8:E5:49:...",...} (HTTP 200)
== 4. a leave cut short (the mark and one file gone, as after a power cut): the next start finishes it
files: ca.crt.der claim.json clock-floor heartbeat household.json join.sock leaving-household node-key.der node.json server.crt.der server.json server.key.der
after: CA 2f10347580b64263  node.json "instance_id": "21da77b76d22414d..."
files: ca.crt.der ca.key.der claim.json clock-floor heartbeat join.sock node-key.der node.json server.crt.der server.json server.key.der
{"claimed":false,"claim":"armed","ca_fingerprint_sha256":"2F:10:34:75:...",...} (HTTP 200)
== the daemon's log (key lines)
ERROR rikuri_control_plane: the node key is lost or damaged: ... wrong=node-key.der does not hold a P-384 key
WARN rikuri_control::key_lost: this node left its household at its screen (LEAVE): it starts over as a new node, with no owner and a new certificate
INFO rikuri_control::node_key: the node key was made node_key_sha256=34dcc5dc...
INFO rikuri_control_plane: node identity: ... instance=b99bf8986383eeee... ca_fingerprint_sha256=7F:C8:E5:49:...
WARN rikuri_control::node_key: node-key.der was damaged and no household knows this node by its key: a new node key was made node_key_sha256=7cb50c00...
WARN rikuri_control::key_lost: a leave of the household cut short was finished: this node starts over as a new node
INFO rikuri_control_plane: node identity: ... instance=21da77b76d22414d... ca_fingerprint_sha256=2F:10:34:75:...
```

| # | Mutant of part 5b's recovery (strict: caught only on a failing test; `leave-mutants.sh` and its follow-ups against `--test key_lost --lib`, no name filter; `leave-greenboot-mutants.sh` against the image test) | Result | Test that kills it |
|---|---|---|---|
| 85a | `leave`: the whole-key refusal removed | Caught | `leave_is_refused_while_the_node_key_is_whole`; `leave_does_nothing_unless_...` |
| 85b | `leave`: the mark not written | Survived at first | Killed by `a_leave_that_fails_leaves_the_node_waiting`, strengthened in `4119acb` (the mark must stay) |
| 85c | `forget`: the `.lock` files removed too | Survived at first | Killed by `a_leave_keeps_the_lock_files` (`4119acb`) |
| 85d | `forget`: the mark removed with the other files | Survived at first | Killed by the strengthened failure test (a file named after the mark; removal now in name order, `4119acb`) |
| 85e | `forget`: a failed removal ignored | Caught | `a_leave_that_fails_...` (both binaries) |
| 85f | `forget`: the mark left | Caught | `leave_forgets_everything_...` |
| 85g | `finish_leave`: never finishes | Caught | `a_leave_cut_short_is_seen_and_the_next_boot_finishes_it` |
| 85h | `finish_leave`: finishes with no leave begun | Caught | every boot test |
| 85i | The boot: a cut-short leave not finished | Caught | `a_leave_cut_short_...` |
| 85j | `problem`: a cut-short leave not seen | Caught | the same |
| 85k | `problem`: a damaged key with no registry still a problem | Caught | `a_damaged_key_with_no_registry_is_no_problem_...` |
| 85l | `problem`: a lost key never a problem | Caught | `the_problem_is_named_...` |
| 85m | `forget`: not in name order | Caught | `a_failed_leave_stops_at_the_first_file_in_name_order` (added in `4119acb`) |
| 85n | The wait: a leave never told apart | Caught | `the_waiting_daemon_starts_over_once_the_screen_has_left` |
| 85o | The wait: a key put back taken for a leave | Caught | `the_wait_ends_once_the_key_is_whole_again` |
| 85p | The wait: the node record not looked at | Survived at first | Killed by `a_registry_taken_away_is_not_taken_for_a_leave` (in `874e3e0`) |
| 86a | `ensure`: a damaged key with a registry said lost | Caught | `with_a_registry_a_damaged_..._never_replaced` |
| 86b | `ensure`: a damaged key never replaced (the old rule) | Caught | `with_no_registry_a_damaged_key_is_replaced_...`; the integration test |
| 86c | `ensure`: the replacement logged at INFO | Caught | the same (reads the log line) |
| 86d | `ensure`: a damaged key with a registry replaced | Caught | `with_a_registry_...` |
| 87a | The screen: any line leaves | Caught | `a_lost_node_key_is_the_first_thing_shown_and_nothing_typed_arms_anything` |
| 87b | The screen: LEAVE never leaves | Caught | `leave_at_the_lost_key_screen_...` |
| 87c | The screen: LEAVE untrimmed | Caught | the same (`"  Leave \n"`) |
| 87d | The screen: a failed leave shown as left | Caught | `a_leave_that_fails_is_shown_and_can_be_typed_again` |
| 87e | `after_left`: the new screen at once | Caught | `after_leave_nothing_typed_arms_a_code_until_...` |
| 87f | `after_left`: never the new screen | Caught | the same |
| 87g | The screen: the LEAVE offer not shown | Caught | `the_lost_key_screen_..._offers_leave_only` |
| 88a | The check: a damaged key wrong without a registry | Caught | `test_node_key_wrong_reads_the_key_and_the_registry` |
| 88b | The check: the shape not looked at | Caught | the same |
| 88c | The check: a damaged key never wrong | Caught | the same |

`after_left` and its test (`after_leave_nothing_typed_arms_a_code_until_the_daemon_has_started_over`) were written in the green commit, not before it: the race (Enter on the "left" screen arming a claim code before the daemon's first start, which would then find its identity lost) was found while writing the "left" screen's text. Mutants 87e and 87f are its red evidence.

- **Local full gate, fifth run** (at `fbb8eca`, part 5b's recovery in, `RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh` on this server): `full-gate: all 11 steps passed`, exit 0; Playwright `723 passed (2.9m)`; the Rust test step's binaries all `ok` (among them `key_lost` 15, the library 378); the image tests in step 3; the advisory-audit warning is the no-token case. Log `~/.hermes/cache/scratch/t3-gate5.log`. CI's `Full gate (Ubuntu)` remains the reference run. The commits after it add part 5c's hello (below) and record lines.

Part 5c, second piece: the new node's `Hello` and the host's admission (`join_hello.rs`, spec §0c items 2 and 3's checks; red `5a4ca55`, green `ad0e1a4`):

- **What it is:** `seal_hello` (the new node) seals `{uuid, key}` as kind `hello` (its `node-uuid.json` id and its node key's point in standard base64); `open_hello` (the host) opens it on the channel and refuses, with words, JSON that is not exactly that shape, an id that is not a version-4 UUID, a key that is not standard base64 or not a P-384 point (`household::is_p384_point`, now `pub(crate)`). `admit(members, joiner)` refuses an id already listed (`this node is already in your household, as <name>`) or a key already listed, removed members included, and otherwise gives the lowest `rikuri01`..`rikuri99` no member has in any case (a removed member keeps its name until task 6 takes its entry out); with all 99 taken, `NoName` with words. Nothing calls it yet and nothing writes the registry: no behaviour of the node changed.
- **Builder's choice, listed in the PR under "please confirm":** the draft spec (item 3) said "already in its registry (not removed)"; a removed member's id is refused too, because `household::check` refuses an id listed twice, and a node that left gets a new id and key from `LEAVE`. Keys are compared as their base64 strings, which equals comparing keys only because base64ct reads one spelling per key; `a_key_has_one_base64_spelling` pins that.
- **Red** (`5a4ca55`: `open_hello` refused everything, `admit` always gave `rikuri01`): `safe-run.sh cargo test --locked -p rikuri-control --test join_hello` → `FAILED. 0 passed; 6 failed`.
- **Green** (`ad0e1a4`): `--test join_hello` 7 passed (the seventh, `a_key_has_one_base64_spelling`, and the upper-case name case were added in the green commit, as the comparisons were settled); clippy with `-D warnings` clean.

| # | Mutant of part 5c's hello (`hello-mutants.sh`, strict, `--test join_hello` unfiltered) | Result | Test that kills it |
|---|---|---|---|
| 89a | `open_hello` opens another kind | Caught | `the_hello_opens_on_the_host_as_the_new_node_sent_it` |
| 89b | The UUID not checked | Caught | `a_hello_that_is_not_one_is_refused_with_words` |
| 89c | The key's curve not checked | Caught | the same |
| 89d | `seal_hello` seals another kind | Caught | `the_hello_opens_...` |
| 89e | The key sealed in unpadded base64 | Caught | the same |
| 89f | An id already listed admitted | Caught | `a_node_or_key_already_listed_is_not_admitted` |
| 89g | A key already listed admitted | Caught | the same |
| 89h | Names in another case not the same | Caught | `the_lowest_name_no_member_has_is_given` |
| 89i | A used name given | Caught | the same; `with_every_name_taken_none_is_given` |
| 89j | Always the first name | Caught | the same |
| 89k | The member's name not said (id) | Caught | `a_node_or_key_already_listed_...` |
| 89l | The member's name not said (key) | Caught | the same |

Part 5c, third piece: the registry's format 2 and the host's write (`household.rs`, spec §0c items 3's write and 6's mark; red `9b48fa2`, green `717c865`):

- **What it is:** `Member` gains `pending` and the format becomes version 2. Format 1 is refused with words (`household.json: version 1 is not 2`), never upgraded: no code ever wrote a registry (the first write is this piece's), so no node holds one. A pending member is no peer (`NotAPeer::Pending`; `message.rs` refuses its messages as `PendingSender`, "the sender has not finished joining this household"), and a registry listing this node itself as pending is refused. `add_pending(dir, me, my_key, my_name, joiner)` takes `household.lock`, reads and checks the registry (a broken or inconsistent one ends the join with its words and is left as it was), or, when there is none, starts it with this node as member 1 under its current name; drops a pending entry of the same node id (a join that never got to `Installed`, spec §0c item 6: "a later join of the same node replaces it"); admits with `join_hello::admit` (id, key, the lowest free name); gives join number one past the highest (removed members included); checks the result again (so the 64-node limit holds) and writes it. It returns the name, the join number and the copy the new node will receive. `mark_joined` (on `Installed`) turns exactly one pending member into a joined one; no registry, an unknown id, a joined member or this node is `not waiting to join`, and the file is left as it was. Nothing calls either yet: no behaviour of the node changed.
- **Builder's choice (spec §0c left it open), listed in the PR under "please confirm":** the registry sent to the new node lists it as **joined**, while the host's own copy keeps it **pending** until `Installed`. Reason: the new node's own `household::check` refuses a registry that lists itself as pending, and once it has installed the household it is a member; the host, which cannot know whether the install finished until `Installed` arrives, does not accept the new node's messages until then. After `Installed` the two copies are byte-for-byte the same registry (`installed_marks_the_pending_member_joined_once` asserts it). Undoing it: send the host's copy unchanged and let the new node's check accept itself pending.
- **Red** (`9b48fa2`: `VERSION` still 1, no pending check, `add_pending`/`mark_joined` refusing everything): `safe-run.sh cargo test --locked -p rikuri-control --lib household::` → `FAILED. 5 passed; 11 failed`; `--lib message::` → `FAILED. 15 passed; 1 failed` (`the_sender_must_be_a_registered_peer_that_is_not_removed`). Clippy `--all-targets -D warnings` clean on the red commit.
- **Green** (`717c865`): `safe-run.sh cargo test --locked -p rikuri-control --lib` → `ok. 387 passed; 0 failed`; clippy `--all-targets -D warnings` clean; `cargo fmt` applied.

| # | Mutant of part 5c's registry write (`registry-mutants.sh`, strict, `--lib household::` / `--lib message::`) | Result | Test that kills it |
|---|---|---|---|
| 90a | Format 1 still read | Caught | `each_inconsistency_is_refused_and_named` |
| 90b | A pending peer is a peer | Caught | `a_pending_node_is_no_peer` |
| 90c | This node pending accepted | Caught | `each_inconsistency_...` |
| 90d | No lock around the write | Caught | `two_joins_at_once_get_two_names_and_two_join_numbers` |
| 90e | An existing registry not checked first | Survived, then Caught | `each_check_around_the_write_refuses_and_leaves_the_file_as_it_was` (added after) |
| 90f | The host first written pending | Caught | `a_host_with_no_registry_writes_itself_first_...` |
| 90g | The host first written as number 0 | Caught | the same |
| 90h | The host's name not used | Caught | the same |
| 90i | A pending entry of the same node not replaced | Caught | `a_later_join_of_a_pending_node_replaces_its_entry` |
| 90j | A joined entry of the same node replaced too | Caught | the same |
| 90k | Every pending entry dropped | Caught | `two_joins_at_once_...` |
| 90l | Join number two past the highest | Caught | `a_host_with_a_registry_gives_...` |
| 90m | Join number past the lowest | Caught | the same |
| 90n | The new node written joined | Caught | `a_host_with_no_registry_...` |
| 90o | The result not checked before the write | Survived, then Caught | `each_check_around_the_write_...` (a 65th node) |
| 90p | The new node's copy left pending | Caught | `a_host_with_no_registry_...` |
| 90q | `mark_joined` with no registry is fine | Caught | `installed_marks_the_pending_member_joined_once` |
| 90r | `mark_joined` does not check first | Survived, then Caught | `each_check_around_the_write_...` |
| 90s | A joined member marked again | Caught | `installed_marks_...` |
| 90t | The mark not written | Caught | the same |
| 90u | The mark leaves it pending | Caught | the same |
| 90v | A pending sender's message called removed | Caught | `the_sender_must_be_a_registered_peer_that_is_not_removed` |

Test code changed after the green commit, with its reason: `each_check_around_the_write_refuses_and_leaves_the_file_as_it_was` was added because 90e, 90o and 90r survived (each check around the write refuses a registry the other lets through: the same node listed twice as pending, which the write would drop and so repair silently; a 65th node; a mark in a registry listing this node under another key). Re-run (`registry-mutants2.sh`): all three Caught; `--lib household::` → `ok. 17 passed`. No existing assertion was changed.

Part 5c, fourth piece: the `Household` and `Installed` messages and the new node's checks before it writes (`join_household.rs`, `tls::household_ca_problem`; spec §0c items 4, 5's checks and 6's message; red `cf7d549`, green `56cc87d`):

- **What it is:** `seal_household`/`open_household` carry the household CA's certificate and PKCS#8 key (standard base64), `owner.json`'s two fields (the argon2id hash and its time; never the password), the registry as the new node receives it, and the name given, sealed as kind `household` on the transfer channel; JSON with `deny_unknown_fields` at every level, refused with words when it is not that shape, a field is not standard base64 or the name is not a node name. `Household`'s `Debug` withholds the CA key and the hash. `seal_installed`/`open_installed` carry exactly `{}` as kind `installed`. `check_household(dir, me, my_key, household)` (the new node, before any write) refuses, writing nothing, when the node has an owner now (part 5a looked at again), when `tls::household_ca_problem` finds the CA key not P-384, not the certificate's key (its public point not in the certificate) or the certificate without critical name constraints (a CA made before 2026-12-11, T28), when the registry does not pass `household::check` as this node with its own key (so a registry still listing it as pending is refused), when the name is not the registry's name for it, and when the hash is not in argon2id's form. Nothing calls these yet and nothing writes: no behaviour of the node changed.
- **Not checked, and why:** the CA's validity dates (the host's own CA, which every device of the household already trusts; webpki does not check an anchor's dates either), and the hash beyond its form (it is checked at every sign-in, and a broken one fails closed: nobody signs in).
- **Red** (`cf7d549`: every function refusing with "not built yet"): `safe-run.sh cargo test --locked -p rikuri-control --test join_household` → `FAILED. 0 passed; 9 failed`, each an assertion; clippy `--all-targets -D warnings` clean.
- **Green** (`56cc87d`): `--test join_household` → `ok. 9 passed`; clippy clean.

| # | Mutant of part 5c's messages and checks (`household-msg-mutants.sh`, strict, `--test join_household` unfiltered) | Result | Test that kills it |
|---|---|---|---|
| 91a | `seal_household` seals another kind | Caught | `the_household_opens_on_the_new_node_as_the_host_sent_it` |
| 91b | `open_household` opens another kind | Caught | the same |
| 91c | The certificate sent as the key | Caught | the same |
| 91d | `set_unix` dropped on opening | Caught | the same |
| 91e | `Debug` shows the hash | Caught | the same |
| 91f | `Installed` sealed as another kind | Caught | `installed_opens_on_the_host_once_and_only_as_itself` |
| 91g | `Installed`'s content not checked | Caught | the same |
| 91h | An owner not looked at | Caught | `a_node_that_now_has_an_owner_takes_no_household` |
| 91i | The CA not looked at | Caught | `a_ca_that_is_not_a_household_ca_is_refused` |
| 91k | The name not compared | Caught | `a_name_that_is_not_the_registrys_is_refused` |
| 91l | Any argon2 variant taken | Caught | `a_password_hash_that_is_not_argon2id_is_refused` |
| 91m | Any CA key algorithm taken | Caught | `a_ca_that_is_not_a_household_ca_is_refused` |
| 91n | The key and certificate not matched | Caught | the same |
| 91o | The name constraints not looked at | Caught | the same |

No 91j: a mutant that skips `household::check` cannot compile (the registry it returns exists only through it); its refusals are tested in `a_registry_this_node_does_not_pass_is_refused`.

Part 5c, fifth piece: the new node's install and the start that forgets an install cut short (`join_household::install`/`finish_join`, `boot.rs`, `key_lost::forget` now shared; spec §0c item 5's writes; red `6ba48d3`, green `ad11bbc`):

- **What it is:** `install(dir, me, my_key, household)` takes `install.lock`, runs `check_household` (a refusal writes nothing), then writes the mark `joining-household` first, removes `server.json`, `server.crt.der` and `server.key.der` (the server certificate the old CA signed must never be served under the new one), writes the household CA's key and then its certificate, writes `owner.json`, removes `claim.json`, writes `household.json` last, and removes the mark. A failure part way is `TransferError::Install` ("this node could not install the household: ...") and leaves the mark. The node's start (`boot_with_clock`, right after a leave cut short is finished) calls `finish_join`: with the mark there, it forgets the state folder the way `LEAVE` does (every file but the `.lock` files, the mark last; `key_lost::forget` now takes the mark to keep for last) and logs a warning, so the node starts over as a new unclaimed node with its own new CA, holding neither the household CA key nor the owner's hash. The node's id and key are kept by a whole install (the registry pins them). Nothing calls `install` yet: no behaviour of a running node changed; the start's `finish_join` finds no mark on any node today.
- **Builder's choice, listed in the PR under "please confirm":** an install cut short is forgotten whole at the next start, rather than resumed or rolled back to the node's old CA (which the install had already replaced). Reasons: the mark makes the cut visible whatever file it stopped at; forgetting is the tested `LEAVE` path; a half-joined node then holds no household secret; and no device ever trusted the new node's own CA (the owner joins from an already-trusted node), so nothing is lost. Cost: the node gets a new id and key, so the host's pending entry for it stays (a pending entry is no peer, but it keeps its name taken) until "Remove a lost node" (task 6); the owner adds the node again with "Add a node", and it gets the next free name. Undoing it: keep `node-uuid.json` and `node-key.der` in `finish_join` (then a re-join replaces the pending entry), which needs the first-start rule (`boot::FIRST_FILES`) to admit `node-uuid.json`.
- **Red** (`6ba48d3`: `install` refusing, `finish_join` never finishing): `safe-run.sh cargo test --locked -p rikuri-control --test join_install` → `FAILED. 0 passed; 4 failed`, each an assertion; clippy clean.
- **Green** (`ad11bbc`): `--test join_install` → `ok. 4 passed` (the honest install, then a real start that serves the household CA with no CA of its own and no claim code; a refused install writing nothing; a cut at each of the nine steps, each forgotten by a real start that makes a new CA and arms a claim code; `finish_join` keeping only the locks); `--test key_lost` 15 passed and `--test join_household` 9 passed; the whole workspace `safe-run.sh cargo test --workspace --locked` → every binary `ok`, exit 0 (library 388); clippy clean.

| # | Mutant of part 5c's install (`install-mutants.sh`, `install-mutants2.sh`; strict, `--test join_install` / `--test key_lost` unfiltered) | Result | Test that kills it |
|---|---|---|---|
| 92c | The mark not written | Caught | `an_install_cut_after_any_write_is_forgotten_by_the_next_start` |
| 92d | Only `server.json` removed | Caught | `an_honest_install_writes_the_household_and_the_next_start_serves_its_ca` |
| 92e | The CA key not written | Caught | the same |
| 92e2 | The CA certificate not written | Caught (re-run with the formatted text; the first run's pattern was missing, no run) | the same |
| 92f | `owner.json` not written | Caught | the same |
| 92g | `claim.json` kept | Caught | the same |
| 92h | The registry not written | Caught | the same |
| 92i | The mark kept | Caught | the same |
| 92j | An install failure called a refusal | Caught | `an_install_cut_...` |
| 92k | `finish_join` removes the mark only | Caught | the same |
| 92l | `finish_join` never finishes | Caught | the same; `finish_join_forgets_every_file_but_the_locks_and_the_mark_last` |
| 92l2 | `finish_join` always forgets | Caught | `finish_join_forgets_...` (nothing to finish: kept) |
| 92m | The start does not call `finish_join` | Caught | `an_install_cut_...` |
| 92n | `forget` does not keep the join mark for last | Survived, then Caught | `a_forget_that_stops_part_way_keeps_the_mark` (added after) |
| 92n2 | `forget` does not keep the leave mark for last | Caught | `key_lost`'s tests |
| 92o | `forget` never removes the join mark | Caught | `finish_join_forgets_...` |

Not mutated: the two `install.lock` takes (no test drives two installs at once; the join desk already allows one join at a time, and the start that finishes a cut install runs before the daemon serves). Test code changed after the green commit, with its reason: `a_forget_that_stops_part_way_keeps_the_mark` was added because 92n survived (the order of the mark's removal is visible only when forgetting stops part way); `--test join_install` → `ok. 5 passed`. No existing assertion was changed.

- **Local full gate, sixth run** (at `a6eb6d3`, parts 5c's third to fifth pieces in, `RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh` on this server): `full-gate: all 11 steps passed`, exit 0; Playwright `723 passed (2.8m)`; the library `388 passed`; the advisory-audit warning is the no-token case. Log `~/.hermes/cache/scratch/t3-gate6.log`. CI's `Full gate (Ubuntu)` remains the reference run.

Part 5c, sixth piece: the transfer drivers over one connection (`join_household::host_transfer`/`joiner_transfer`; spec §0c items 2 to 6; red `e470a1b`, green `a42590a`):

- **What it is:** after the join's session key, each side makes its transfer channel and the two exchange sealed messages, each sent as a 4-byte big-endian length and the message, read within the join's step timeout (10 s), a length over 64 KiB refused before anything more is read. The host reads the new node's `Hello`; refuses to go on (`CannotHost`, words) unless it has an owner and a whole household CA (`tls::household_ca_problem` on its own CA), so nothing is written on a node that cannot host; then `add_pending`, the `Household` (its own CA, its `owner.json`, the registry copy and the name), and on `Installed` `mark_joined`; it returns the new node's name. The new node sends its `Hello`, reads the `Household`, runs `install` (the checks, then the writes under the mark) and sends `Installed`; it returns its name. A closed connection is `Closed`, a silent one `Timeout`. Nothing in the daemon calls them yet (serve.rs still ends a proven join with its "does not receive a household" warning): no behaviour of a running node changed.
- **Known case, for the wiring piece:** if the host fails between the new node's `Installed` and its own `mark_joined` (or the connection drops after `Installed` is sent), the new node is joined while the host keeps it pending; the host's page must then say so rather than "added", and the owner's remedy is task 6. Recorded here so the page's words are written for it.
- **Red** (`e470a1b`: both drivers refusing): `safe-run.sh cargo test --locked -p rikuri-control --test join_move` → `FAILED. 0 passed; 5 failed` (four on assertions; the never-`Installed` test's stand-in new node panics reading a `Household` the refusing host never sent).
- **Green** (`a42590a`): `--test join_move` → `ok. 5 passed`; `--test join_install` 5 and `--test join_household` 9 passed; clippy clean.

| # | Mutant of part 5c's transfer drivers (`move-mutants.sh`, `move-mutants2.sh`; strict, `--test join_move` unfiltered) | Result | Test that kills it |
|---|---|---|---|
| 93a | The frame cap not checked | Caught | `a_frame_longer_than_the_cap_is_refused_unread` |
| 93b | A closed connection not called closed | Caught | `a_host_without_an_owner_sends_nothing_and_writes_nothing` and others |
| 93c | The host's owner not looked at | Caught | the same |
| 93d | The host's own CA not checked | Survived, then Caught | `a_host_without_a_household_ca_sends_nothing_and_writes_nothing` (added after) |
| 93e | The host never marks the node joined | Caught | `an_honest_transfer_adds_the_node_on_both_sides` |
| 93f | The host marks it without `Installed` | Caught | `a_new_node_that_never_says_installed_stays_pending_on_the_host` |
| 93g | The new node never says `Installed` | Caught | `an_honest_transfer_...` |
| 93h | The new node does not install | Caught | the same |
| 93i | The host sends its own name as the new node's | Caught | the same |

Test code changed after the green commit, with its reason: `a_host_without_a_household_ca_sends_nothing_and_writes_nothing` was added because 93d survived; `--test join_move` → `ok. 6 passed`. No existing assertion was changed.

Part 5c (a), first piece: the new node's desk receives and installs the household on the join connection (red `c17e468`, green `313c0d9`, test added `2e4e1da`):

- **What it is:** `JoinDesk::serve_and_join` (called by `serve.rs`'s join connection in place of `serve`): after the host proved the code it reads the node's id (`node_id::ensure`, made here if the node never had one) and its node key's public point from disk (runtime truth, not a copy held at start), runs `join_household::joiner_transfer` on the same TLS stream, and tells the screen `joined <name>` or `refused <why>`. The join stays busy (a second host is refused) until the transfer ends: the busy guard now holds the armed code and is handed back with the session key. An install cut part way (`TransferError::Install`) is forgotten at once with `finish_join`; if that also fails, the screen gets both errors and the next start finishes it. A desk without a state folder (the protocol tests' `JoinDesk::new`) refuses (`DeskError::NoState`). The screen shows "This node installed the household; its name there is <name>." `serve.rs`'s "does not receive a household" warning is gone.
- **Not yet (still part 5c (a)):** the daemon keeps serving its old certificate from memory until it starts again (the in-process re-boot under the household CA is the next piece), and the node's hostname is not changed to the household name yet; the screen's words say only what is true now (installed, its name in the household), not that it serves under that name.
- **Red** (`c17e468`, `Screen::Joined` added, never sent): `safe-run.sh cargo test --locked -p rikuri-control --test join_serve` → `FAILED. 6 passed; 2 failed` (`the_new_node_receives_...` panicked at the node's id, which nothing had made; `a_refused_transfer_...`: "expected a refusal on the screen, got None").
- **Green** (`313c0d9`): `--lib` `388 passed`, `--test join_serve` 8, `join_desk` 14, `join_move` 6, `console_join` 2, `join_install` 5 passed; `cargo clippy --locked --all-targets --workspace -- -D warnings` clean.
- Test code changed after the red commit, with its reasons: the node's id is read after the transfer, not before (the desk makes it; reading it first panicked on a node that never had one, which the red run showed); `next()` reads each screen line with a 15 s timeout, because a hand mutant that never sends `Joined` hung the old `recv().await` (the first mutant batch was killed for that, no result taken from it); `a_cut_install_is_forgotten_at_once_and_shown_on_the_screen` was added for the `finish_join` call (a symlinked `household.json.tmp` into a missing folder makes the registry, the last write, fail). `--test join_serve` → `ok. 9 passed`. No assertion was loosened.

| # | Mutant of part 5c (a)'s first piece (`desk-join-mutants.sh`; strict, `--test join_serve` or `--lib`, unfiltered) | Result | Test that kills it |
|---|---|---|---|
| 94a | `Joined` never sent to the screen | Caught | `the_new_node_receives_the_household_on_the_join_connection` |
| 94b | A refusal not sent to the screen | Caught | `a_refused_transfer_is_shown_on_the_screen` |
| 94c | A cut install not forgotten at once | Caught | `a_cut_install_is_forgotten_at_once_and_shown_on_the_screen` |
| 94d | The transfer skipped after the proof | Caught | `the_new_node_receives_...` |
| 94e | The screen shows "proved" for `joined` | Caught | `the_desks_lines_build_the_join_screen` |
| 94f | `joined` parsed as nothing | Caught | the same |
| 94g | The joined words dropped | Caught | `the_join_screen_shows_the_code_the_check_and_how_it_ended` |

Not mutated: the busy guard held over the transfer (no test drives a second host during a transfer yet; the next piece's two-daemon test adds one).

CI's `Rust mutants (changed lines)` on `9f070b3` ([run 48927382954](https://github.com/rikuripi/rikurinode/actions/runs/48927382954), job 150481167536): `354 mutants tested in 2h: 23 missed, 245 caught, 86 unviable`. Twenty of the missed were in `main.rs`: the claim screen's join loop (its `Left` guard, the joining test, the link tags and their guards, the two readers) and the boot's `identity_lost.is_none() && key_lost.is_none()`; three were in the library (`render_join`'s six-digit test, `bind_console`'s `NotFound` guard, `read_frame`'s cap).

- **The repair (`b40f43b`, behaviour unchanged):** every decision moved where tests reach it, instead of a `mutants.toml` exclusion (which would need the owner). The claim screen's loop is now `console::ClaimLoop` (`step(Input) -> Next`, with `shown()`, `linked()`), and `console::read_keys`/`read_desk` take any `BufRead`; `main.rs` only draws `shown()`, reads, and maps `Next::End`/`Failed` to its exit code. The boot's choice is `BootError::lost() -> Option<boot::Lost>` (`Identity(missing)` or `NodeKey(wrong)`; one error is never both), which `main.rs` matches.
- **The tests (`f684d4a`, then the cap below):** `tests/console_join.rs` gains nine: only the open link's lines are shown and Enter stops joining (against the real socket server: JOIN, the code, Enter withdraws it, the first link's late line and end ignored while a second link is open, a line the screen does not know shown as a problem, the open link's end shown and let go, Enter after it arms nothing), JOIN with no daemon says why and Enter then arms nothing, an unreadable clock arms nothing, after LEAVE nothing typed joins or arms until `node.json` is back, the end of the keys and a read error, the two readers (each line, then how it ended, then they stop; a failing reader), only a six-digit check split in two groups (`12345` and `12345a` shown as they came), and a leftover socket path that cannot be removed (a directory) is the error returned (`IsADirectory`, not a later bind's). `tests/join_move.rs` gains a frame of exactly 64 KiB, read and judged by the channel rather than refused by its length; `boot.rs` gains `lost_is_the_identity_or_the_node_key_and_nothing_else`. Run: `--test console_join` `ok. 11 passed`, `--test join_move` `ok. 7 passed`, `--lib lost_is` `ok. 1 passed`; clippy clean.
- Test code changed after `f684d4a`, with its reason: `drained()` now fails once a reader has sent more than ten inputs. The replay of 95v (a key reader that never stops after its end) made the old `drained()` collect forever, so the batch hung and was stopped (no result taken from it); with the cap it fails. No assertion was loosened.

| # | CI's missed mutant on `9f070b3`, replayed against the moved code (`ci-missed-mutants.sh`, `-rest.sh`; strict, `--test console_join`, `--test join_move` or `--lib`, unfiltered) | Result | Test that kills it |
|---|---|---|---|
| 95a | `render_join`: `&&` → `\|\|` | Caught | `only_a_six_digit_check_is_shown_in_two_groups` |
| 95b | `bind_console`: the `NotFound` guard → `true` | Caught | `a_leftover_that_cannot_be_removed_is_the_error_returned` |
| 95c | `read_frame`: `>` → `>=` | Caught | `a_frame_of_exactly_the_cap_is_read_and_judged_not_refused_by_length` |
| 95d | `lost`: the identity → `None` (was `main.rs:105` `&&` → `\|\|`) | Caught | `lost_is_the_identity_or_the_node_key_and_nothing_else` |
| 95e | `lost`: the node key → `None` | Caught | the same |
| 95f | The `Left` guard → `false` | Caught | `after_leave_nothing_typed_joins_or_arms_until_the_daemon_started_over` |
| 95g | The `Left` guard → `true` | Caught | `join_with_no_daemon_says_why_and_enter_then_arms_nothing` |
| 95h | The joining test: `\|\|` → `&&` | Caught | the same |
| 95i | `!joining && !wants_join` → `\|\|` | Caught | the same |
| 95j | `generation += 1` → `*=` | Caught | `only_the_open_links_lines_are_shown_and_enter_stops_joining` |
| 95k | `generation += 1` → `-=` | Caught | the same |
| 95l–95o | The desk-line guard → `true`, `false`, `!=`, `\|\|` | Caught (4) | the same |
| 95p–95s | The desk-end guard → `true`, `false`, `!=`, `\|\|` | Caught (4) | the same |
| 95t | `read_keys` → `()` | Caught | `the_key_reader_sends_each_line_then_how_the_keys_ended_and_stops` |
| 95u | `read_keys`: delete `!` | Caught | the same |
| 95v | `read_keys`: `\|\|` → `&&` | Caught | the same |
| 95w | `read_desk` → `()` | Caught | `the_desk_reader_tags_each_line_then_says_how_the_link_ended_and_stops` |
| 95x | `read_desk`: `\|\|` → `&&` | Caught | the same |

Part 5c (a), second piece: the daemon starts again under the household's CA after an install (red `b2bcd6a`, green `7b9d941`, test fixed `c50b96a`):

- **What it is:** `JoinDesk::joined()` completes with the household name once this desk installed a household (a `watch` set in `serve_and_join`'s success path, after the screen's line), and `join_desk::until_joined(desk, stop) -> Ended::{Joined(name), Stopped}` waits for either, a stop winning when both are ready (`biased`). `main.rs` now runs the boot and the servers in a loop: the signals feed one `stopped` watch for the whole process; each start has its own `halt`, sent by a task running `until_joined`, and every server of that start (HTTPS, plain, the address follower, the heartbeat, the screen's socket) ends on it; then `Ended::Joined` logs "this node joined a household: starting again under the household's CA" and the loop boots again from disk, while `Ended::Stopped` returns. The match has no wildcard, so no arm can be deleted unseen.
- **Red** (`b2bcd6a`, the desk never sends it): `safe-run.sh cargo test --locked -p rikuri-control --test join_serve` → `FAILED. 9 passed; 1 failed` (`the_new_node_receives_...` panicked at line 233: "the desk never said the node joined").
- **Green** (`7b9d941`): `--test join_serve` `ok. 10 passed`, `--test console_join` 11, `--test join_desk` 14; clippy clean. The test now also restarts the node on the same folder after the join (`Node::restart`, as the loop does) and finds it serving under the household's CA: its CA is the host's, not the old one, and a server certificate was issued.
- Test code changed after the green commit, with its reason: the stop-wins test read `until_joined` with no timeout, so hand mutant 96c (the stop ignored) hung it; it now reads within 5 s. No assertion was loosened.
- **The real binary, after this change** (`~/.hermes/cache/scratch/t3-sigterm-run.sh`: a fresh state folder, loopback ports, `target/debug/rikuri-control-plane` built at `7b9d941`): `plain: 200`, `https with its CA: 200`, `join.sock present: 1`, `exit code after SIGTERM: 0 (in 8 ms)`; the log has "join desk: the screen's socket" and "SIGTERM received: stopping". The start-again path itself through the real binary needs a host that transfers a household, which is part (b); part 6's recorded two-daemon run is where it is shown.

| # | Mutant of the start-again signal (`rejoin-mutants.sh`, `-cd.sh`; strict, `--test join_serve` unfiltered) | Result | Test that kills it |
|---|---|---|---|
| 96a | `joined` never sent | Caught | `the_new_node_receives_the_household_on_the_join_connection` |
| 96b | `biased` removed (a ready join may win over a ready stop) | Caught | the same (twenty tries with both ready) |
| 96c | The stop ignored | Caught | `the_desk_says_joined_only_after_an_install_and_a_stop_wins` (after the timeout fix) |
| 96d | `joined()` completes at once with any name | Caught | the same, and `a_refused_transfer_is_shown_on_the_screen` |

Part 5c (a), third piece: the household name becomes the hostname (`67e8fa1`):

- **What it is:** after an install the desk asks systemd-hostnamed over the system bus for the household name as its static hostname, with the same call and timeout as the rename route during setup (`hostname::set_static_hostname`, the service's own uid). `JoinDesk::for_node` now takes the bus socket (`config.bus_socket` in `main.rs`). Taken: the screen gets `joined <name>` as before. Not taken: the error is logged and the screen gets a new line, `unnamed <name> <why>`, shown as "This node installed the household; its name there is <name>. It could not take that name and keeps its present one: <why>"; the node joined either way and starts again. The node was unclaimed (its hostname the setup name), which is exactly when the rename route renames, so no new authority is used.
- **The screen after the install:** the daemon's start-again closes the join socket. That close used to show "the control plane closed the join"; after `joined` or `unnamed` the screen now keeps saying the node joined, its last line reads "Press Enter for this node's own screen." (not "stop joining"), and Enter shows the node's own first screen.
- **Tests** (written with the change in one commit, not red first; the hand mutants below show each assertion fails without its code): `the_new_node_receives_...` now runs systemd-hostnamed's stand-in (`common::bus`, answer `Renamed`) and asserts the one call with the household name and the hostname file after; `a_name_that_cannot_be_taken_is_shown_and_the_node_still_joined` (nothing on the bus socket: `unnamed kitchen <why>`, the hostname file unchanged, the desk still says joined); in `console_join`: the `unnamed` line and its parse (a why is required), the screen after joining with or without the name, and a join closed after an install keeping the joined screen until Enter. Run: `--test join_serve` `ok. 11 passed`, `--test console_join` 14, `--test join_desk` 14, `--test rename` 22, `--lib` `389 passed`; clippy clean.

| # | Mutant of the household name (`name-mutants.sh`; strict, `--test join_serve` or `--test console_join`, unfiltered) | Result | Test that kills it |
|---|---|---|---|
| 97a | The name's result ignored | Caught | `a_name_that_cannot_be_taken_is_shown_and_the_node_still_joined` |
| 97b | The hostname never asked for | Caught | `the_new_node_receives_the_household_on_the_join_connection` |
| 97c | A name not taken shown as joined | Caught | `a_name_that_cannot_be_taken_...` |
| 97d | `unnamed` parsed as nothing | Caught | `the_name_not_taken_is_a_line_of_its_own_with_the_name_and_why` |
| 97e | `unnamed` shown as joined | Survived, then Caught | `the_name_not_taken_reaches_the_join_screen_with_its_reason` (added after) |
| 97f | The join's close after an install shown as a problem | Caught | the same |
| 97g | After joining, the last line still says "stop joining" | Caught | `after_joining_the_screen_says_so_with_or_without_the_name` |
| 97h | The reason not shown | Caught | the same |

Test code changed after `67e8fa1`, with its reason: `the_name_not_taken_reaches_the_join_screen_with_its_reason` was added because 97e survived (the other tests build the outcome directly, not through `on_desk`); `--test console_join` → `ok. 15 passed`. No existing assertion was changed.

Part 5c (a), fourth piece: the busy guard over the transfer, tested (closes the "Not mutated" note under 94g): `a_second_host_during_a_transfer_is_refused_as_busy` proves the code from a first host, then a second host connects while the new node waits for the household: its join fails, the screen says "another node tried to join while a join was running: it was refused", and the first host's transfer still completes (`--test join_serve` → `ok. 12 passed`).

| # | Mutant of the busy guard (`busy-mutants.sh`; strict, `--test join_serve`) | Result | Test that kills it |
|---|---|---|---|
| 98a | The guard released once the code is proven (before the transfer) | Caught (also with the filter `a_second_host` alone) | `a_second_host_during_a_transfer_is_refused_as_busy` |
| 98b | No busy check at all | Caught | the same and the protocol tests |

- **Local full gate, seventh run** (at `bf6f792`, part 5c (a) complete on the new node's side and CI's 23 missed mutants answered, `RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh` on this server): `full-gate: all 11 steps passed`, exit 0; Playwright `723 passed (2.5m)`; the library `389 passed`; the smoke run against the built daemon `smoke: RESULT PASS 30/30 checks` (the `RESULT FAIL 1/1` line above it is the smoke subcommand's own negative test); the advisory-audit warning is the no-token case. Log `~/.hermes/cache/scratch/t3-gate7.log`. CI's `Full gate (Ubuntu)` remains the reference run. After it, only a comment in `serve.rs` (it still called the start-again "still to come") and the plan's §8 status changed.

Part 5c (b): the host's side sends the household after a proven code (red `940f568`, green `046bf1c`, tests `1cc40c8`):

- **What it is:** `HostJoins::for_node(dir, hostname_file, read_clock)` (from `App::new`, with the node's state folder, hostname file and the composition root's clock; `HostJoins::new()` is gone). Before it connects, an attempt reads this node's own name (the hostname file's name line; none, a comment only, or the setup name `rikurisetup` refuses: "this node has no name of its own yet: name it on its page first"), its node key and its node id (`node_id::ensure`, made at its first join; an unreadable clock refuses). After the new node accepted the code, the page's state becomes `proven` ("Sending it your household…", not an end) and `join_household::host_move` runs the transfer on the same connection. It ends `added` with the name given, `refused` with why when the transfer failed before the host wrote the new node down (its hello, no owner or no household CA, the admission), or `unsure` with the pending name and why once it had (the household could not be sent, no `Installed` or one that does not open, or the mark failed after `Installed`). `host_move` is `host_transfer` saying how far it got (`HostMoveError { error, pending }`); `host_transfer` keeps its signature. Each end is logged (`join: the node was added`, a warning for the others). `GET /api/household/join` gains `added {name}` and `unsure {name, why}` (ts-rs `JoinReport.ts` regenerated); the page shows "{name} is now in your household…", or the unsure words with the name and why, and keeps polling through `proven`. The page's old `add.proven` text ("can't yet hand your household … not added") is gone.
- **Builder's choices, please confirm:** (1) `unsure` as a third ending, exactly when the host wrote the new node down before the failure (spec §0c item 6 said "not added" for every failure without `Installed`; once the household may have reached the new node, that would claim more than the host knows). (2) The host must have a name of its own: the registry lists it under its name, so a node still under the setup name refuses before connecting. (3) Its clock is read for the node id even when the id exists already (one fail-closed path, tested).
- **Red** (`940f568`: `for_node` stores its arguments, nothing else changes, the new states unused): `safe-run.sh cargo test --locked -p rikuri-control --test join_host` → `FAILED. 6 passed; 6 failed` (each failing test timed out waiting past `proven`, or for a refusal before connecting, as an assertion; the crate compiled).
- **Green** (`046bf1c`): `--test join_host` `ok. 13 passed`; the whole workspace `safe-run.sh cargo test --workspace --locked --no-fail-fast` exit 0 (`--lib` `389 passed`, no binary failed); `cargo clippy --workspace --all-targets --locked -- -D warnings` clean; `RIKURI_UI_LOCAL=1 scripts/quality/ui.sh build` (audit, type check, build) passed.
- **Test code changed, with its reasons:** `tests/join_host.rs`: every `HostJoins::new()` became a `Host` built like a real claimed node (booted, an owner, a hostname file), because the host now reads its own state; the tests that ended at `Proven` now end at `Added` (and check that the host's registry lists the new node as joined, and that the new node holds the host's CA and owner), because a proven code now sends the household; `settled()` waits past `proven`, now a passing state; the "does not take joins" test awaits its server within 10 s (an await without a timeout hangs a mutant batch). New: a host with no name, the setup name or a comment-only hostname file is refused before connecting (the new node's screen shows nothing past its code); an unreadable clock refuses before connecting; a host without an owner is refused after the proof and the new node keeps its own CA and no owner; a transfer the new node refuses (an owner claimed it meanwhile) is `unsure` and stays pending under its name; `proven` is shown while a new node holds the connection without its hello, and its close then refuses with nothing written. `tests/join_route.rs`: the host nodes get a hostname file (`named_host()`), the page-level join ends `added {name}` and the new node's screen says joined under that name; new: a host still under the setup name gets the refusal through the API. `tests/join_move.rs` (new tests only, `1cc40c8`): `host_move` says nothing pending before the registry write, and the pending name after a failed send (a 64-byte pipe the new node closes unread), an `Installed` that does not open, and a mark that fails after `Installed`. `ui/tests/owner.spec.ts`: the page's walk-through ends at `added` (no "Start again" while `proven`), and a new test shows the unsure words. No assertion was loosened.
- After the green commit the unsure text changed: "If it did not join, that name stays taken" was wrong, because a later join of the same node replaces its pending entry (`household::add_pending`, tested by `a_later_join_of_a_pending_node_replaces_its_entry`); it now says to add it again.

| # | Mutant of part 5c (b) (`host-wire-mutants.sh`; strict, `--test join_host --test join_move --test join_route --test join_serve`, unfiltered) | Result | Test that kills it |
|---|---|---|---|
| 99a | The setup name accepted as the host's own | Caught | `a_host_without_a_name_of_its_own_is_refused_before_connecting` |
| 99b | An unreadable clock taken as 0 | Caught | `a_host_whose_clock_cannot_be_read_is_refused_before_connecting` |
| 99c | A failure with nothing pending said as unsure | Caught | `a_host_without_an_owner_is_refused_and_sends_nothing` |
| 99d | A failure with the node pending said as refused | Caught | `a_transfer_without_installed_is_unsure_and_stays_pending` |
| 99e | `proven` never shown | Caught | `the_household_being_sent_is_shown_until_the_transfer_ends` |
| 99f | An added node said as unsure | Caught | `the_owner_confirms_the_same_check_and_the_node_is_added` |
| 99g | Nothing pending after the registry write | Caught | `join_move`'s pending tests |
| 99h | A failed send said as before the write | Caught | `a_household_that_cannot_be_sent_leaves_the_node_pending_and_says_so` |
| 99i | A failed `Installed` read said as before the write | Caught | `a_transfer_without_installed_is_unsure_and_stays_pending` |
| 99j | An `Installed` that does not open said as before the write | Caught | `an_installed_that_does_not_open_leaves_the_node_pending_and_says_so` |
| 99k | A failed mark said as before the write | Caught | `a_mark_that_fails_after_installed_says_the_node_is_pending` |
| 99l | The mark skipped | Caught | the added tests (the registry lists the new node joined) |
| 99m | The host's own key sent empty | Caught | the added tests |

Every mutant was caught by a failing test (the strict wrapper reports a mutant that does not compile as survived; none was).

Part 6: help text, T29, and the recorded run of two real daemons:

- **Help text:** `docs/runbooks/install-node.md` §4 "Add another node to your household": install without claiming, `JOIN` at the new node's screen, "Add a node" on the first (named) node with the address, the code and the password, the check compared, then the added, not added and unsure endings, each as the page and the screen say them. The page's own words are `ui/src/i18n/en.json`'s `add.*`.
- **Threat model:** T29 now lists what task 3 built beyond the protocol (the transport, the screen, the page, the transfer and its checks) and the tests over real TLS and this run.
- **The run** (`~/.hermes/cache/scratch/t3e-run.sh`, then the browser, then `t3e-after.sh`; the debug daemon built at `1cc40c8` with this `ui/dist`): the host on `127.0.0.1:18443`, claimed in the browser with its own screen's claim code (its name is this server's hostname, `srv2208811`, read from `/etc/hostname`); the new node on `127.0.0.2:28443`, started in its own user and mount namespace with an empty `/run` (`unshare -Urm`, tmpfs on `/run`) so that it cannot ask this server's systemd-hostnamed to rename the machine; its screen side played by `desk-client.py` (`JOIN`, every line logged, the code's digits masked). The browser set certificate errors aside for this run only (the node's CA is not installed in it). Screenshots in [`evidence/2026-12-12-node-joined/`](evidence/2026-12-12-node-joined/): `01-add-node-filled.png` (address, code, password), `02-add-node-check.png` (the page shows `187 613`), `03-node-added.png` ("rikuri01 is now in your household. …").
  - Before: `joiner https with its own CA: 200`, `joiner https with the host's CA: 000 (exit 60)`; the CAs `6c875c83…` (new node) and `a5f1e825…` (host), SHA-256 of the DER.
  - The new node's screen side: `0.0s code DDDD-DDDD`, `48.5s check 187613` (the page's digits), `58.2s proven`, `58.3s unnamed rikuri01 the system bus could not be reached: No such file or directory (os error 2)` (no bus in its namespace, as intended: it joined and kept its name).
  - After: `joiner CA a5f1e8251545c1cf (the host's: a5f1e8251545c1cf)`, `joiner https with the host's CA: 200`, `joiner https with its old CA: 000 (exit 60)`, `owner.json present: yes; claim.json present: no`; both registries `[('srv2208811', 1, False), ('rikuri01', 2, False)]` (name, join number, pending).
  - The host's log: `step-up granted for one action method=POST path=/api/household/join`, `join: adding a node target=127.0.0.2:28443`, `the owner answered the join's check same=true`, `join: the new node accepted the code; sending the household`, `join: the node was added target=127.0.0.2:28443 name=rikuri01`.
  - The new node's log: `join code armed and shown on the node's screen (never logged)`, `join: the host proved the code`, `join: this node installed the household name=rikuri01`, `ERROR … join: the node could not take its household name name=rikuri01 why=the system bus could not be reached: …`, `this node joined a household: starting again under the household's CA name=rikuri01`, then a new `node identity` line with `ca_fingerprint_sha256=A5:F1:E8:25:…` (the host's CA; before the join `6C:87:5C:83:…`) and the screen's socket served again.
  - Not shown by this run: the new node taking its name through a real systemd-hostnamed (its namespace had no bus on purpose); that call is the rename route's (`hostname::set_static_hostname`), tested against the stand-in bus in `join_serve`.

- **Local full gate, eighth run** (at `c47ba53`, parts 5c (b) and 6 in, `RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh` on this server, user namespaces on): `full-gate: all 11 steps passed`, exit 0; Playwright `727 passed (2.6m)` (the new unsure test at four widths); the library `389 passed`, every test binary `ok`; the smoke run against the built daemon `smoke: RESULT PASS 30/30 checks` (the `RESULT FAIL 1/1` line above it is the smoke subcommand's own negative test); the advisory-audit warning is the no-token case. Log `~/.hermes/cache/scratch/t3-gate8.log`. CI's `Full gate (Ubuntu)` and `Rust mutants (changed lines)` on the pushed head remain the reference runs. After it only this line was added.

## Verifier round 1 and repair 1

**Round 1** (conductor, `openai-codex/gpt-5.6-sol`, at `9ee371f`, report `~/reviews/rikurinode/pr220-9ee371fc1-r1.md`): **FAIL**, one Important finding, no nits. Its other checks passed (the local full gate, CI's full gate and image checks, the join through the real HTTPS entry point and its refusal); its own mutation run was not possible (no `cargo mutants` on this host) and CI's `Rust mutants (changed lines)` was still running.

**I1 (Important): the claim and a household's install were not mutually exclusive.** Each looked for an owner and then wrote `owner.json` with no lock in common, so a claim (code accepted, password hashing) overlapping a join's install could end with the claimant's password replacing the household's, or with the household's replacing the claimant's while the claim still opened a session for the claimant. Disposition: **fixed**.

- **Red** (`08b755d`): three tests in `tests/join_install.rs` and one in `tests/sign_in.rs`, with `owner::LOCK`, `owner::First` and `owner::set_first`/`write_first` added in a red form that neither locked nor looked. Each test holds the lock where the other path would and writes that path's owner under it: `an_install_waits_for_a_claim_under_way_and_then_takes_nothing` (red: "the install did not wait for the claim's lock"), `a_claim_that_finds_the_household_installed_sets_no_owner` (red: the claim's write did not wait), `a_first_owner_is_set_once` (red: `Set` where `AlreadyOwned`), and through the real HTTPS entry point `a_claim_that_overlaps_a_join_opens_no_session_and_keeps_the_household_owner` (red: `left: 201 right: 409`, a session opened). Run: `safe-run.sh scripts/cargo.sh test … --test join_install` `FAILED. 5 passed; 3 failed`; `--test sign_in` `FAILED. 20 passed; 1 failed`.
- **Fix** (`3310ae3`): `owner::write_first` takes `owner.lock`, looks again for an owner under it and writes only if there is none (`First::AlreadyOwned` otherwise); `owner::set_first` makes the slow hash before the lock, so the lock is held only for the look and the write. The claim handler uses `set_first` and, on `AlreadyOwned`, refuses `409 already claimed`, logs `claim refused: the node joined a household while the claim ran`, and opens no session (the claim is not finished either: the install already removed it). `join_household::install` takes `owner.lock` after `install.lock` and holds both to the end, so its owner check and its writes cannot interleave with a claim's. Lock order: install `install.lock` then `owner.lock`; the claim `owner.lock` only, released before `claim::finish` takes `claim.lock`; no path takes them the other way round. `owner.lock`, like every `.lock`, is kept by `key_lost::forget` and allowed by the first-start rule.
- **Sibling paths checked:** the other writers of `owner.json` are the password change (behind a signed-in owner, so an owner exists) and `LEAVE`/`finish_join` (they remove it; `LEAVE` runs only for a node in a household, which has an owner, so no claim can be past its owner check then, and removes `claim.json` too).
- **Test-code change, with its reason:** `an_install_that_fails_its_checks_writes_nothing` compared the folder's names before and after; the install now creates the empty `owner.lock` it takes, so the test asserts that this lock is the only new name (it fails if the lock is not taken) and the rest unchanged. Nothing loosened: every other name is still compared.
- **Green:** `--test join_install` `ok. 8 passed`, `--test sign_in` `ok. 21 passed`; `join_move` 11, `join_serve` 12, `join_route` 21, all `ok`.
- **Hand mutants** (`~/.hermes/cache/scratch/i1-mutants.sh`, `mutate.sh` with the strict wrapper against `--test join_install --test sign_in`; all compile):

| # | Mutant | Result (mutate.sh: some test failed) | Test aimed at it |
|---|---|---|---|
| i1-a | `write_first` takes no lock | Caught | `a_claim_that_finds_the_household_installed_sets_no_owner` |
| i1-b | `write_first` does not look for an owner | Caught | `a_first_owner_is_set_once`, the HTTPS test |
| i1-c | `AlreadyOwned` reported as `Set` | Caught | `a_first_owner_is_set_once`, the HTTPS test |
| i1-d | the install takes no `owner.lock` | Caught | `an_install_waits_for_a_claim_under_way_and_then_takes_nothing`, `an_install_that_fails_its_checks_writes_nothing` |
| i1-e | the claim handler ignores `AlreadyOwned` | Caught | the HTTPS test |

- **A check that would catch it again:** the four tests above stay in the suite; they hold the shared lock, so any later path that writes the first owner without it, or without looking again under it, fails them.
- **Local full gate, ninth run** (at `3310ae3`, `RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh` on this server, user namespaces on): `full-gate: all 11 steps passed`, exit 0; Playwright `727 passed (2.9m)`; the library `389 passed`, no `test result: FAILED` anywhere in the log; `smoke: RESULT PASS 30/30 checks` (the `RESULT FAIL 1/1` line is the smoke subcommand's own negative test); the advisory-audit warning is the no-token case. Log `~/.hermes/cache/scratch/t3-gate9.log`. CI's `Full gate (Ubuntu)` and `Rust mutants (changed lines)` on the pushed head remain the reference runs; the verifier's round 2 checks this repair.
- **Counters:** repair cycles 1 of 2 used; review rounds 1 of 2 used.

## Verifier round 2 and closeout

**Round 2** (conductor, `openai-codex/gpt-5.6-sol`, follow-up on I1 only, at `a65c748`, base `eeff128`, report `~/reviews/rikurinode/pr220-a65c74895-r2.md`): **PASS**. I1 fixed: the claim and the household's install write the first owner under `owner.lock` and look again under it; a claim that loses the race answers `409` and opens no session. Red evidence and the one test-code change were checked as recorded; the diff since round 1 stays inside I1; `git diff --check` clean. Its own duplicate mutation run was stopped and not counted; CI's `Rust mutants (changed lines)` is the mutation evidence. **Nits: none.**

**CI at `a65c748`** (`gh pr checks 220`, observed 2026-12-12): `Full gate (Ubuntu)` pass (run 48961199035); `Rust mutants (changed lines)` pass (1h34m, run 48961198962); OS image build, installer VM install and VM rollback drill pass; guard and quality-tool tests (py3.9, py3.12) pass.

**Closeout commit (documentation only):** this section, the Status line, and the plan §8 row 3 (now names the recorded two-daemon run of a whole join, which part 6 recorded, instead of "not built yet", and the PR as ready for the owner's merge). No code, test, workflow or control changed after the reviewed head; CI is observed again on the final head.

**Counters:** repair cycles 1 of 2, review rounds 2 of 2. **Risk:** high-risk, so the owner merges (AGENTS.md §6); the PR is marked ready for review.
