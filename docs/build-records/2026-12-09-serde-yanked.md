# Build Record — the yanked serde 1.0.229 (serde, serde_core, serde_derive) replaced by 1.0.230

| | |
|---|---|
| **Date** | 2026-12-09 |
| **Author / session** | Hermes agent (Claude Opus 5.5), unattended under the Hermes conductor, on `srv2208811` (no live node) |
| **Branch** | `fix/serde-yanked`, from `main` at `74263b4`; worktree `/home/hermes/wt/rikurinode-serde-yanked` |
| **Status** | Ready for review: local full gate passed at `61ed513`; waiting for `Full gate (Ubuntu)` on the PR |
| **Change type** | fix (dependency lock), routine |

## Task Contract

1. **Outcome:** the full gate's step 10 (`cargo deny check`) passes again on `main` and on every pull request, so #210 (the owner-approved B1 correction) can get a green `Full gate (Ubuntu)`.
2. **Scope:** routine. `control-plane/Cargo.toml` (workspace pin `=1.0.229` → `=1.0.230`, as for serde_json in `2026-12-07-serde-json-advisory.md`) and `control-plane/Cargo.lock` (serde, serde_core, serde_derive only: three crates already in the lock, released together, no new crate). **Not included:** any other crate update, any code change.
3. **Done when:** the lock diff is exactly those three packages' version and checksum; `cargo deny check` passes on a fresh cache; the Rust tests pass under `safe-run.sh`; the local full gate passes; `Full gate (Ubuntu)` passes on the PR's head.
4. **Authority:** this record, the manifest pin and the lockfile; branch, commit, push, PR. The owner's 2026-12-08 instruction to retry #210 "after reading the failing step in the Full gate log" is what makes this task necessary: that step is this yank, and it fails on `main` too (CI run 48200952464). Precedent: `2026-12-04-pin-project-lite-yanked.md` (#187) and `2026-12-07-serde-json-advisory.md` (#198), both routine. The agent merges only if every condition of AGENTS.md §6 "Merge authority" holds; an independent check is not run by the builder (the conductor decides).
5. **Limits:** one task; two repair cycles, two review rounds.

## Why

`Full gate (Ubuntu)` on #210 (run 48202934078) and on `main` after #208's merge (run 48200952464) stop at step 10:

```
error[yanked]: detected yanked crate (try `cargo update -p serde`)
error[yanked]: detected yanked crate (try `cargo update -p serde_core`)
error[yanked]: detected yanked crate (try `cargo update -p serde_derive`)
advisories FAILED, bans ok, licenses ok, sources ok
```

Reproduced here on an unchanged tree with a fresh, task-owned cargo cache (`.cargo-home` absent before the run): `evidence/2026-12-09-serde-yanked/red-fresh-cache.json`.

## Source review (as data, before any build)

The crates.io sparse index (2026-12-09): 1.0.229 of all three is yanked; 1.0.230 is not. Archives fetched from `static.crates.io`; `sha256sum` matches the index checksum:

| crate | 1.0.229 (yanked) | 1.0.230 |
|---|---|---|
| serde | `4148590a…023e0ba` | `8437a8b4601ee770ce0c773480d21c760ee62f8fd64acfa662c4ab70a984f7a9` |
| serde_core | `67dca2c9…0942a48` | `10d1b8f4d9b0d838d1d99669695e4f1624eee663c864b8082bf19e9ee97d9d28` |
| serde_derive | `e7a5d712…8309348` | `b0ae7ca74a3d1f19b1f0505dd53c9be96d8f4b54175516764124da7422cfb85e` |

No absolute or `../` paths in any archive. `Cargo.toml` diffs: only `version`, the `=` pin between them, and `rust-version` 1.56 → 1.71 (our toolchain is far newer). No dependency or feature change, licence unchanged. `build.rs` (serde, serde_core): only removes the branches for compilers older than 1.71 (no new probes, no I/O). Source: inline format arguments, the old-compiler `cfg` paths removed, and serde_derive no longer emits the `#[automatically_derived]` attribute 1.0.229 added on two generated items.

## Evidence log

```
$ scripts/cargo.sh deny --manifest-path control-plane/Cargo.toml --locked check   # unchanged tree, fresh .cargo-home
error[yanked]: ... serde 1.0.229 / serde_core 1.0.229 / serde_derive 1.0.229
advisories FAILED, bans ok, licenses ok, sources ok   (exit 1)

# control-plane/Cargo.toml: serde "=1.0.229" -> "=1.0.230"
$ scripts/cargo.sh update --manifest-path control-plane/Cargo.toml -p serde --precise 1.0.230
    Updating serde v1.0.229 -> v1.0.230
    Updating serde_core v1.0.229 -> v1.0.230
    Updating serde_derive v1.0.229 -> v1.0.230

# both locks compared with tomllib, packages keyed by (name, version)
removed: serde, serde_core, serde_derive 1.0.229
added:   serde 1.0.230 8437a8b4…, serde_core 1.0.230 10d1b8f4…, serde_derive 1.0.230 b0ae7ca7… (the reviewed archives' checksums)
unchanged packages: 142, checksum changes among them: none

$ scripts/cargo.sh deny --manifest-path control-plane/Cargo.toml --locked check   # same cache
advisories ok, bans ok, licenses ok, sources ok

$ RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh   # at 61ed513, clean tree, this server
step 9: lib 302 passed, every test binary "test result: ok" (12), CI's smoke run "RESULT PASS 29/29 checks"
step 10: advisories ok, bans ok, licenses ok, sources ok
step 11: warning only (no token in this shell)
full-gate: all 11 steps passed   (exit 0)
```

The one `smoke: RESULT FAIL 1/1 … /ca.crt` line in step 9 is printed by the passing negative test `a_failed_smoke_run_exits_one`. `Full gate (Ubuntu)` on the PR is the reference run.
