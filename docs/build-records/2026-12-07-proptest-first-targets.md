# Build Record — property tests (proptest) for the threat model's first targets

| | |
|---|---|
| **Date** | 2026-12-07 |
| **Author / session** | Claude (Opus 5.5), unattended Hermes conductor session (build phase) on the owner's agent server `srv2208811` |
| **Branch** | `stage1/proptest-first-targets`, from `main` at `630dbb1`; worktree `/home/hermes/wt/rikurinode-proptest` |
| **Commits** | see the evidence log |
| **Status** | In progress |
| **Change type** | new third-party dev-dependency (`proptest`), tests only in `control-plane`; no shipped code changes |

## Intent: the owner's words

- Owner, 2026-11-30 (`docs/build-records/2026-11-30-adversarial-testing-plan.md`): "Both: seeded property tests (proptest) in the gate on every PR, plus coverage-guided cargo-fuzz runs weekly in a scheduled workflow". Recorded in `docs/security/THREAT_MODEL.md` §6, "Adversarial testing: fuzzing and red-team passes".
- Owner, 2026-12-06 (conductor standing directive 3): approved the new dependencies `proptest` (property tests on every PR) and `cargo-fuzz` (weekly fuzz runs) for the threat model's first targets; a high-risk/control change, the owner merges.

## What exists

- `THREAT_MODEL.md` §6 names the first targets and the properties: no panic on any input; bounded time and memory; invalid input refused with a typed error; a round trip where an encoder exists; a fixed case count and seed so the gate stays deterministic.
- No `proptest` in `control-plane/Cargo.lock`; no property test anywhere in the tree.

## Task Contract

1. **Outcome:** every parser the threat model lists as a first target is exercised on every pull request by seeded property tests, so a panic, an unbounded loop or a wrong acceptance on hostile input fails the gate.
2. **Scope:** high-risk (a new third-party dependency, owner-approved 2026-12-06; tests of authentication code). Files: `control-plane/Cargo.toml`, `control-plane/crates/rikuri-control/Cargo.toml`, `control-plane/Cargo.lock`, `control-plane/deny.toml` only if cargo-deny needs a dated exception for the new tree, the `#[cfg(test)]` modules of the target files under `control-plane/crates/rikuri-control/src/`, one shared test helper for the seeded configuration, `THREAT_MODEL.md` §6's status line, and this record. **Not included:** the `cargo-fuzz` crate and the weekly workflow (the next task of directive 3), any change to shipped code, to `full-gate.sh`, CI or the other controls.
3. **Done when:**
   - each first target has at least one property beside its unit tests, run by the gate's `cargo test` with a fixed seed and case count and no files written (failure persistence off);
   - each property is shown to catch a planted defect (a hand mutant through `mutate.sh`), output in the evidence log;
   - the local gate's steps this host can run pass (`cargo fmt --check`, clippy with warnings as errors, `cargo test` through `safe-run.sh`, `cargo deny`), and `Full gate (Ubuntu)` is green on the PR's head; one verifier pass with no open Important finding.
4. **Authority:** the files above; crates.io for the new crates; commit, push this branch, a draft PR. The owner merges (new dependency, high-risk). The independent check is required and is run by the conductor, not by this session.
5. **Limits:** one task; at most two repair cycles and two review rounds. Time budget: the conductor's 90 minutes for this session.

## Adoption check: proptest (AGENTS.md §2)

(filled in below as it is done)

## Evidence log
