# Build Record — property tests (proptest) for the threat model's first targets

| | |
|---|---|
| **Date** | 2026-12-07 |
| **Author / session** | Claude (Opus 5.5), unattended Hermes conductor session (build phase) on the owner's agent server `srv2208811` |
| **Branch** | `stage1/proptest-first-targets`, from `main` at `630dbb1`; worktree `/home/hermes/wt/rikurinode-proptest` |
| **Commits** | see the evidence log |
| **Status** | PR #195 (https://github.com/rikuripi/rikurinode/pull/195), ready for review. Verifier round 1 (`fcef93a`): FAIL, one Important finding; repair 1 of 2 below. Verifier round 2 (`885f249`): PASS, no open Important finding. `Full gate (Ubuntu)` green on `885f249` (run 47749777853). Waiting for the owner's merge (new dependency, high-risk) |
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
  - `http`: the five JSON bodies read or refuse any bytes without a panic, the bytes being random, JSON-like, or real objects with the bodies' field names and hostile values (whole or cut); a well-formed body reads back as sent; a body without its required field is refused. (Repair 1 merged the separate JSON-like property into this one and added the objects; see "Repair 1".)
- `docs/security/THREAT_MODEL.md` §6: the status line now says the property tests are in place and the fuzz targets are not.

**Reason for the test-code change (AGENTS.md §5):** new tests only. No existing test, assertion or baseline was edited, removed or loosened. Repair 1 changed three of this PR's own new properties; its reasons are under "Repair 1".

## Evidence log

Host: `srv2208811` (no live node, no Docker, user namespaces blocked), so every Rust run is `SAFE_RUN_ALLOW_NO_NAMESPACE=1 scripts/quality/safe-run.sh …` (AGENTS.md "On a host with no live node"). `ui/dist` copied from the main checkout, whose `ui/` is identical (`git diff --quiet d14c9b8 HEAD -- ui`: same).

### Contract, `ae1ec12`

- This record's Task Contract, committed before any code.

### No red commit

New tests of code that is right as it is: there is no defect to reproduce. The proof that each property tests something is the per-property planted-defect table under "Repair 1" (the first table below covered 21 defects, not every property: verifier finding I1).

### Local gate's Rust steps, on the final tree (before commit)

- `scripts/cargo.sh fmt --all -- --check`: rc 0.
- `scripts/cargo.sh clippy --workspace --all-targets --locked -- -D warnings`: rc 0.
- `safe-run.sh scripts/cargo.sh test --workspace --locked --offline`: rc 0; `rikuri-control` lib `275 passed; 0 failed … finished in 4.41s` (33 new property tests and 2 of `prop`; this record first said 34, which was wrong: verifier finding I1. Repair 1 leaves 32), every other test binary ok.
- `cargo-deny check` (0.20.2, the pinned version): `advisories ok, bans ok, licenses ok, sources ok`.
- `git diff --check HEAD`: rc 0.
- Not run here: `full-gate.sh` steps 1–8 as a whole (`ui.sh` needs Docker) and the render tests. CI's `Full gate (Ubuntu)` on the PR is the reference run.

### Hand mutants at `fcef93a` (superseded by the per-property table under "Repair 1"; `mutate.sh`, each restores the file; test command `safe-run.sh scripts/cargo.sh test --locked --offline -p rikuri-control --lib <module>::properties`)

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

## Repair 1 (verifier round 1, `fcef93a`: FAIL)

Report: `~/reviews/rikurinode/pr195-fcef93ab2-r1.md` (reviewer `openai-codex/gpt-5.6-sol`). Repair cycles used: 1 of 2; review rounds used: 1 of 2.

### Findings and their disposition

