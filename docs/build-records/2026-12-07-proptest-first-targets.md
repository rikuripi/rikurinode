# Build Record — property tests (proptest) for the threat model's first targets

| | |
|---|---|
| **Date** | 2026-12-07 |
| **Author / session** | Claude (Opus 5.5), unattended Hermes conductor session (build phase) on the owner's agent server `srv2208811` |
| **Branch** | `stage1/proptest-first-targets`, from `main` at `630dbb1`; worktree `/home/hermes/wt/rikurinode-proptest` |
| **Commits** | see the evidence log |
| **Status** | Built; PR open as a draft; waiting for CI, the verifier and the owner's merge (new dependency, high-risk) |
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

- **Source and provenance:** crates.io, `proptest` 1.12.0 (published 2026-10-10, sha256 `b8530004ccb15eae51c7e40009fbe317f341f804db54dc033eec1c50be28cfa0`, recorded in `Cargo.lock`), repository github.com/proptest-rs/proptest. Pinned `=1.12.0` like every direct dependency.
- **Licence:** MIT OR Apache-2.0 (proptest and each new crate below); cargo-deny's licence check passes with no new allowance.
- **Maintenance:** releases 1.11.0 (2026-03-24) and 1.12.0 (2026-10-10); the most-used property-testing crate in Rust (22 M downloads of 1.12.0 alone, crates.io).
- **Features:** `default-features = false, features = ["std"]`. Off: `fork` and `timeout` (rusty-fork, tempfile: a test forks a child process), `bit-set`, `attr-macro`, `hardware-rng`. `std` is kept because its runner catches a panic in a case and shrinks the input to a minimal one; without it (`alloc` + `no_std`, tried) a panic ends the test with the raw input and the crate also needs `libm`.
- **Dependency tree, new to `Cargo.lock`, dev-only (never in the shipped binary):** `proptest` 1.12.0, `bitflags` 2.13.2, `chacha20` 0.10.2, `core_detect` 1.0.0, `getrandom` 0.4.3, `rand` 0.10.4, `rand_core` 0.10.1, `rand_xorshift` 0.5.0, `unarray` 0.1.4, and `r-efi` 6.0.0 (UEFI targets only; outside the two targets cargo-deny audits). `regex-syntax` 0.8.11, `num-traits` 0.2.19 and `cpufeatures` 0.3.1 were already locked.
- **Side effects:** only `getrandom` 0.4.3 has a build script; it reads `CARGO_CFG_SANITIZE` and sets one cfg for memory-sanitizer builds (read in full). No other build script. At run time proptest writes failure files by default (`proptest-regressions/`): `failure_persistence: None` in `crate::prop::config` turns that off. Its `Config::default()` reads `PROPTEST_*` variables; the case count, seed, RNG algorithm and persistence are set explicitly, so those four ignore the environment.
- **Two versions of `getrandom`:** ring 0.17.14 uses 0.2.17, rand 0.10 uses 0.4.3. `cargo deny check` passes with both locked (observed, below), so no `deny.toml` change was made; a skip entry was tried first and cargo-deny reported it as unmatched, so it was removed. Not established in this session: which cargo-deny rule lets the dev-only duplicate through (likely `multiple-versions-include-dev`, whose default is to not count dev-only duplicates; unverified here).

## What was built

- `control-plane/crates/rikuri-control/src/prop.rs` (test-only module): the one configuration of every property test: seed `0x5249_4b55_5249_0001`, ChaCha, 512 cases for the cheap parsers, no failure file; `timed` for the bounded-time property (1 s per case, against parsers that answer in microseconds). Two tests of its own: the configuration is seeded and writes nothing; two runs draw the same inputs.
- `control-plane/crates/rikuri-control/src/properties/<module>.rs`, one file per target module, declared at the end of each module as `#[cfg(test)] #[path = "properties/<module>.rs"] mod properties;` so each sees its module's private items, as an inline test module does:
  - `hostname`: `parse_message` judges any bytes, any plausible header, and any well-formed header fields (each prefix too) without a panic, within the time bound, never taking more than it was given or `MAX_MESSAGE`, refusing only with `BusError::Protocol`; a header claiming more than the limit is refused at once; round trip: `hello`, `set_static_hostname_call` and `resolve_hostname_call` read back whole with their serial, and every strict prefix is incomplete. `NodeName::parse` against an independent statement of its rule, and a name round-trips through a hostname file.
  - `names`: `from_list`/`host_allowed`/`origin_allowed` on any text without a panic; an admitted origin is `https://` plus an admitted host and nothing else; an allowed name followed by anything but a port is refused (the prefix-match attack); any port is admitted, `http://` never.
  - `claim`: `normalize` strips dashes and spaces, upper-cases, is idempotent, and dashes or spaces anywhere leave a code unchanged; `attempt` (6 cases: argon2id on each try) refuses and counts any other input against an armed claim, and the right code in lower case is accepted after it.
  - `session`: `cookie_value` on any header without a panic, finds the session cookie among others, and refuses a longer cookie name; `verify_record` against an independent statement of its rule, over all of `u64` and near its edges (slack, expiry).
  - `stepup`: `Action::normalize` is idempotent and canonical; a query, a fragment, case and trailing slashes never name another action; two paths stay two actions.
  - `password`: `check_policy` against its rule over strings around both limits, in any script, with the error carrying the right count.
  - `restart`: `parse` refuses any bytes with a typed message and no panic; round trip: every entry the boot service can write reads back as written, and a cause with the wrong last-alive is refused; the boot id's form against an independent statement of it.
  - `listen`: `parse` on any text agrees with std's `SocketAddr` parse and keeps the text in its error; every address reads back.
  - `http`: the five JSON bodies read or refuse any bytes, and JSON-like bytes, without a panic; a well-formed body reads back as sent; a body without its required field is refused.
