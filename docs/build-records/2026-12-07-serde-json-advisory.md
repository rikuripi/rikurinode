# Build Record — serde_json 1.0.154 → 1.0.157 (RUSTSEC-2026-0649)

| | |
|---|---|
| **Date** | 2026-12-07 |
| **Author / session** | Claude (Opus 5.5), interactive Hermes session on the owner's agent server `srv2208811`, at the owner's request ("do the fix") |
| **Branch** | `chore/serde-json-bump`, from `main` at `1760616`; worktree `/home/hermes/wt/rikurinode-serde-json-bump` |
| **Change type** | dependency version bump (no code), routine |

## Task Contract

1. **Outcome:** `cargo deny check advisories` passes again. It began failing on every PR and on main when RUSTSEC-2026-0649 ("Deserializing RawValue from Map skips JSON validation") was published against serde_json 1.0.154, after main's last green run (07:08Z).
2. **Scope:** routine. Files: `control-plane/Cargo.toml` (workspace pin `=1.0.154` → `=1.0.157`) and `control-plane/Cargo.lock` (serde_json only). No new dependency, no code, no control change.
3. **Done when:** `Full gate (Ubuntu)` is green on the head commit.
4. **Authority:** the owner's instruction in this session; branch, commit, push, PR.

## Verification

- `cargo update -p serde_json --precise 1.0.157`: only serde_json moved in the lock. 1.0.157 is the newest release on the crates.io index today.
- `cargo deny --locked check` locally: advisories ok, bans ok, licenses ok, sources ok.
- Clippy and tests not run locally: the UI build needs Docker, which this server cannot use. CI runs them.

## Revert

Revert the merge commit.
