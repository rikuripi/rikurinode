# Build Record — household task 2: the node key, the household registry and signed node-to-node messages (D29 P5)

| | |
|---|---|
| **Date** | 2026-12-11 |
| **Author / session** | Claude (Hermes conductor, unattended build session) |
| **Branch** | `household/t2-node-key` (worktree `~/wt/rikurinode-household-t2`) |
| **Commits** | (fill at close-out) |
| **Status** | IN PROGRESS |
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
- [x] Owner approved the intent: owner directive 3, 2026-12-11 ("household HTTPS build task 2: the node key, the household registry and signed node-to-node messages (P5)"); standing rule of 2026-12-11 (owner directive 1).

## Evidence log
