# Build Record — the yanked pin-project-lite 0.2.17 replaced by 0.2.19

| | |
|---|---|
| **Date** | 2026-12-04 |
| **Author / session** | Hermes agent (Claude Opus 5.5), owner's Hermes chat, on `srv2208811` (no live node) |
| **Branch** | `fix/pin-project-lite-yanked`, from `main` at `a5db18e`; worktree `/home/hermes/wt/rn-pin-yank` |
| **Commits** | (filled at close-out) |
| **Status** | IN PROGRESS |
| **Change type** | fix (dependency lock) |

## Task Contract

1. **Outcome:** the full gate's step 10 (`cargo deny check`) passes again on `main` and on every pull request, so #186's fixes can merge.
2. **Scope:** routine: `control-plane/Cargo.lock` only, `pin-project-lite` 0.2.17 → 0.2.19 (a transitive dependency already in the lock; no new crate, no manifest change), and this record. **Not included:** any other crate update.
3. **Done when:** the lockfile diff is that one package's version and checksum; `cargo deny check` passes locally; the Rust tests pass under `safe-run.sh`; `Full gate (Ubuntu)` passes on the PR.
4. **Authority:** this record and the lockfile; commit, push, PR; the agent merges if every condition of AGENTS.md §6 holds (routine; no new dependency).
5. **Limits:** one task; two repair cycles, two review rounds.

## Why

Found while verifying `stage1/clock-fail-closed` (#186 H6), on an unchanged lockfile:

```
$ scripts/cargo.sh deny --manifest-path control-plane/Cargo.toml --locked check
error[yanked]: detected yanked crate (try `cargo update -p pin-project-lite`)
48 │ pin-project-lite 0.2.17 registry+https://github.com/rust-lang/crates.io-index
advisories FAILED, bans ok, licenses ok, sources ok
```

0.2.17 and 0.2.18 are yanked; 0.2.19 is the first later version that is not. The same repair was inspected and verified in Rikuri-PI on 2026-12-03 (rikuripi/Rikuri-PI#50, merged): Apache-2.0 OR MIT unchanged, no build script, proc-macro or new dependency; the source diff only tightens the macro's checks. The checksum here, `f120c8d5021b34abd2f2ffd7ee96687cbcd6c54a3e68d86b6169f4a5cd480ffe`, is the one verified there.

## Evidence log

```
scripts/cargo.sh update --manifest-path control-plane/Cargo.toml -p pin-project-lite --precise 0.2.19
  -> Updating pin-project-lite v0.2.17 -> v0.2.19
git diff --stat -> control-plane/Cargo.lock | 4 ++-- (version and checksum of pin-project-lite only)
scripts/cargo.sh deny --manifest-path control-plane/Cargo.toml --locked check
  -> advisories ok, bans ok, licenses ok, sources ok
SAFE_RUN_ALLOW_NO_NAMESPACE=1 scripts/quality/safe-run.sh scripts/cargo.sh test --workspace --locked --offline --manifest-path control-plane/Cargo.toml
  -> 255 passed, 0 failed
```
