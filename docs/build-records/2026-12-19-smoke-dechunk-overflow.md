# Build Record — smoke: refuse a chunk size near `usize::MAX` instead of panicking (#231)

| | |
|---|---|
| **Date** | 2026-12-19 |
| **Author / session** | Claude (Opus 5.5), unattended Hermes conductor session (build phase) on the owner's agent server `srv2208811` |
| **Branch** | `fix/smoke-dechunk-overflow`, from `main` at `e4b8af4`; worktree `/home/hermes/wt/rikurinode-smoke-dechunk` |
| **Commits** | `d2a5585` red tests; `77975d6` the fix; `b31f176` and the next commit: this record and THREAT_MODEL.md §6 |
| **Status** | COMPLETE. Merged (PR #233, 2026-12-19T01:11:13Z, merge commit `30898c2`) at the reviewed head `d9f6fcc`: verifier round 1 PASS and `Full gate (Ubuntu)` green there. The merge landed two seconds before this record's closeout commit, so the closeout below reached `main` through the follow-up closeout PR ([`2026-12-19-closeout-230-233.md`](2026-12-19-closeout-230-233.md)) |
| **Change type** | fix, routine |

## Task Contract

1. **Outcome:** the smoke run's answer reader refuses a hostile chunk size with a typed error ("a bad chunk size") instead of crashing, so a bad answer gives a FAIL report, never a panic; and its parser joins THREAT_MODEL.md §6's property-tested parsers.
2. **Scope:** routine (a test tool's parser; no route, key, listener or authority). Files: `control-plane/crates/rikuri-control/src/smoke.rs` (`dechunk`), a new integration test `tests/smoke_chunk.rs`, new property tests `src/properties/smoke.rs`, THREAT_MODEL.md §6's list of property-tested parsers, this record. Not included: the connection cap (#232, its own high-risk task); the owner's nit N1 on #230 (`image/drill/vm_drill.py` lost its execute bit): it is the drill harness, not the smoke parser, so outside this task's scope as the owner allowed ("else leave it"); CI calls it as `python3 -I image/drill/vm_drill.py`, so the mode has no effect there. Any other change to how answers are read (for example the line end after a chunk's data).
3. **Done when:** the issue's red test (kept as written) and a boundary test fail on `e4b8af4` and pass after the fix; the property tests pass; the smoke run against the real daemon passes; the local full gate passes; `Full gate (Ubuntu)` is green on the PR head; the conductor's verifier pass has no open Important finding.
4. **Authority:** the owner's answer of 2026-12-18 to the conductor: "2, fix both, before the drill ... #231 (smoke dechunk overflow): routine PR, the red-team report's red test first; the builder may merge it once GitHub's required checks including Independent verifier pass." Branch, commits, push, PR; the agent may merge under AGENTS.md §6. No network beyond GitHub and crates.io (none needed: no dependency change; `proptest` is already a dev dependency). Independent check: yes, the conductor's verifier run.
5. **Limits:** one task; at most two repair cycles and two review rounds; this session's 90-minute budget.

## Plan

Added at closeout for the verifier's nit (the template's Plan section); it restates the plan the work followed, nothing new.

- **The change in one sentence:** `dechunk` counts a chunk's data and line end with `checked_add`, refusing an uncountable size as "a bad chunk size".
- **Blast radius:** one function of the smoke run's answer reader (a test tool run by `rikuri-smoke.timer` and the gate); no route, listener, key, funds, data or authority path; nothing irreversible.
- **Current behaviour characterized first:** the red commit `d2a5585` and the old binary's run against a hostile answerer (evidence log): a panic, debug and release.
- **Files and order:** red tests (`tests/smoke_chunk.rs`, `src/properties/smoke.rs`) committed first; then the fix in `src/smoke.rs`; then THREAT_MODEL.md §6 and this record.
- **Risks:** a fix that also changed how countable sizes are read; the boundary test pins `usize::MAX - 2` as still countable.
- **I will know this works when:** the red tests fail on `d2a5585` and pass after the fix, the hand mutants are caught, the real `smoke` subcommand reports FAIL (not a panic) against the hostile answerer, and the full gate passes locally and in CI.

## The defect

`smoke::parse_answer` reads every answer the smoke run probes. With `Transfer-Encoding: chunked`, `dechunk` parses the size line as `usize` and then tests `rest.len() < size + 2` (`smoke.rs:163` on `e4b8af4`). A size of `fffffffffffffffe` or `ffffffffffffffff` overflows that sum: debug builds panic ("attempt to add with overflow"); release builds wrap and then panic on the out-of-range slice `&rest[..size]`. Found by the red-team pass on PR #226 (`~/reviews/rikurinode/redteam-pr226-b1dd713e7-glm-20261218T210129Z.md`, H6); issue #231.

**Root cause, as a class:** unchecked arithmetic on a length read from the wire before it is compared with the bytes held. **Sibling sweep** (every `+` on a parsed value in `smoke.rs`): `&raw[split + 4..]` and `&rest[end + 2..]` add to a position found inside the slice (at most its length minus 4 or 2), so they cannot overflow or overrun; Content-Length is compared as `rest.len() < len`, no sum; `page_assets`' `at + attr.len()` adds to a found position. Only the chunk size was affected.

## Fix

`size.checked_add(2)`: a size whose data and line end cannot be counted is refused as "a bad chunk size", the same refusal as any other unreadable size line; a countable size longer than the bytes held stays "the body ended inside a chunk".

## Verification

- **Red, seen failing on `d2a5585`** (the red commit: tests only, `smoke.rs` unchanged but for the property module's two-line `#[path]` include): the issue's test and the boundary test fail with the panic at `smoke.rs:163:25` ("attempt to add with overflow"); the property `any_chunked_body_is_read_or_refused_without_a_panic` fails on the same line (proptest shrinks to a size line of `f`s). The other two properties pass on the old code: they hold for it already and stay as regression guards.
- **Green on `77975d6`** (the fix): both integration tests and all 24 `smoke::` library tests pass, the three properties among them (512 cases each, fixed seed `crate::prop::SEED`).
- **Boundary pinned:** `fffffffffffffffd` + 2 is exactly `usize::MAX`, countable, so it stays "the body ended inside a chunk"; `fffffffffffffffe` and `ffffffffffffffff` are "a bad chunk size".
- **Hand mutants** (`mutate.sh`, each run against both test targets through a strict wrapper that counts only `test result: FAILED`, so a compile error would show as SURVIVED): all six CAUGHT, none failed to compile.
  - M1 `checked_add(2)` → `checked_add(1)`: the boundary test (`fffffffffffffffe` no longer overflows).
  - M2 `checked_add(2)` → `checked_add(3)`: the boundary test (`fffffffffffffffd` now overflows).
  - M3 overflow → `unwrap_or(0)`: the issue's test (the slice then panics).
  - M4 `rest.len() < whole` → `<=`: the existing unit test `a_chunk_needs_its_whole_data_and_line_end` (an exact last chunk).
  - M5 the overflow's message → "the body ended inside a chunk": the boundary test.
  - M6 `checked_add` → `saturating_add`: the boundary test.
- **Through the real entry point:** `rikuri-control-plane smoke` (the subcommand the image's `rikuri-smoke.timer` runs), with `RIKURI_HTTP_LISTEN` pointed at a hostile loopback answerer that sends `Transfer-Encoding: chunked` and the size line `fffffffffffffffe` to every request. Old binary built from `d2a5585`, new from `77975d6`, both debug and release. Output in the evidence log: the old binary panics (exit 101; release: "range end index 18446744073709551614 out of range", as the issue predicted), the new one reports `smoke: RESULT FAIL 1/1 checks failed` naming "a bad chunk size" (exit 1).

## Evidence log

```
$ safe-run.sh scripts/cargo.sh test --locked --offline -p rikuri-control --test smoke_chunk    # on d2a5585 (red)
test tests::a_huge_chunk_size_is_refused_not_a_panic ... FAILED
test tests::a_size_past_counting_is_a_bad_chunk_size_and_the_last_countable_is_short ... FAILED
thread 'tests::a_huge_chunk_size_is_refused_not_a_panic' (1889) panicked at crates/rikuri-control/src/smoke.rs:163:25:
test result: FAILED. 0 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
exit=101

$ safe-run.sh scripts/cargo.sh test --locked --offline -p rikuri-control --lib smoke::        # on d2a5585 (red)
test smoke::properties::a_body_sent_in_chunks_reads_back ... ok
test smoke::properties::any_chunked_body_is_read_or_refused_without_a_panic ... FAILED
test smoke::properties::any_bytes_are_read_or_refused_without_a_panic ... ok
thread 'smoke::properties::any_chunked_body_is_read_or_refused_without_a_panic' (284) panicked at crates/rikuri-control/src/smoke.rs:163:25:
test result: FAILED. 23 passed; 1 failed; 0 ignored; 0 measured; 347 filtered out; finished in 0.16s
exit=101

$ (the same two commands on 77975d6, green)
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 24 passed; 0 failed; 0 ignored; 0 measured; 347 filtered out; finished in 0.20s

$ bash mutants231.sh    # hand mutants of 77975d6's fix
M1 checked_add(2) -> checked_add(1): CAUGHT
M2 checked_add(2) -> checked_add(3): CAUGHT
M3 overflow -> 0: CAUGHT
M4 < -> <=: CAUGHT
M5 overflow message: CAUGHT
M6 saturating: CAUGHT

$ RIKURI_STATE_DIR=$D/state RIKURI_LISTEN=127.0.0.1:18232 RIKURI_HTTP_LISTEN=127.0.0.1:18231 <bin> smoke
  # 127.0.0.1:18231: a hostile answerer, size line fffffffffffffffe, chunked
== red d2a5585 (debug): d4e1be85baa8acdf
thread 'main' (3500810) panicked at crates/rikuri-control/src/smoke.rs:163:25:
attempt to add with overflow
exit=101
== fixed 77975d6 (debug): b94d07ee73882584
FAIL plain 127.0.0.1:18231 /ca.crt serves one PEM CA certificate: a bad chunk size
smoke: RESULT FAIL 1/1 checks failed: plain 127.0.0.1:18231 /ca.crt serves one PEM CA certificate
exit=1
== red d2a5585 (release): da6b99acb9df1fd1
thread 'main' (3502978) panicked at crates/rikuri-control/src/smoke.rs:166:37:
range end index 18446744073709551614 out of range for slice of length 5
exit=101
== fixed 77975d6 (release): c00d6254d7bb41aa
FAIL plain 127.0.0.1:18231 /ca.crt serves one PEM CA certificate: a bad chunk size
smoke: RESULT FAIL 1/1 checks failed: plain 127.0.0.1:18231 /ca.crt serves one PEM CA certificate
exit=1
```

(The hex after each label is the first 16 characters of the binary's sha256, to show four different builds ran.)

**Local full gate** on `b31f176` (this record's text then edited, nothing else): `RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh` on `srv2208811` (Docker and user namespaces available), exit 0, all 11 steps ran here:

```
debt-ratchet: ok, 10 counters at their floors
smoke: RESULT PASS 29/29 checks
full-gate: all 11 steps passed
gate exit=0
```

Step 9's Rust test results summed: 493 passed, 0 failed. Its one `smoke: RESULT FAIL` line comes from an existing negative test (a smoke run with nothing listening, which must fail), not a finding. CI's `Full gate (Ubuntu)` stays the reference run.

## Independent verification

- **Round 1: PASS** at `d9f6fcccf6d36ba6765808aec912f2d956e02407` (base `e4b8af4`), reviewer `openai-codex/gpt-5.6-sol` through `run-verifier.sh`; report `~/reviews/rikurinode/pr233-d9f6fcccf-r1.md` (outside git). No Important findings. It reproduced the red run on `d2a5585` in its own worktree, confirmed the tests were not changed after the red commit, and ran the fixed binary against its own hostile answerer (FAIL report, no panic).
- **CI on the reviewed head:** `Full gate (Ubuntu)` pass (https://github.com/rikuripi/rikurinode/actions/runs/50419194319/job/155564920749); `Rust mutants (changed lines)` pass (https://github.com/rikuripi/rikurinode/actions/runs/50419194612/job/155565790822); the image, installer and VM rollback drill jobs pass.
- **Nit, disposition:** "The Build Record does not contain the template's Plan section or the explicit 'I will know this works when' line." Fixed in the closeout commit: the Plan section above, restating the plan the work followed.
- **Rounds used:** one review round of two; no repair cycle. The closeout commit changes only this record. PR #233 was merged at the reviewed head `d9f6fcc` before this closeout commit was pushed to it, so the closeout reached `main` through a follow-up PR (see Status); no code changed after the review.
