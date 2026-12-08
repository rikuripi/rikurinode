# Build Record — owner decisions D24 to D28: the engine, stages 4b and 6b, uptime, updates, weakened cryptography

| | |
|---|---|
| **Date** | 2026-12-08 |
| **Author / session** | Claude (Opus 5.5, Hermes desktop session on the VPS) for Henry Chen |
| **Branch** | `plan/owner-decisions-2026-12-08`, from `main` at `899404a`; worktree `/home/hermes/wt/rikurinode-decisions-1208` |
| **Commits** | `cfae41d` (change); close-out commit after the verifier |
| **Status** | DONE (awaiting the owner's merge) |
| **Change type** | plan change (owner decisions) |

## Intent: the owner's words

The decisions follow a gap report comparing the previous repository
(hchengit/rikurinode `cleanup/main`, f1fa8c31) with this one, written
outside the repository on 2026-12-08. The owner answered five questions
put in that report, on 2026-12-08:

- "1. Approve all four" — the response to a weakened algorithm: a threat-model
  row with review triggers; the CA moved from P-256 to P-384; `bc1q` receive
  addresses by default with reuse and xpub warnings; the stablecoin rail kept
  gated.
- "2. A new stage 4b right after LND, with Mempool after update."
- "3. Monthly 99.5% OK."
- "4. Now, using the report's recommendation." — date-based versions, stable
  plus an opt-in beta, security releases installed in a nightly window that
  the owner can turn off, everything else on the owner's tap.
- "5. Yes weekly watch of competitors, post-quantum and any security thread
  news. Provide recommendation to improve node for approval when needed." —
  run by the owner's assistant outside this repository; recorded here only as
  the threat model's intake source.

And on the engine, earlier the same day: "the current version would be
offering Bitcoin Core with option for choosing 84 mb transactions only",
corrected as "Yes, you're right about the 83 byte data, not 84 mb", and "I
believe we decided to keep the plumbing for Knots, it it ever gets a new
life." The report's §3.4 set out what would be recorded "unless you correct
me"; the owner did not correct it.

## Why now

- 2026-12-02: a joint statement by the White House cyber office, the NSA and
  CISA on "recent advances in cryptographic and cybersecurity capabilities";
  the NSA told national-security systems to move off elliptic curves other
  than P-384 and P-521. No algorithm named; "no immediate and widespread
  threat". Cryptographers (Valsorda, Schneier) read it as weakening 256-bit
  curves; unconfirmed (The Quantum State, 2026-12-04).
- 2026-12-03: nine Bitcoin Core contributors made post-quantum signatures
  their top priority, with proposals by the end of January 2027 (Bitcoin
  Optech #434, 2026-12-04).
- The node's CA is ECDSA P-256 today: `PKCS_ECDSA_P256_SHA256` in
  `control-plane/crates/rikuri-control/src/tls.rs` (lines 19, 232, 284, 314,
  334 at `899404a`).
- Nothing in the plans placed Electrs, wallet connections or the explorer in
  a stage (§5's table: "later, after the core"), set an uptime target, or said
  what an update looks like to the owner.

## Task Contract

1. **Outcome:** the platform plan, the threat model and the agent payments
   plan carry decisions D24 to D28 as the owner gave them, with stages 4b
   and 6b in both stage tables.
2. **Scope:** high-risk (updates, a security boundary, wallet defaults;
   BUILD-PROCEDURE, "Risk tiers"). Documentation only.
   - `docs/architecture/platform-plan.md`: §7 rows D24 to D28; §8 rows 4b
     and 6b; §5's table (Electrs 4b, explorer 6b); the one-page order of
     work.
   - `docs/security/THREAT_MODEL.md`: §4 row T27; §5 rows 4b and 6b; §6 a
     source row for cryptography and post-quantum news.
   - `docs/architecture/agent-payments-and-marketplace-plan.md`: E7 gains
     the post-quantum condition.
   - **Not included:** the code for D28 part 2 (the CA on P-384), a
     high-risk task of its own in stage 1's identity code; the uptime
     measurement (stage 7); the competitor watch itself (outside the
     repository); the README; Bitcoin Core's starting version in §5 (31.1;
     32.0 has since shipped, re-checked when stage 2 begins, as §5 says).
3. **Done when:** link and citation checks; every new row has the same
   column count as its table; `git diff --check` clean; CI's full gate on
   the PR; one verifier pass (high-risk).
4. **Authority:** these three files and this record; commit, push this
   branch and a draft PR. The owner merges.
5. **Limits:** one task; two repair cycles; two review rounds.

## Plan

- [x] Task Contract with its tier (high-risk, documentation only), above.
- [x] Blast radius: three plan documents; no code, data, funds or keys; reversible by a later decision.
- [x] Characterized before changing: §5 placed Electrs and the explorer "later, after the core"; no D24 or later existed; T26 was the last threat; E7 had no post-quantum condition; the CA's curve read from `tls.rs`.
- [x] I will know this works when every one of the owner's five answers, and the engine choice, appears as a dated decision quoting the owner, stages 4b and 6b appear in both stage tables with a drill and a security slice, every new row matches its table's columns, and CI's full gate and one verifier pass are green.
- [x] Files and order: platform plan, then the threat model, then E7, then this record. Riskiest step: a table row with the wrong column count, which would break the rendered table; checked by script.

## Evidence log

### Change

- `platform-plan.md`: D24 (Core only, the 83-byte card, its two honesty
  rules, restart-to-apply shown, Knots dormant with its three kept lessons);
  D25 (4b, 6b); D26 (99.5 %, measured from observed state, the budget rule);
  D27 (versions, channels, notice, nightly security installs, never a
  migration by itself, no update on battery); D28 (four parts). Stage rows
  4b and 6b in §8; §5's table; the order of work.
- `THREAT_MODEL.md`: T27; §5 rows 4b and 6b; the §6 source row with its
  triggers.
- `agent-payments-and-marketplace-plan.md`: E7's last cell.
- **Checks:** column counts per row equal their table's header (a script
  counting `|`: platform plan §7 rows 5, §8 rows 5; threat model §4 rows 7,
  §5 rows 6); `git diff --check` clean; the cited requirement IDs (EVID-05,
  PLAT-04, UPG-11, G11) exist in the lessons register.

### CI on `cfae41d`: Pass

- `Full gate (Ubuntu)`: [run 48142867984](https://github.com/rikuripi/rikurinode/actions/runs/48142867984), passed in 4 m 50 s. The OS image jobs skipped by their path filter (no image change).

### The verifier, round 1 at `cfae41d` (GPT-5.6): PASS

- Report: `~/reviews/rikurinode/pr204-cfae41da2-r1.md` (outside git), posted on #204. Important: none.
- Nits, fixed in the close-out commit: (1) the record lacked a Plan section and its acceptance line, and its close-out: added here; (2) D24's and D28's outside sources were not in the platform plan's §9: added, with links; the NSA page refused the verifier's fetch (HTTP 403), so it is cited beside the CISA copy of the joint statement; (3) a missing period in E7's cell: fixed.
- The close-out changes only wording, sources and this record; no decision changed, so no second round.

## Outcome

- **Outcome:** decisions D24 to D28 and T27 recorded; stages 4b and 6b in both stage tables.
- **Evidence:** full gate green on `cfae41d`; verifier PASS round 1; nits fixed in place.
- **Safety:** documentation only; no funds, keys, data or node touched.
- **Status:** DONE, awaiting the owner's merge (high-risk).
- **Next:** D28 part 2, the node's CA and certificates on P-384, a high-risk task in stage 1's identity code (not started).