- `docs/security/THREAT_MODEL.md` §6: the status line now says the property tests are in place and the fuzz targets are not.

**Reason for the test-code change (AGENTS.md §5):** new tests only. No existing test, assertion or baseline was edited, removed or loosened.

## Evidence log

Host: `srv2208811` (no live node, no Docker, user namespaces blocked), so every Rust run is `SAFE_RUN_ALLOW_NO_NAMESPACE=1 scripts/quality/safe-run.sh …` (AGENTS.md "On a host with no live node"). `ui/dist` copied from the main checkout, whose `ui/` is identical (`git diff --quiet d14c9b8 HEAD -- ui`: same).

### Contract, `ae1ec12`

- This record's Task Contract, committed before any code.

### No red commit

New tests of code that is right as it is: there is no defect to reproduce. The proof that each property tests something is the hand-mutant table below (each property fails on a planted defect).

### Local gate's Rust steps, on the final tree (before commit)

- `scripts/cargo.sh fmt --all -- --check`: rc 0.
- `scripts/cargo.sh clippy --workspace --all-targets --locked -- -D warnings`: rc 0.
- `safe-run.sh scripts/cargo.sh test --workspace --locked --offline`: rc 0; `rikuri-control` lib `275 passed; 0 failed … finished in 4.41s` (34 new property tests and 2 of `prop`), every other test binary ok.
- `cargo-deny check` (0.20.2, the pinned version): `advisories ok, bans ok, licenses ok, sources ok`.
- `git diff --check HEAD`: rc 0.
- Not run here: `full-gate.sh` steps 1–8 as a whole (`ui.sh` needs Docker) and the render tests. CI's `Full gate (Ubuntu)` on the PR is the reference run.

### Hand mutants (`mutate.sh`, each restores the file; test command `safe-run.sh scripts/cargo.sh test --locked --offline -p rikuri-control --lib <module>::properties`)

| # | Mutant | Result |
|---|---|---|
| M1 | `parse_message`: the `total <= MAX_MESSAGE` filter dropped | CAUGHT |
| M2 | `parse_message`: a string field sliced unchecked (`&buf[pos..end]`) | first SURVIVED (no generated field had a lying length); the field strategy now lets a length lie; then CAUGHT |
| M21 | `parse_message`: a string field's trailing-NUL check removed | first SURVIVED; new property `a_string_field_without_its_nul_is_refused`; then CAUGHT |
| M3 | `NodeName::parse` admits `localhost` | CAUGHT |
| M4 | `host_allowed` by prefix match | CAUGHT |
| M5 | `origin_allowed` admits a path after the host | CAUGHT |
| M6 | `claim::normalize` keeps spaces | CAUGHT |
| M7 | `claim::attempt` checks the typed code without normalizing | CAUGHT |
| M8 | `cookie_value` accepts a longer cookie name | CAUGHT |
| M9 | `verify_record` without the slack | CAUGHT |
| M10 | `verify_record` with an inclusive expiry | CAUGHT |
| M11 | `stepup::normalize` strips one trailing slash only | CAUGHT |
| M12 | `stepup::normalize` does not trim the method | CAUGHT |
| M13 | `check_policy` refuses exactly 1024 bytes | CAUGHT |
| M14 | `check_policy` counts bytes as characters | CAUGHT |
| M15 | `restart::parse` admits a first boot with a last-alive time | CAUGHT |
| M16 | `restart::parse`'s boot id admits `g` | CAUGHT |
| M17 | `listen::parse` keeps the text trimmed in its error | CAUGHT |
| M18 | `RenameRequest.name` defaulted when missing | CAUGHT |
| M19 | `PasswordChange.password` defaulted when missing | CAUGHT |
| M20 | `prop::config` unseeded (`RngSeed::Random`) | CAUGHT (`prop::tests`) |

Every file was restored by `mutate.sh`; `git status` afterwards shows only this change's files.
