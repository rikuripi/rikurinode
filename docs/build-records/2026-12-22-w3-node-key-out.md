# Build Record — W3: `rikuri.local` out of the certificate; the node key, registry and signed messages removed (household plan §11 R9)

| | |
|---|---|
| **Date** | 2026-12-22 |
| **Author / session** | Claude (builder, Hermes conductor, unattended) |
| **Branch** | `rework/w3-node-key-out` (worktree `~/wt/rikurinode-w3`) |
| **Commits** | (filled at close-out) |
| **Status** | IN PROGRESS |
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

1. Red tests (one commit): `tests/single_node.rs` (the certificate over the real handshake, the re-issue, the lost or damaged node key beside a registry through the real boot and listeners, no node key made at a first start) and `image/tests/test_greenboot_control_plane.py` (the node key's answer fails the check).
2. The removal (one commit), with the tests of removed code removed with it and every change of a surviving test given its reason here.
3. Docs: THREAT_MODEL T27, T28, T30; the plan's §8 rows 1, 2 and W3; this record's evidence.
4. The upgrade drill on the real binaries, the smoke run, the local full gate, push, draft PR.

## 2. Build

(in progress)

## 3. Debug

N/A: a feature removal, not a defect fix (the red tests prove the behaviour that replaces it).

## 4. Verify

(in progress)

## 5. Close Out

(in progress)

## Skipped items — visible, never silent

- (none yet)

## Evidence log

(in progress)
