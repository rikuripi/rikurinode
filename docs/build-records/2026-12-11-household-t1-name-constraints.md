# Build Record — Household task 1: the household CA's name constraints and `rikuri.local` in every certificate (D29 P1, P2)

| | |
|---|---|
| **Date** | 2026-12-11 |
| **Author / session** | Claude (Hermes conductor, unattended build session) |
| **Branch** | `household/t1-name-constraints` (worktree `~/wt/rikurinode-household-t1`) |
| **Commits** | (fill at close-out) |
| **Status** | IN PROGRESS |
| **Change type** | feature |

## Task Contract

1. **Outcome:** a CA the node makes from now on can vouch only for `.local` names, `localhost`, loopback and private addresses, so a stolen node's CA key cannot be used to impersonate a bank or any public site to a household device; and every server certificate also names `rikuri.local`, so one CA install will cover the household's shared front door wherever it is hosted.
2. **Scope:** household HTTPS task 1 of [the household HTTPS plan, §8](../architecture/household-https-plan.md#8-the-work-in-order-before-stage-1-closes) (owner directive 2026-12-11). Files: `control-plane/crates/rikuri-control/src/tls.rs` (CA parameters, the certificate's names, the LAN-address filter and its log line) and its tests; the plan's status and §8 checklist; D29's row in the platform plan; the threat model's T28 row; this record. **Risk tier: high-risk** (the node's CA and certificates: authentication and keys). **Not included:** the device-class measurement on iPhone/iPad/Android/desktop browsers, which is its own experiment and needs the owner's devices (§8 item 1b, not started); answering to `rikuri.local` (task 4); refusing a pre-D29 CA for a household (task 3, join); node keys (task 2); any UI change.
3. **Done when:** (a) a newly made CA (first start and the owner's `recreate_ca`) carries a critical name-constraints extension, proven by a test on the DER; (b) a client that trusts only that CA (rustls-webpki, and OpenSSL in a recorded run) accepts certificates it signs for `.local`, `localhost`, loopback and the private ranges, and refuses public names, look-alikes and addresses just outside each range, proven by tests; (c) every server certificate names `rikuri.local`, at first issue and after a re-issue, proven by tests and by the real daemon's certificate read with `openssl` in a recorded run; (d) a LAN address outside the private ranges is left out of the certificate with a log line, and the rest of the certificate still verifies, proven by a test; (e) a CA made before this change (no constraints) stays whole and is used, proven by a test; (f) the gate's local steps pass and `Full gate (Ubuntu)` is green on the PR head; (g) the plan's §8 shows task 1 "in PR #N".
4. **Authority:** files above; the task branch, commits, push and a draft PR; local Docker through the repo's scripts only. The independent verifier is required (high-risk) and is run by the conductor, not by this session. The owner merges.
5. **Limits:** one task; at most two repair cycles and two review rounds; 90-minute session budget.

## 0. Intent — the owner's words, approved before design
- [x] Problem: one household CA whose key is on every node is a skeleton key for every website on every household device if a node is stolen, unless the CA itself is limited to the household's names (proposal P1, P9).
- [x] Outcome: "the household CA's X.509 name constraints (.local and the household's names only) and rikuri.local in every node certificate (plan P1, P2), with the device-class measurement as its own experiment (P1)" (owner directive, 2026-12-11).
- [x] Who/what it affects: every CA a node makes from now on, every server certificate it issues; devices that install the CA.
- [x] Open questions: none blocking. Two details beyond the owner's wording are listed under "please confirm" below.
- [x] Owner approved the intent: owner directives of 2026-12-11 (the proposal's old-node notes approved; "build the whole household HTTPS plan as the directives list it ... Start task 1"), relayed by the Hermes conductor.

Also recorded here, as the owner asked, because every remaining task follows it: the owner's **standing rule** of 2026-12-11 (no stub or "future" path ships; no unproven claim; every failure path visible and tested; red tests first, mutation-checked, a recorded run against the real daemon; the household plan's §8 as the master checklist). It is copied into the plan's §8.

## 0b. Spec
- [x] Requirements: (1) critical name constraints on the CA (RFC 5280 §4.2.1.10): permitted DNS `local` and `localhost`; permitted IP `127.0.0.0/8`, `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`, `169.254.0.0/16`, `::1/128`, `fc00::/7`, `fe80::/10` (the proposal's list); (2) `rikuri.local` in every server certificate's names; (3) a LAN address outside those ranges never enters a certificate, because one name outside the constraints makes a strict client refuse the whole certificate (test `the_household_ca_signs_only_household_names`, the mixed case); (4) one table of ranges feeds both the constraints and the address filter, so they cannot drift (test `in_household_matches_the_constraints`).
- [x] Design: the constraints are added in `ca_params()`, which `make_ca` uses for every new CA (first start and `recreate_ca`). Rejected: an intermediate CA with constraints (protects nothing when every node holds the root key, P1); dropping `localhost` from the certificate instead of permitting it (changes today's names for no security gain: `localhost` cannot be reached over the LAN).
- [x] Policy: no behaviour-changing default for existing installs: a CA made before this change is not re-made (#186 H8 stands), it keeps working alone (P10; refusing it for a household belongs to task 3). The standing rule: no stub ships; the device measurement is not claimed.
- [x] Please confirm (mechanism beyond the owner's wording): (i) `localhost` is a permitted DNS subtree beside `local`, because every certificate already names `localhost` and a constraint on `local` alone would make strict clients refuse the whole certificate; undo: drop `localhost` from both the constraints and `Names`. (ii) A LAN address outside the private ranges (for example a carrier-grade NAT address `100.64.0.0/10` or a public address) is left out of the certificate and logged; the node is then reached by name; undo: add the range to the table (it widens what a stolen key can impersonate).

## 1. Plan
- [x] One sentence: new CAs get critical name constraints; server certificates add `rikuri.local` and drop out-of-household LAN addresses with a log line.
- [x] Blast radius: `tls.rs` only (CA creation and certificate names). No state format change: `server.json` lists names as before; a node upgraded with this change re-issues its server certificate once at start because the names differ (adds `rikuri.local`), which `load` already does for a names change. The CA is never touched.
- [x] Current behaviour characterized: `ca_params()` sets `BasicConstraints::Unconstrained` and no name constraints (read at `8315aa3`); `san_names` lists names, loopback and the LAN address.
- [x] Files, order: red tests with a refusing stub (commit 1), implementation (commit 2), docs (commit 3).
- [x] Risks: an address range missing from the table would make the node's own certificate fail on a strict client; covered by tests at each range's edges and by the LAN filter.
- [x] Verification defined up front: "Done when" above.

## 2. Build
- [ ] New code meets the bar
- [ ] Security question: touches authentication/keys (the CA). Gate: the name-constraint tests and the recorded OpenSSL run.

## 3. Debug
- N/A (feature). Red tests first per the standing rule: commit 1 holds the tests and a stub that compiles and refuses (`in_household` false, empty log line, no constraints).

## 4. Verify
- [ ] Unit tests (suite result):
- [ ] Watched it work in the running system:
- [ ] Regression guard proven to FAIL on the old code: the red run below.
- [ ] Independent verification: run by the conductor after the PR.

## 5. Close Out
- [ ] Full gate (local steps; CI the reference):
- [ ] Knowledge layer: plan status, §8, D29 row, T28 row.

## Skipped items — visible, never silent
- The device-class measurement (P1: iPhone/iPad, Android, desktop browsers) is not run: it needs the owner's devices and is its own experiment (plan §8 item 1b, not started). Until it runs, the constraints are proven only for rustls-webpki and OpenSSL.

## Evidence log
