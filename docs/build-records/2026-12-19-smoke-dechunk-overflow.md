# Build Record — smoke: refuse a chunk size near `usize::MAX` instead of panicking (#231)

| | |
|---|---|
| **Date** | 2026-12-19 |
| **Author / session** | Claude (Opus 5.5), unattended Hermes conductor session (build phase) on the owner's agent server `srv2208811` |
| **Branch** | `fix/smoke-dechunk-overflow`, from `main` at `e4b8af4`; worktree `/home/hermes/wt/rikurinode-smoke-dechunk` |
| **Commits** | (fill at close-out) |
| **Status** | IN PROGRESS |
| **Change type** | fix, routine |

## Task Contract

1. **Outcome:** the smoke run's answer reader refuses a hostile chunk size with a typed error ("a bad chunk size") instead of crashing, so a bad answer gives a FAIL report, never a panic; and its parser joins THREAT_MODEL.md §6's property-tested parsers.
2. **Scope:** routine (a test tool's parser; no route, key, listener or authority). Files: `control-plane/crates/rikuri-control/src/smoke.rs` (`dechunk`), a new integration test `tests/smoke_chunk.rs`, new property tests `src/properties/smoke.rs`, THREAT_MODEL.md §6's list of property-tested parsers, this record. Not included: the connection cap (#232, its own high-risk task); the owner's nit N1 on #230 (`image/drill/vm_drill.py` lost its execute bit): it is the drill harness, not the smoke parser, so outside this task's scope as the owner allowed ("else leave it"); CI calls it as `python3 -I image/drill/vm_drill.py`, so the mode has no effect there. Any other change to how answers are read (for example the line end after a chunk's data).
3. **Done when:** the issue's red test (kept as written) and a boundary test fail on `e4b8af4` and pass after the fix; the property tests pass; the smoke run against the real daemon passes; the local full gate passes; `Full gate (Ubuntu)` is green on the PR head; the conductor's verifier pass has no open Important finding.
4. **Authority:** the owner's answer of 2026-12-18 to the conductor: "2, fix both, before the drill ... #231 (smoke dechunk overflow): routine PR, the red-team report's red test first; the builder may merge it once GitHub's required checks including Independent verifier pass." Branch, commits, push, PR; the agent may merge under AGENTS.md §6. No network beyond GitHub and crates.io (none needed: no dependency change; `proptest` is already a dev dependency). Independent check: yes, the conductor's verifier run.
5. **Limits:** one task; at most two repair cycles and two review rounds; this session's 90-minute budget.

## The defect

`smoke::parse_answer` reads every answer the smoke run probes. With `Transfer-Encoding: chunked`, `dechunk` parses the size line as `usize` and then tests `rest.len() < size + 2` (`smoke.rs:163` on `e4b8af4`). A size of `fffffffffffffffe` or `ffffffffffffffff` overflows that sum: debug builds panic ("attempt to add with overflow"); release builds wrap and then panic on the out-of-range slice `&rest[..size]`. Found by the red-team pass on PR #226 (`~/reviews/rikurinode/redteam-pr226-b1dd713e7-glm-20261218T210129Z.md`, H6); issue #231.

**Root cause, as a class:** unchecked arithmetic on a length read from the wire before it is compared with the bytes held. **Sibling sweep** (every `+` on a parsed value in `smoke.rs`): `&raw[split + 4..]` and `&rest[end + 2..]` add to a position found inside the slice (at most its length minus 4 or 2), so they cannot overflow or overrun; Content-Length is compared as `rest.len() < len`, no sum; `page_assets`' `at + attr.len()` adds to a found position. Only the chunk size was affected.

## Fix

`size.checked_add(2)`: a size whose data and line end cannot be counted is refused as "a bad chunk size", the same refusal as any other unreadable size line; a countable size longer than the bytes held stays "the body ended inside a chunk".

## Evidence log

```
(filled as the work happens)
```
