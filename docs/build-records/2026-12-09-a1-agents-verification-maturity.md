# Build Record — A1: AGENTS.md "Verification by maturity" brought up to date after B0.3

| | |
|---|---|
| **Date** | 2026-12-09 |
| **Author / session** | Hermes builder (Claude), unattended under the conductor |
| **Branch** | `docs/a1-agents-maturity` (worktree `/home/hermes/wt/rikurinode-a1-agents-maturity`) |
| **Commits** | see the PR |
| **Status** | READY FOR THE OWNER'S MERGE: verifier PASS (round 1, no Important finding), `Full gate (Ubuntu)` green; high-risk rules change, the owner merges |
| **Change type** | documentation (agent rules) |

## Task Contract

1. **Outcome:** `AGENTS.md` says what the full gate really runs: the debt ratchet and the smoke run, both merged in B0.3, move from "Not yet part of it" into "Now".
2. **Scope:** `AGENTS.md` §7 "Verification by maturity" (two lines added under "Now", one line removed under "Not yet part of it") and this record. Authorized by the owner: A1 (2026-12-08: "Open a PR that edits AGENTS.md with exactly the wording proposed in the 'Please confirm' sections of docs/build-records/2026-12-07-b0-3-debt-ratchet.md and 2026-12-08-b0-3-smoke.md ... Rules change: the owner merges.") and 2026-12-09 ("A1 first: the owner set security.protected_instruction_files to false in the Hermes config for this task, so you may write AGENTS.md ... After the PR exists, report that so the owner can set the flag back to true."). Tier: **high-risk** (a change to the agent rules; AGENTS.md §6 puts "these rules" with the owner; BUILD-PROCEDURE "Risk tiers": when unsure, high-risk). **Not included:** any other wording in `AGENTS.md` (see "Noted for the backlog"); the Hermes config (the owner's, not touched); `CLAUDE.md` (it imports `AGENTS.md` and needs no change); B0.4 (held by the owner until this merges).
3. **Done when:** the diff to `AGENTS.md` is exactly the two records' proposed wording; `git diff --check` clean; every path the new lines name exists and each claim matches the gate (`full-gate.sh`); the local full gate passes; `Full gate (Ubuntu)` green on the PR.
4. **Authority:** the worktree above; git, `gh`, the local gate (Docker only through `scripts/quality/ui.sh`); push the task branch and open a draft PR. Independent check: the conductor's verifier pass (high-risk). No merge: the owner merges.
5. **Limits:** one task; two repair cycles, two review rounds; this session's 90 minutes.

## The wording, and how the two proposals combine

- From the debt ratchet record's "Please confirm": "in 'Now (stage 1 and B0), the full gate runs', after the hygiene line, add 'since B0.3 (2026-12-07), the debt ratchet in the hygiene step (`scripts/quality/debt_ratchet.py`): ten counts of known debt forms over tracked files, held to the floors in `scripts/quality/debt-ratchet.json`, which only fall (each is held to `origin/main`'s);' and change the last line to 'The smoke script comes with B0.3.'" Added verbatim after the hygiene line.
- From the smoke record's "Please confirm": add "since B0.3 (2026-12-08), the smoke run in step 9 (`scripts/quality/smoke.py --start`): the built control plane started on loopback inside `safe-run.sh`, every port, page and API answer probed by its content marker, and the running process's configuration echoed;" and in "Not yet part of it" delete "The smoke script and the debt ratchet come with B0.3." (that record says the ratchet's own wording is in its record). Added verbatim; the line is deleted.
- **Combined:** the ratchet record's "change the last line to 'The smoke script comes with B0.3.'" was written before the smoke run existed; the later smoke record supersedes it with the deletion, which is what the owner's directive (both records' wording together) gives. No new words were written.
- **Placement (accepted detail, no owner question):** the smoke record names no position inside "Now". The list follows the gate's steps loosely (hygiene, then the Rust steps, then the UI, then the last warning step), so the smoke line goes right after the Rust steps line, whose `cargo test` it follows in step 9. Moving it changes no meaning.

## Claims checked against the tree (origin/main `a60c63d`)

- Debt ratchet in the hygiene step: `full-gate.sh` step 4 runs `debt_ratchet.py . --base origin/main`; `debt-ratchet.json` holds ten counters (evidence log).
- Smoke run in step 9: `full-gate.sh` step 9 builds `rikuri-control-plane` and runs `safe-run.sh python3 scripts/quality/smoke.py --start ...` (evidence log).
- Dates: PR #200 (ratchet) merged 2026-12-07; PR #202 (smoke) merged 2026-12-08 (the two records' Status lines).

## Verification

- [x] `git diff --check origin/main`: clean (evidence log).
- [x] Paths named by the new lines exist; the step numbers match `full-gate.sh` (evidence log).
- [x] Local full gate: see the evidence log.
- [x] `Full gate (Ubuntu)` on the PR: pass at `8fdeb13` (https://github.com/rikuripi/rikurinode/actions/runs/48364060303); rechecked on the final head after this record's closeout commit (PR checks).
- [x] Verifier pass: PASS, round 1 (see "Independent check").

## Independent check

- Verifier (run by the conductor in its own process, `openai-codex/gpt-5.6-sol`), round 1 at `8fdeb1355853e5a4aaa6d9632ab5765f169330ba`: **PASS**, no Important finding. Report: `/home/hermes/reviews/rikurinode/pr213-8fdeb1355-r1.md` (outside git). Rounds used: 1 of 2; repair cycles used: 0 of 2.
- Mutation run: N/A (documentation only; the verifier definition requires it for high-risk code).
- Nit dispositions:
  - N1 (Scope does not name the full-gate evidence file): accepted. `evidence/2026-12-09-a1-agents-maturity/full-gate-89f9b93.out` is this record's own supporting evidence, covered by "this record"; the contract is not rewritten after the fact.
  - N2 (no explicit Plan section or "I will know this works when..." wording): accepted. "Done when" and "The wording, and how the two proposals combine" carry the acceptance test and the plan; restructuring a passed record adds nothing.
- After the verdict only this record changed (closeout commit); `AGENTS.md` is unchanged since the reviewed head.

## Noted for the backlog (not started)

- `scripts/quality/ui.sh:13` cites the nonexistent `AGENTS.md` heading "The live node." (verifier's note; predates this PR). A quality-script change, so a control task for the owner.
- `AGENTS.md` "On a host with no live node" still says `srv2208811` blocks user namespaces and gives the agent no Docker, so the gate stops at step 8; on 2026-12-07 the whole gate ran here (conductor note). A rules change for the owner.
- `control-plane/crates/rikuri-control/src/lib.rs:9` says "systemd, Podman, LND and bitcoind, with fakes, come with B0.3"; B0.3 delivered the smoke script and the debt ratchet instead. A code-comment fix, its own routine task.

## For the owner

- This PR exists, so the Hermes setting `security.protected_instruction_files` can be set back to `true` (the owner's 2026-12-09 instruction).

## Evidence log

- 2026-12-09: `git diff --check origin/main` → no output, exit 0; `git diff origin/main --stat` → `AGENTS.md | 3 ++-` (2 insertions, 1 deletion) before this record was added.
- 2026-12-09: `ls scripts/quality/debt_ratchet.py scripts/quality/debt-ratchet.json scripts/quality/smoke.py scripts/quality/safe-run.sh` → all four exist; `debt-ratchet.json` lists ten floors; `full-gate.sh` line 50 `step "4/11 repository hygiene: ... known debt forms held at their floors"` with line 53 `python3 scripts/quality/debt_ratchet.py --base origin/main .`; line 69 `step "9/11 Rust: ... then the smoke run against the built daemon"` with line 79 `scripts/quality/safe-run.sh python3 scripts/quality/smoke.py --start control-plane/target/debug/rikuri-control-plane`.
- 2026-12-09: local full gate at `89f9b93` (`RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh`, this server, all 11 steps run here, UI built in Docker by `ui.sh`): exit 0, `full-gate: all 11 steps passed`; step 4 `debt-ratchet: ok, 10 counters at their floors`; step 9 `smoke: RESULT PASS 29/29 checks` (the one `RESULT FAIL` line in step 9 is the daemon's unit test `a_failed_smoke_run_exits_one`, which passes); step 11 only warned (no token in this shell). Summary lines: `evidence/2026-12-09-a1-agents-maturity/full-gate-89f9b93.out`. CI stays the reference run.
