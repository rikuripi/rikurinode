# Build Record — household task 4, part 2: the `rikuri.local` responder, the election and the host's front door (D29 P3, P8, D30)

| | |
|---|---|
| **Date** | 2026-12-13 |
| **Author / session** | Claude (Hermes conductor, unattended build sessions) |
| **Branch** | `household/t4b-election` (worktree `~/wt/rikurinode-household-t4b`) |
| **Commits** | see the evidence log |
| **Status** | IN PROGRESS. Session 1 (2026-12-13): the responder's packet code (`mdns.rs`) only; nothing is wired into the daemon, so no node answers `rikuri.local` yet and nothing user-visible changed |
| **Change type** | feature |

## Task Contract

1. **Outcome:** in a household, one running node answers `rikuri.local` on the LAN and serves the household's front door there; when it stops, the earliest-joined running node takes the name over within about 2 minutes and the open page reloads itself onto it; the link from `rikuri.local` to a node's own page signs the owner in there with a one-time ticket.
2. **Scope:** household HTTPS plan §8 item 4, part 2 (owner, 2026-12-12: "Start task 4 part 2 (election, heartbeats, responder, sign-in tickets)"). Risk tier: **high-risk** (a new network-facing parser and responder, node-to-node authority, sign-in; the owner merges). Parts, in build order: (a) `mdns.rs`, the size-capped packet parser and the one-name responder's decisions (probe, answer, conflict, tie-break, withdraw, goodbye), red tests and property tests first; (b) the responder's sockets (bound to `224.0.0.251:5353`, joined only on the links `rikuri-mdns-links` allows), its systemd ordering after `systemd-resolved`, and the image changes; (c) the signed 30-second heartbeats over the node-to-node channel and the registry's last-seen times; (d) the election (lowest join number among nodes heard within 90 s; no take-back); (e) the host serving `rikuri.local` (P3's page) and the page reloading itself after a move; (f) the one-time sign-in tickets (owner's answer 1a, 2026-12-12); (g) the CI VM drill case and the docs (plan §8, threat model T30, install guide). **Not included:** IPv6 (`AAAA`, `ff02::fb`) unless the image proves it is needed, a proxy from `rikuri.local` to the nodes, "Add a phone or computer" (task 5), "Remove a lost node" (task 6), the owner moving the name by hand.
3. **Done when:** each part's tests pass, red first and mutation-checked; a recorded run of two real daemons on one network shows one of them answering `rikuri.local`, the other taking it over after the first stops, and no rename; the CI VM drill shows the responder on the image beside Fedora's resolved, NetworkManager and the link allow-list (owner, 2026-12-12: if any of them breaks option B, stop and ask the owner); the local full gate and CI's `Full gate (Ubuntu)` pass on the PR head.
4. **Authority:** files of the control plane, the image's units and the documents above; Docker only through the repository's scripts; Git on this branch, push, a draft PR. No new third-party dependency (the packet code is written on `std`). The independent verifier runs afterwards, by the conductor.
5. **Limits:** one task; at most two repair cycles and two review rounds; 90 minutes per session (the conductor's budget).

## 0. Intent

- [x] Owner decisions: option B (owner, 2026-12-12, relayed by the Hermes conductor): "Accept the off-image run, choose option B (the control plane answers rikuri.local itself next to systemd-resolved: bind 224.0.0.251:5353, start after resolved) ... Start task 4 part 2 (election, heartbeats, responder, sign-in tickets). Prove Fedora's build, NetworkManager and the image's link allow-list with part 2's own tests and the CI VM drill; if any of them breaks B, stop and ask the owner rather than working around it." The tickets: §10 question 7's answer 1a (2026-12-12).
- [x] Standing rule (owner, 2026-12-11): no stub ships; a part not built is not offered. Until parts (b)–(e) land, nothing calls `mdns.rs` from the daemon, and the branch is not offered for merge.

## 1. Part (a): the packet code (`control-plane/crates/rikuri-control/src/mdns.rs`)

- Input is untrusted LAN traffic: packets over 9000 bytes (RFC 6762 §17) are refused unread; names are decoded with backward-only compression pointers, at most 255 bytes and 63 per label, and a bounded number of jumps; a record or question count larger than the packet could hold is refused before any allocation.
- Decisions, all pure functions of the parsed packet, our address and the injected time:
  - **answer** a query (QR clear, opcode 0) that asks `rikuri.local` (case-insensitive), class IN, type A or ANY: a multicast reply, or for a query from a port other than 5353 (a legacy resolver, §6.7) a unicast reply with the id and question echoed and TTL 10;
  - **conflict**: a response holding an A record for `rikuri.local` whose address is not ours: withdraw (P8: never rename);
  - **probe tie-break** (§8.2): a query carrying `rikuri.local` in its authority section, from a simultaneous prober: compare the records; the lexicographically later wins; the loser withdraws;
  - our own looped-back packets (same record, same address) are neither a conflict nor a question to answer twice.

## Evidence log

(Filled as work happens.)