- **I1 (Important, compliance): "each property is shown to catch a planted defect" was claimed but not proven.** The table above has 21 defects, not mapped to the property that caught them, for 33 properties (the record also said 34: wrong). **Fixed:** one planted defect per property and per `prop` test, each run against that one test alone (`cargo test -p rikuri-control --lib -- --exact <path>`), classified only from the test summary (`0 passed; 1 failed` = CAUGHT, `1 passed; 0 failed` = SURVIVED, no summary = compile error, anything else = odd). The driver and its raw output are committed as evidence: `docs/build-records/evidence/2026-12-07-proptest-first-targets/mutants.py` and `mutants.jsonl` (with each run's failure line and minimal input). Doing so found two properties that could not catch a defect of their target and one with thin coverage, fixed as test changes (reasons below).
- **Nit (compliance): no explicit Plan / "I will know this works when…" line (BUILD-PROCEDURE.md).** Left: the Task Contract's Done-when states the acceptance criteria; the repair phase fixes Important findings only.

### Test changes in this repair, and why (AGENTS.md §5)

All in this PR's own new property modules; no test that exists on `main` changed.

- `http::any_bytes_are_read_or_refused_without_a_panic`: random bytes are refused by serde at the first byte and never reach a field of ours, so a panic planted in a field's reading (J1) **survived** it at `fcef93a` (shown below). It now draws from random bytes, the JSON-like bytes, and real JSON objects with the bodies' field names and hostile values, whole or cut at any byte (`objects()`). The separate `any_jsonish_bytes_are_read_or_refused_without_a_panic` is folded into it (its strategy is one of the three), so the property count is 32.
- `names::an_admitted_origin_is_https_and_an_admitted_host`: its random origins were almost never an admitted host, so its `if` rarely held and a path after the host (N2) **survived** at `fcef93a`. Its origins now often start with an admitted host (`node.local`, `localhost`, `127.0.0.1`, `[::1]`); minimal input on the defect: `origin = "https://node.local/"`.
- `names::any_list_and_header_are_judged_without_a_panic`: the header was judged only when the random list happened to be valid. It is now judged against `node.local` when the list is not, so every case reaches the host and origin checks. Honest note: the defect N1 was caught at `fcef93a` too (some random lists are valid), so this is coverage, not a fix of a surviving defect.

The defects against the properties as they were at `fcef93a` (`mutants-old.py`, `mutants-old.jsonl`, same driver with the old property file put back and restored):

| # | Result at `fcef93a` |
|---|---|
| N1 | CAUGHT |
| N2 | SURVIVED (`1 passed; 0 failed`) |
| J1 | SURVIVED (`1 passed; 0 failed`) |

### One planted defect per property, on the repaired tree

Command per row, from the worktree: `SAFE_RUN_ALLOW_NO_NAMESPACE=1 scripts/quality/safe-run.sh scripts/cargo.sh test --locked --offline --manifest-path control-plane/Cargo.toml -p rikuri-control --lib -- --exact <property>`. The driver restores each file in a `finally` and checks it byte for byte (`"restored": true` on every row); `git diff` of the tree was identical before and after the whole run (`cmp`: TREE-UNCHANGED).

| # | Property (`--exact`) | Planted defect | Result |
|---|---|---|---|
| H1 | `hostname::properties::any_bytes_are_judged_without_a_panic` | the not-little-endian refusal is `BusError::Denied`, not `Protocol` | CAUGHT |
| H2 | `hostname::properties::any_plausible_header_is_judged_without_a_panic` | a size over the limit panics (`.expect`) instead of being refused | CAUGHT |
| H3 | `hostname::properties::any_header_fields_are_judged_without_a_panic` | a string field sliced unchecked (`&buf[pos..end]`) | CAUGHT |
| H4 | `hostname::properties::a_string_field_without_its_nul_is_refused` | a string field's trailing-NUL check removed | CAUGHT |
| H5 | `hostname::properties::a_message_over_the_limit_is_refused_at_once` | the `total <= MAX_MESSAGE` filter dropped | CAUGHT |
| H6 | `hostname::properties::the_calls_this_client_writes_read_back` | the serial read with its low bit set | CAUGHT |
| H7 | `hostname::properties::a_name_is_accepted_exactly_by_its_rule` | `NodeName::parse` admits `localhost` | CAUGHT |
| H8 | `hostname::properties::a_name_round_trips_through_a_hostname_file` | the name line trimmed at its end only | CAUGHT |
| N1 | `names::properties::any_list_and_header_are_judged_without_a_panic` | a header capped at 40 bytes by byte index (panics inside a character) | CAUGHT |
| N2 | `names::properties::an_admitted_origin_is_https_and_an_admitted_host` | `origin_allowed` judges only the part before a path | CAUGHT |
| N3 | `names::properties::an_allowed_name_with_more_after_it_is_refused` | `host_allowed` by prefix match | CAUGHT |
| N4 | `names::properties::an_allowed_name_with_any_port_is_admitted` | a port of five digits refused | CAUGHT |
| C1 | `claim::properties::normalize_strips_dashes_and_spaces_and_is_idempotent` | `normalize` lower-cases | CAUGHT |
| C2 | `claim::properties::dashes_and_spaces_anywhere_do_not_change_a_code` | `normalize` keeps spaces | CAUGHT |
| C3 | `claim::properties::any_other_input_against_an_armed_claim_is_refused_and_counted` | `attempt` checks the typed code without normalizing | CAUGHT |
| S1 | `session::properties::any_cookie_header_is_read_without_a_panic` | an empty session cookie value returned | CAUGHT |
| S2 | `session::properties::the_session_cookie_is_found_among_others` | only the first cookie of the header read | CAUGHT |
| S3 | `session::properties::a_longer_cookie_name_is_not_the_session` | a cookie name matched by `starts_with` | CAUGHT |
| S4 | `session::properties::a_record_is_admitted_exactly_by_its_rule` | `verify_record` ignores the issuer | CAUGHT |
| S5 | `session::properties::a_record_near_its_edges` | `verify_record` with an inclusive expiry | CAUGHT |
| U1 | `stepup::properties::normalize_is_idempotent_and_canonical` | the method not trimmed | CAUGHT |
| U2 | `stepup::properties::a_query_or_trailing_slashes_keep_the_action` | one trailing slash stripped only | CAUGHT |
| U3 | `stepup::properties::different_paths_are_different_actions` | the path cut to its first two bytes | CAUGHT |
| P1 | `password::properties::a_password_is_admitted_exactly_by_its_rule` | exactly 1024 bytes refused | CAUGHT |
| R1 | `restart::properties::any_bytes_are_refused_without_a_panic` | an unreadable entry's message loses its prefix | CAUGHT |
| R2 | `restart::properties::an_entry_reads_back_as_written` | a first boot with a last-alive time admitted | CAUGHT |
| R3 | `restart::properties::a_boot_id_of_another_form_is_refused` | the boot id admits `g` | CAUGHT |
| L1 | `listen::properties::any_text_is_judged_without_a_panic` | the text kept trimmed in the error | CAUGHT |
| L2 | `listen::properties::every_address_reads_back` | only IPv4 addresses read | CAUGHT |
| J1 | `http::properties::any_bytes_are_read_or_refused_without_a_panic` | the name field's reading slices its first byte (panics on an empty or non-ASCII name) | CAUGHT |
| J2 | `http::properties::a_well_formed_body_reads_back` | the step-up path read from the method field | CAUGHT |
| J3 | `http::properties::a_body_missing_its_password_is_refused` | `PasswordChange.password` defaulted when missing | CAUGHT |
| Q1 | `prop::tests::the_configuration_is_seeded_and_writes_nothing` | failure persistence left at proptest's default | CAUGHT |
| Q2 | `prop::tests::two_runs_draw_the_same_inputs` | the configuration unseeded (`RngSeed::Random`) | CAUGHT |

34 of 34 CAUGHT: the 32 properties and the 2 tests of `prop` (`grep -c CAUGHT mutants.jsonl`: 34; lines: 34). The count of properties is checked against the tree: `git grep -c '#\[test\]' -- 'control-plane/crates/rikuri-control/src/properties/*.rs'` sums to 32.

Kept as a repeatable check: re-running `mutants.py` re-proves every row, and a row whose property is renamed or removed reports `1 passed`/no summary instead of CAUGHT, so a gap shows. (A gate step that fails on an unmapped property would be a quality-script change: outside this task; noted for the backlog.)

### Local gate's Rust steps after the repair

- `scripts/cargo.sh fmt --all -- --check`: rc 0.
- `scripts/cargo.sh clippy --workspace --all-targets --locked --offline -- -D warnings`: rc 0.
- `safe-run.sh scripts/cargo.sh test --workspace --locked --offline`: rc 0; `rikuri-control` lib `274 passed; 0 failed … finished in 4.21s` (one property fewer: the folded JSON-like one), every other test binary ok.
- `cargo deny --locked check`: `advisories ok, bans ok, licenses ok, sources ok`.
- `git diff --cached --check`: rc 0.
- Not run here, as before: `full-gate.sh` as a whole (`ui.sh` needs Docker). CI's `Full gate (Ubuntu)` on the repaired head is the reference run.

## Verifier round 2 (`885f249`: PASS)

Report: `~/reviews/rikurinode/pr195-885f24904-r2.md` (reviewer `openai-codex/gpt-5.6-sol`, run by the conductor with `--prior ~/reviews/rikurinode/pr195-fcef93ab2-r1.md`). Verdict: PASS. Repair cycles used: 1 of 2; review rounds used: 2 of 2.

- The reviewer re-ran the planted-defect table in a scratch clone and reproduced 34 of 34 CAUGHT, every file restored; the strengthened `names::properties` (4 passed) and `http::properties` (3 passed) pass on the real code.
- Exact-head CI observed by the reviewer on `885f24904fb50e8e803f3eccbea7f20e49b41e47`: `Full gate (Ubuntu)` pass (https://github.com/rikuripi/rikurinode/actions/runs/47749777853/job/146399707517); `Rust mutants (changed lines)` pass, "No mutants to filter", as expected for test-only Rust lines; image build, installer, rollback drill and advisory audit pass.
- **Nit (compliance, carried from round 1): no explicit Plan / "I will know this works when…" line.** Left as is: the Task Contract's Done-when states the acceptance criteria, and REVIEW.md lets a nit stand without a third round.

This section and the Status line are the only change after the reviewed head (`885f249`): the verdict recorded, no code, test or control change. CI is observed again on the final head before the PR leaves draft.

Outcome for this task: `AWAITING_OWNER_MERGE`. Merge authority (AGENTS.md §6) does not hold for the agent: high-risk tier and a new third-party dependency (`proptest`); the owner merges.
