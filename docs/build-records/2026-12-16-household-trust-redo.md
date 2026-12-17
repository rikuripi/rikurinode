# Build Record — D32 proposed: the household trust model, redone at the root

| | |
|---|---|
| **Date** | 2026-12-16 |
| **Author / session** | Claude (Opus 5.5, Hermes conductor build session on the VPS) for the owner |
| **Branch** | `plan/household-trust-redo`, from `main` at `a4732d3`; worktree `/home/hermes/wt/rikurinode-household-trust-redo` |
| **Commits** | the proposal commit (see the PR) |
| **Status** | In review: the owner-approved extra pass (review 3, `78b005c`) FAIL with I1 (a peer's heartbeat generation could lock owner authority); an owner-directed repair (2026-12-17, option 2: signed generation records) pushed; then a verifier pass, the red-team pass (attacker glm), and the owner's decision |
| **Change type** | plan proposal (docs only) |

## Intent: the owner's words

- Owner directive 4 of 2026-12-13, verbatim: "ROOT REDO of the household trust model (after the late #216 review, ~/reviews/rikurinode/pr216-f9a0af743-r1.md, FAIL: I1 a stolen CA key reaches any network a household device joins, incl. company .local domains; I2 the device join is not MITM-safe because the CA arrives over plain HTTP with no fingerprint check). Household tasks 5 and 6 are ON HOLD, and their old plan text (P6, P9) is replaced, not patched. Finish task 4 (#223) as built. Then, as ONE design PR, docs only, nothing built: rewrite household-https-plan.md's trust model at the root: (1) the household CA key is stored on every node only encrypted under a key derived from the owner's password (argon2, parameters stated and measured on the N150), unlocked only for the moment of an owner-approved act (adding a node or device, renewing a certificate) and never kept unlocked; nodes run day to day on their own long-lived certificates (check and cite browser/OS validity limits for private CAs); state exactly what a stolen node exposes then (offline password guessing) and the password strength that requires; (2) first trust is a check the owner makes, never a download: every device flow has one short, plain step comparing the CA fingerprint in the device's own settings with a trusted screen (the node's console or a signed-in device), and evaluate delivering the CA from a signed-in device (AirDrop, share sheet, USB) instead of plain HTTP; the 8-digit code and 'allow' become a second layer only; (3) re-assess the name constraints, node-name scheme and re-key given (1), and fold in the #216 nits (failover is ~1 s with cache-flush announcements in the normal case, 3-4 min worst case; dated sources; the old-node secret-over-HTTP claim cited or removed); (3b) peer authority: what one node may do on another; no node may vouch for the owner on another node on its own word (two #223 findings: a compromised peer minted owner sessions, then faked the host claim). Design sign-in-once across nodes only if it needs the owner's password or an owner-approved, password-gated credential, never a peer's say-so; (4) list exactly what tasks 1-3 (merged) and 4 must change, as rework tasks. The design PR must pass the verifier AND a red-team pass (redteam.py, attacker glm) BEFORE the owner decides; only then do build tasks start. High-risk: the owner merges."
- Task 4 (#223) merged 2026-12-15T21:16:39Z (merge commit `5cb83cc`), so this directive is the next unfinished one (directive 3, #225, merged 2026-12-15T23:14:18Z).
- Standing rule of 2026-12-11 (e): the master checklist (§8) is updated by this PR: task 4 merged, tasks 5 and 6 on hold, a row for this redo.
- Owner's answer to §11.11 question 1, 2026-12-16, verbatim: "1, measure first. Prepare the timing probe and a short runbook for the N150 (argon2id 256 MiB, 3 passes; also report 128 MiB for comparison), runnable from the node's console with no extra installs, printing per-derivation time and peak memory. Then send the owner the exact steps via NEEDS_OWNER and wait; put the figure into section 11 R1 before verifier round 2 and the red-team pass." One part cannot be met as worded: the installed node has no command line or login (`docs/runbooks/install-node.md` line 124; D11), so "from the node's console" becomes the N150's own screen and keyboard started from a Fedora live stick, which has the tools already (no install, nothing on the disk changes). This is put to the owner with the steps.
- Owner's report of the N150 run, 2026-12-16, verbatim: "ran the N150 probe (option 1). Exact output, all six outputs matched the crate: /home/hermes/conductor/state/n150-argon2-timing-2026-12-16.txt. 256 MiB/3 passes: 0.887-0.992 s, peak 262 MiB; 128 MiB: 0.441-0.455 s, peak 134 MiB. Commit it verbatim as evidence (owner-run, live stick, OpenSSL 4.0.3), put the N150 figure into section 11 R1 with the OpenSSL-to-crate ratio from the agent server, then verifier round 2 and the red-team pass."
- Owner's answer to review 2's question, 2026-12-17, verbatim: "1. Push fix 78f67d2 (node offline during a lost-node removal is locked out of owner actions on return, shown as 'missed a security change', re-added at its own screen), run one owner-approved third verifier pass on it, then the red-team pass (attacker glm), then bring the design to the owner for the decision." Repair 2 is pushed unchanged; the extra pass is an owner-approved extra pass, not a renewed review allowance (AGENTS.md §5), and the conductor runs it and the red-team pass. Review 2's nit 2 stays as recorded (the owner's answer names only the I1 fix).
- Owner's answer to review 3's question, 2026-12-17, verbatim: "2. Repair ~/reviews/rikurinode/pr226-78b005cf4-r2.md I1 at the root, per the redo's peer-authority rule (3b): a node must never lose or gain owner authority on a peer's word. The household security generation (e.g. after removing a lost node) is only believed when it carries proof made with the owner's password-gated CA key (a signed generation record), never a heartbeat field. A peer that claims a newer generation without that proof is ignored and logged; a node that sees a validly signed newer generation it missed locks itself as 'missed a security change'. State what a compromised peer can and cannot do afterwards. Then a verifier pass, then the red-team pass." This repair is beyond the two-cycle limit at the owner's direction (an owner-authorized repair, not a renewed allowance); the verifier pass after it is owner-approved.

## Task Contract

1. **Outcome:** the owner can decide one redesigned household trust model in which no node holds the household's keys in the clear, a device's first trust is the owner's own check, and no node can vouch for the owner on another, with each cost and open choice stated.
2. **Scope:** high-risk (security architecture: the CA, keys, sign-in, authority between nodes; BUILD-PROCEDURE, "Risk tiers"). Documentation only: `docs/architecture/household-https-plan.md` (new §11; P6 and P9 replaced by dated notes; dated clarifications on P1, P3, P8 and the old-node table; §8's rows for tasks 4, 5, 6 and the redo), one row D32 in `docs/architecture/platform-plan.md` §7, and this record. **Not included:** any code or test; the threat model (§11's R9 lists the T-row changes, made only on acceptance, because a proposal must not state controls as the plan's); D29 to D31's text (clarified only on acceptance); the N150 and Pi 5 argon2 measurement (no access from this server; R1 makes it part of the build task, read from the node's screen; **clarified at repair 1, 2026-12-16:** for the N150 this narrowed the owner's directive and is withdrawn; the missing N150 figure is put to the owner in §11.11 question 1; **clarified 2026-12-16, after the owner's answer "measure first":** the scope adds `docs/runbooks/n150-argon2-timing.md` and its probe `docs/build-records/evidence/2026-12-16-household-trust-redo/argon2_timing.py` (stdlib Python driving the `openssl` command; no new dependency, nothing in the image or the control plane); **clarified 2026-12-17 (review 2, nit 1):** and the owner's output of that probe, committed verbatim at the owner's request as `docs/build-records/evidence/2026-12-16-household-trust-redo/n150-argon2-timing-owner-run.txt`); the device-class measurements (task 1b, the owner's devices); the verifier and red-team runs (the conductor runs them).
3. **Done when:** §11 covers every numbered part of the directive (1, 2, 3, 3b, 4) with costs and open decisions; every claim about the tree cites a file; every outside fact cites a dated source in §11.12; the argon2 figures come from a recorded run; links and anchors resolve; D32 has its table's column count; `git diff --check` and the hygiene check pass; the local full gate; CI's `Full gate (Ubuntu)` on the PR head; then the verifier and the red-team pass (conductor), and the owner's decision.
4. **Authority:** these three files; commit, push, a draft PR. The old node read only by absolute path (`~/ref/old-rikurinode`). Web reads for sources. A throwaway argon2 timing program in the scratch directory, built offline against the already-pinned `argon2 =0.6.0` (no new dependency, nothing added to the repository). No verifier or red-team run by the builder. The owner merges. **Clarified 2026-12-16:** plus the runbook and probe named in Scope, the probe run on this server only; **clarified 2026-12-17:** and the owner-run output file named in Scope.
5. **Limits:** one task; two repair cycles; two review rounds; a 90-minute session.

## Plan

- [x] One-sentence statement: propose D32, a root redo of the household trust model (sealed keys, owner-checked first trust, peer authority, stolen-node exposure, rework list), for the verifier, the red team and then the owner.
- [x] Blast radius: documents only; no behaviour changes. If accepted, the later code touches `tls.rs`, `password.rs`, `owner.rs`, the join (`join_*.rs`), `household.rs`, `message.rs` and the screen: high-risk, each its own task (§11 R9).
- [x] Current behaviour characterized before writing (facts below, read at `a4732d3`).
- [x] Files and order: research (tree, reviews, sources, the argon2 timing) → §11 → dated notes and §8 → D32 → this record → checks → PR.
- [x] Riskiest step: stating a protection as proven when it is not (device behaviour, N150 timing, attacker cost). Each is marked "not yet proven" or "estimate" with the measurement that would prove it.
- [x] I will know this works when the owner can answer §11.11's questions (nine; ten since repair 2) without asking what they mean, every claim traces to the tree, a run or a dated source, and CI's full gate passes.

## Facts read (2026-12-16, `main` at `a4732d3`)

- `tls.rs`: `CA_KEY = "ca.key.der"` (line 36), `CA_DAYS = 3650`, `SERVER_DAYS = 397`, `RENEW_WITHIN_DAYS = 30` (lines 41-45); `san_names` puts the LAN address in the certificate when it is in the household's ranges (lines 318-333).
- `join_household.rs` line 44: `pub ca_key: Vec<u8>` ("The household CA's key, PKCS#8 DER") in the `Household` message: the key travels to a new node and is stored in the clear.
- `password.rs` lines 1-2: argon2id "with the crate's defaults (19 MiB, two passes, one lane)"; the policy is length only, at least 12 characters (`MIN_CHARS`).
- `join_transfer.rs` line 12: ring's AES-256-GCM already used; `control-plane/Cargo.toml`: `ring = "=0.17.14"`, `argon2 = "=0.6.0"`.
- `peer_beat.rs`: the heartbeat's payload is exactly `{"hosting": <bool>}`; `election.rs` `SILENT_AFTER = 90`; `mdns.rs` line 309: the announcement is "a cache-flush A record".
- `image/installer/rikuri_install.py` line 216: the installer seals with `--tpm2-pcrs=` (no PCR); T19 and the S5 records: PCR 7 after the first boot; `docs/build-records/2026-12-07-s5-disk-encryption.md` findings 3 and 4 (whole box opens for any system the firmware trusts the same way; the Pi 5 has no TPM). Hence §11.2's assumption that a thief reads every file.
- The reviews: `~/reviews/rikurinode/pr216-f9a0af743-r1.md` (I1, I2, nits 1-3) and `~/reviews/rikurinode/pr223-ecb6d5fb8-r1.md` (I1: a compromised current node claims to host and gets its ticket exchanged).
- The old node (`~/ref/old-rikurinode` at `f1fa8c31`, 2026-10-05): `control-plane/src/bin/node_watchdog.rs` lines 1024-1054 (`resolve_bind_host` refuses a non-loopback bind without a token) and 1538-1544 (the bind): no evidence for the "secret over plain HTTP" claim, so it is withdrawn with a dated note.
- Outside sources, read 2026-12-16 through search-result page text (§11.12): Apple 102028 and 103769, Špaček 2023-08-18, CA/B Forum SC-081v3 (cabforum/servercert PR #553), RFC 9106 §4, RFC 6762 §10.2, RFC 5280 §4.2.1.10, EFF's dice page. Apple 103769 itself was read only as quoted in the search results and the two articles that quote it; §11.12 says so.

## Decisions in this proposal beyond the owner's stated parts ("please confirm")

All are in §11.11 as open owner decisions with costs: the derivation's parameters; the password requirement (a node-picked five-word phrase recommended); the 824-day certificate lifetime; the LAN address in certificates; the narrower name scheme N (`<name>.rikuri.local`, every address excluded); sign-in-once not offered yet; the re-key after a theft; the fingerprint length (80 bits); the share-sheet-first delivery. Mechanism added beyond the directive's words, each listed so the verifier does not treat it as silent: a household **owner key** sealed with the CA key, which owner statements between nodes are signed with (R5), and its rotation at every "Remove a lost node" (R7); the one derivation whose second half replaces `owner.json`'s hash (R1), because otherwise the cheaper hash is the thief's target.

## Verify

- [x] Links and anchors in the changed files resolve: see the evidence log.
- [x] D32's row has the table header's `|` count (5 = 5, as D31).
- [x] `git diff --check` and `python3 scripts/quality/repo_hygiene.py`: clean, exit 0.
- [x] Local full gate on `3be6b29`: all 11 steps passed (evidence log).
- [x] CI `Full gate (Ubuntu)` on the repaired heads: pass on `e615b6d` (run 49864931944) and on `b11d677` (run 49869015401), observed with `gh run list`/`gh pr checks`.
- [x] CI `Full gate (Ubuntu)` on `7e12cfd`: pass (run 49857613687, as the verifier observed).
- [ ] Verifier round 2 and red-team pass (run by the conductor, not the builder): Not yet proven.
- [x] The N150's argon2id figure, from the owner's run of `docs/runbooks/n150-argon2-timing.md`, written into §11 R1 before verifier round 2: Pass (OpenSSL's argon2id, owner-run, 2026-12-16; output committed verbatim, evidence log). The crate's own N150 figure stays with the sealed-file build task (R1's runtime-truth rule).
- [ ] CI `Full gate (Ubuntu)` on the head carrying the N150 figure: Not yet proven.

## Verifier round 1 (`7e12cfd`): FAIL, and the repair (repair cycle 1 of 2)

Report: `~/reviews/rikurinode/pr226-7e12cfd7c-r1.md` (openai-codex/gpt-5.6-sol). Dispositions:

- **I1, the N150 argon2 measurement deferred:** accepted as a finding; it cannot be fixed by this agent, which has no access to the N150. The Task Contract's exclusion of it is withdrawn as a narrowing of the owner's directive. Repair: §11.11 question 1 now states that the N150 figure the directive asks for is missing and puts the choice to the owner: (a) the owner runs a timing probe on the N150 before deciding, or (b) decides now and the sealed-file build task records it from the node's screen. Status: **NEEDS_OWNER_DECISION**; the design stays Not decided either way.
- **I2, the signed-in device not offered as a trusted reference:** fixed. R4 step 1 makes either the node's console or a signed-in device a trusted reference (the directive's words), adds the strongest form (the signed-in device's own certificate settings), and says what neither survives (a compromised node in the household); step 3's instruction names the signed-in device first; D32's summary says "a signed-in device or a node's screen".
- **I3, uncited attack-cost claims behind the fingerprint length:** fixed. R4 step 3 and question 8 now compute the cost from two cited sources in §11.12: NIST SP 800-107 Rev. 1 §5.1 (a λ-bit truncated digest gives λ bits of preimage resistance; quoted from the PDF, its planned withdrawal noted) and a dated hashcat 8.1.0 RTX 4090 benchmark (SHA2-256 18924.7 MH/s, 2026-12-04), with the attacker-favouring assumption stated. "Beyond any LAN attacker's reach" is gone.
- **Nit 1, RFC 9106's p=4 omitted:** fixed. R1 quotes RFC 9106's second option with its 4 lanes and states why 1 lane costs no guessing strength here (the pinned crate runs lanes in parallel only with its `parallel` feature, which needs `rayon`, not in the tree).
- Preventing a repeat: the builder's own rule now is to treat every owner-directive requirement as a "Done when" item that a Task Contract may not exclude; an unreachable one becomes an owner question in the PR, not an exclusion. No deterministic check fits a docs proposal of this kind.

## Verifier review 2 (`c53d9b4`): FAIL, and the repair (repair cycle 2 of 2)

Report: `~/reviews/rikurinode/pr226-c53d9b46e-r1.md` (openai-codex/gpt-5.6-sol, 2026-12-17). The conductor ran it as a fresh "round 1" on the repaired head (no `--prior`), but it is this task's **second review**, after repair cycle 1; AGENTS.md §5 counts it so ("Changing agents, branches or error names does not reset the count"). Its Important finding is new, so it goes to the owner, not to a third round. Dispositions:

- **I1, owner-key rotation unsafe for a node absent from the act:** accepted. A node that was off during a removal keeps the old owner key and the old password; a thief who later guesses the old password can sign a correctly chained change from the registry that node still holds (the replaced-registry hash stops replay, not a fork), and could also sign in there with the old password. Repair, in the proposal only: R5 gains "A node absent from an authority change" (an owner-key or password change completes only on the nodes that confirm it during the act; the others are marked "missed a security change", kept off `rikuri.local`, and stop all owner authority when they next hear a newer registry; the way back is the join at that node's screen; the residual risk, a thief who also keeps that node from ever hearing the household, stated in plain words; the tests the build tasks owe); R5's registry row, R7 step 3 (the claim "refused by every node" narrowed to "every node that confirmed the act"), R9 (tasks 2 and 4 rework: registry generation, fork refusal, the heartbeat carrying the registry's generation and hash; build tasks 3 and 6 with the absent-node tests and drill), the proposed threat-model row, a new §11.11 question 10 (strict re-join, recommended, or catch-up from a peer after a plain password change) and D32's count of open decisions. **Not pushed** pending the owner's choice (a third review round needs the owner). **Pushed 2026-12-17** after the owner chose option 1 (Intent).
- **Nit 1, the owner-run evidence file not named in the Task Contract:** fixed in this record: Scope and Authority now name `n150-argon2-timing-owner-run.txt`.
- **Nit 2, §11.11 question 1 still says "Not yet measured" before giving the N150 figure:** not changed in this repair (the repair phase fixes Important findings only); a one-sentence fix, offered with the owner's answer.
- Preventing a repeat: for any signed state that changes over time (registries, keys, passwords), the builder now asks of each design rule "what does a node that was off during the change accept afterwards?" before claiming "refused by every node". A docs proposal has no deterministic check for that; the build tasks' required fork and absent-node tests (R5) are where it becomes one.

## Verifier review 3 (`78b005c`, the owner-approved extra pass): FAIL, and the owner-directed repair

Report: `~/reviews/rikurinode/pr226-78b005cf4-r2.md` (openai-codex/gpt-5.6-sol, 2026-12-17). Dispositions:

- **I1, a compromised peer could disable owner authority on every other node** (repair 2 let a node stop owner authority on the generation and hash in a peer's heartbeat, which needs only the sender's node key): accepted, repaired at the root as the owner directed (Intent). R5 now: every owner act produces a **generation record**, an owner statement signed with the owner key pinned in the replaced registry (a security change by both old and new key); a heartbeat may carry the generation only as a hint that changes nothing; a node with a lower generation asks that peer for the records and checks each signature against its own pinned key; an unproven claim is ignored, logged and shown ("node X claimed a change it could not prove"); a proven ordinary change is applied; a proven security change or fork locks the node (the lock synced to disk), and only the join at its screen clears it. A new point 4 states what a compromised peer can and cannot do afterwards (it cannot cause a lock or gain authority; it can hand on genuine records, withhold its own, send false hints that are logged, and take `rikuri.local` as before; a thief with the old password can lock only nodes still pinning the old key, which are already marked missed). Also changed to match: R5's table (a new row for a generation claim), R7 step 3, R9 rows 2 and 4, the tests owed, and the proposed threat-model row.
- **A gap found while repairing, closed in the same text:** a fork check against every registry a node ever held would let a thief with the old password lock nodes that confirmed the act (a validly signed fork from a registry before it). Records are therefore evidence only when they succeed a registry the node has held since its own last security change; a test for it is listed.
- **Nit 2 (round 1's, still open):** unchanged; the repair phase fixes Important findings only.
- **Please confirm (mechanism beyond the owner's words):** (a) the owner said "the owner's password-gated CA key"; the records are signed with the household **owner key** (R1, sealed in the same file under the same password as the CA key; already listed above as added mechanism), not the CA key itself (the two keys have separate jobs, R5: the CA key signs certificates, the owner key signs authority between nodes; both open only with the owner's typed password); (b) each node keeps its records from its join on and hands them on request, at most one request per peer per heartbeat period; (c) the retired-key window above; (d) two racing owner acts also lock, visibly. Each is undone by editing R5's absent-node rule before any build task.
- Preventing a repeat: before writing any rule of the form "a node that hears X does Y", the builder now checks who can send X and with which key, against R5's "inform, never authorize"; the build tasks' required tests (an unsigned or wrongly signed generation claim changes nothing) make that deterministic once code exists.

## Evidence log

- 2026-12-16, argon2id timing on the agent server (AMD EPYC 9354P, 4 vCPUs, 15 GiB), a scratch program (`~/.hermes/cache/scratch/a2bench`, outside the repository) against the pinned `argon2 = "=0.6.0"`, `cargo build --release --offline`, `hash_password_into` with 64-byte output, best of three runs each:

  ```text
  m=19 MiB t=2 p=1: best of 3 = 0.015 s
  m=64 MiB t=3 p=1: best of 3 = 0.145 s
  m=128 MiB t=3 p=1: best of 3 = 0.305 s
  m=256 MiB t=3 p=1: best of 3 = 0.661 s
  m=256 MiB t=4 p=1: best of 3 = 0.848 s
  ```

  The 19 MiB figure is lower than its share of the others suggests (cache effects at that size); it is reported as measured. Not measured on the N150 or the Pi 5.
- 2026-12-16, links and anchors (a scratch checker using GitHub's anchor rules, `~/.hermes/cache/scratch/linkcheck.py`, over the three changed files): `checked 33 relative links, 0 bad`.
- D32's row: 5 `|` characters outside code spans, the same as D31's and the table header's.
- `git diff --check`: clean. `python3 scripts/quality/repo_hygiene.py` with the files staged: exit 0. The pre-commit hook's gitleaks: "no leaks found".
- Local full gate at `3be6b29`, run from the worktree as `RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh` (Docker available on this host, no live node; `ui/dist` and `control-plane/target` copied from the main checkout first, step 8 rebuilt the UI): exit 0, the output ends `full-gate: all 11 steps passed`. Step 11 warned "advisory audit: no token (GITHUB_TOKEN or GH_TOKEN), so the last run was not checked" (it only warns). Log kept outside the repository at `~/.hermes/cache/scratch/trust-redo-gate.log`.
- PR: #226 (draft), https://github.com/rikuripi/rikurinode/pull/226.
- 2026-12-16, repair 1, the fingerprint attack cost (`~/.hermes/cache/scratch/fpcost.py`, outside the repository, rate 18924.7e6 SHA-256/s):

  ```text
  80 bits: 6.388e+13 card-seconds, 2.024e+06 card-years, on 100 cards 20242.62 years = 242911.4 months
  64 bits: 9.747e+08 card-seconds, 3.089e+01 card-years, on 100 cards 0.31 years = 3.7 months
  ```

- 2026-12-16, repair 1, sources fetched with `curl`: the OnlineHashCrack RTX 4090 page (HTTP 200; contains "18924.7 MH/s" and "December 4, 2026"); NIST SP 800-107 Rev. 1 PDF (HTTP 200; §5.1: "The truncated message digest of λ bits provides an expected preimage resistance of λ bits, not L bits, regardless of the hash function used."); its CSRC page (HTTP 200; "Planning Note (12/20/2022)", the planned withdrawal). The `parallel = ["dep:rayon"]` line read from the registry copy of `argon2-0.6.0/Cargo.toml`.
- 2026-12-16, repair 1 checks: `git diff --check` clean; link checker `checked 33 relative links, 0 bad`; `safe-run.sh python3 scripts/quality/repo_hygiene.py` exit 0; D32 still 5 `|` outside code spans.
- 2026-12-16, after the owner's "measure first" (part of repair 1's I1 disposition, not a new repair cycle): the N150 probe `docs/build-records/evidence/2026-12-16-household-trust-redo/argon2_timing.py` (sha256 `a0577684d5a971bd797e1ac753bb7a52969547e41d49e73099ad7b851944ab37`) and its runbook `docs/runbooks/n150-argon2-timing.md`. First tried with cryptsetup (LUKS2 keyslot on a file, `open --test-passphrase`): refused, `Forced iteration count is too low for argon2id (minimum is 4).`, so 3 passes cannot be timed with it; the probe uses `openssl kdf ... ARGON2ID` instead, which takes exactly 3 passes. Known answers: the scratch program (`~/.hermes/cache/scratch/a2bench`, now also printing them) with the pinned crate, and `openssl kdf` on this server, both give `aeeaba09…d2f039c0` (256 MiB/3/1 lane, 32 bytes) and `6b7afffb…1c25373f` (128 MiB/3/1). The crate the same day: `m=128 MiB t=3 p=1: best of 3 = 0.292 s`, `m=256 MiB t=3 p=1: best of 3 = 0.616 s`. The probe through its real entry point, `/usr/bin/python3 argon2_timing.py` (Python 3.14.4, OpenSSL 3.5.5):

  ```text
  argon2id 256 MiB, 3 passes, 1 lane, 1 thread:
    derivation 1: 0.857 s, peak memory 263 MiB, output as the crate's
    derivation 2: 0.901 s, peak memory 263 MiB, output as the crate's
    derivation 3: 0.884 s, peak memory 263 MiB, output as the crate's
    best 0.857 s, slowest 0.901 s
  argon2id 128 MiB, 3 passes, 1 lane, 1 thread:
    derivation 1: 0.471 s, peak memory 135 MiB, output as the crate's
    derivation 2: 0.440 s, peak memory 135 MiB, output as the crate's
    derivation 3: 0.430 s, peak memory 135 MiB, output as the crate's
    best 0.430 s, slowest 0.471 s
  done: send every line above back
  exit=0
  ```

  Its failure paths (`~/.hermes/cache/scratch/a2probe-fail.sh`, stand-in `openssl` commands on `PATH`): no openssl → `FAILED: the openssl command is not on this system ...`, exit 1; an openssl without argon2id → `FAILED: openssl kdf ARGON2ID exited 1` / `openssl: kdf: Unknown KDF ARGON2ID`, exit 1; a wrong output → `FAILED: the output 001122 is not the pinned crate's aeeaba09... for this cost`, exit 1. Not run on the N150 (no access); that the Fedora live stick carries the `openssl` command is expected, not verified by the agent: the probe says FAILED if not.
- 2026-12-16, checks for this addition: `git diff --cached --check` clean; link checker over the four changed or linked documents `checked 36 relative links, 0 bad`; local full gate on the change as committed next (`RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh`, run from the worktree with it staged): exit 0, ends `full-gate: all 11 steps passed`, step 11 warning only (no token); log `~/.hermes/cache/scratch/trust-redo-gate2.log`, outside the repository.
- 2026-12-16, the owner's run of the probe on the N150 (owner-run, not the agent's: Fedora live stick, OpenSSL 4.0.3; the agent cannot reach the N150). The output as the owner typed it back, committed unchanged as `docs/build-records/evidence/2026-12-16-household-trust-redo/n150-argon2-timing-owner-run.txt` (copied with `cp` from `/home/hermes/conductor/state/n150-argon2-timing-2026-12-16.txt`; `sha256sum` of both: `4fdc8f72415f06e7fbf2caa90eeb7ca43452e65c0f0fe1ba61d0885485036cf1`):

  ```text
  Owner ran argon2_timing.py (sha256 a0577684...ab37, from b11d677) on the N150 from a Fedora live stick, 2026-12-16; output as typed back by the owner:
  argon2id timing probe (Rikuri trust-model redo, section 11 R1)
  cpu: Intel(R) N150; cpus: 4; memory: 11.4 GiB
  kernel: 7.2.11-300.fc45.x86_64; OpenSSL 4.0.3 29 Sep 2026 (Library: OpenSSL 4.0.3 29 Sep 2026)
  argon2id 256 MiB, 3 passes, 1 lane, 1 thread:
    derivation 1: 0.992 s, peak memory 262 MiB, output as the crate's
    derivation 2: 0.926 s, peak memory 262 MiB, output as the crate's
    derivation 3: 0.887 s, peak memory 262 MiB, output as the crate's
    best 0.887 s, slowest 0.992 s
  argon2id 128 MiB, 3 passes, 1 lane, 1 thread:
    derivation 1: 0.455 s, peak memory 134 MiB, output as the crate's
    derivation 2: 0.441 s, peak memory 134 MiB, output as the crate's
    derivation 3: 0.452 s, peak memory 134 MiB, output as the crate's
    best 0.441 s, slowest 0.455 s
  done: send every line above back
  ```

  "output as the crate's" on all six lines means each derivation's output equalled the pinned crate's known answer (the probe prints FAILED otherwise). The crate estimate in §11 R1, computed with `awk` from this record's figures (agent server: crate 0.616 to 0.661 s and OpenSSL 0.857 s at 256 MiB; crate 0.292 to 0.305 s and OpenSSL 0.430 s at 128 MiB):

  ```text
  256 MiB: ratio 1.30 to 1.39; N150 crate estimate 0.638 to 0.765 s
  128 MiB: ratio 1.41 to 1.47; N150 crate estimate 0.299 to 0.323 s
  ```

  An estimate only: the ratio comes from another CPU (AMD EPYC 9354P) and another OpenSSL (3.5.5). Written into §11 R1, §11.11 question 1 and D32's row; the question itself stays the owner's.
- 2026-12-16, checks for this addition: `git diff --cached --check` clean; the link checker over the four changed or linked documents: `checked 37 relative links, 0 bad`; code fences in this record even (10). Local full gate (`RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh`, from the worktree, the change staged; log `~/.hermes/cache/scratch/trust-redo-gate3.log`, outside the repository): steps 1 to 7 passed; **step 8 failed**, exit 1: `npm_audit: FAIL GHSA-p4f5-76q4-ffq7 in vite: an advisory with no recorded exception`. That advisory ("Vite: Network-exposed development server permits remote code execution", critical, published 2026-12-16T17:26:37Z; first patched 8.3.7 for the 8.3 line, GitHub's advisory API) hits `ui/package-lock.json`'s `vite 8.3.5`, which this change does not touch: it fails every branch, `main` included, from its publication on. Steps 9 to 11 did not run. Not fixed here (outside this docs-only task's scope); it is its own routine task (bump vite in `ui/`'s lock, or the owner records an exception). CI's `Full gate (Ubuntu)` on this head is expected to fail at the same step until then.
- 2026-12-17, `origin/main` merged in (merge commit `de3e911`, no rebase, no force push) so the gate's npm audit sees vite 8.3.7 from PR #227; CI's `Full gate (Ubuntu)` on `10f8c2b` had failed only there (run 49912581824: `npm_audit: FAIL GHSA-p4f5-76q4-ffq7 in vite`). One conflict, in `household-https-plan.md` §8 row 4: `main` had changed only that row (PR #228's follow-up sentence, verified with `git diff <merge-base> origin/main -- docs/architecture/household-https-plan.md`: 1 line). Resolved as this branch's row (task 4 merged) plus `main`'s follow-up sentence, its status changed from "in PR #228" to merged (PR #228 merged 2026-12-17T17:14:56Z, merge commit `8e63949`, read with `gh pr view 228`). No other text of this proposal changed; the proposal's content under review is the same as at `10f8c2b`.
- 2026-12-17, repair 2 checks (on the working tree before the local commit): `git diff --check` clean; `safe-run.sh python3 scripts/quality/repo_hygiene.py` exit 0 (`SAFE_RUN_ALLOW_NO_NAMESPACE=1`); code fences in this record even (10); the repair adds no Markdown link or anchor (the scratch link checker was pruned from scratch, so links were not re-run; the changed lines were read for links); D32 still 5 `|` outside code spans. The local full gate was not run for this unpushed docs repair; CI runs it if the owner has it pushed.
- 2026-12-17, the owner chose option 1: `gh pr view 226` read `state OPEN`, head `c53d9b46e`, before the push; repair commit `78f67d2` pushed unchanged together with this record update. Checks and CI for the new head follow below.
- 2026-12-17, local full gate on `62c13b0` (the pushed repair plus this record's Intent and Status update): `RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh` from the worktree, exit 0, `full-gate: all 11 steps passed` (step 11 only warned: no token to read the advisory audit); log `~/.hermes/cache/scratch/trust-redo-gate5.log`, outside the repository. This line is the only change after it. CI's `Full gate (Ubuntu)` on the pushed head is the reference run; read it on the PR.
- 2026-12-17, the owner-directed repair of review 3's I1 (commit `6baa28b`): `git diff --check` clean; `safe-run.sh python3 scripts/quality/repo_hygiene.py` exit 0 (`SAFE_RUN_ALLOW_NO_NAMESPACE=1`); the repair adds no Markdown link or anchor (the changed lines were read for links); D32's row unchanged. Local full gate on `6baa28b`: `RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh` from the worktree, exit 0, `full-gate: all 11 steps passed` (step 11 only warned: no token); log `~/.hermes/cache/scratch/trust-redo-gate6.log`, outside the repository. This line is the only change after it. `gh pr view 226` read `state OPEN`, head `78b005c`, before the push. CI's `Full gate (Ubuntu)` on the pushed head is the reference run.
