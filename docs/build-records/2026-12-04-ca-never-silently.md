# Build Record — the node's CA is never re-issued silently (stage 1; #186 H8)

| | |
|---|---|
| **Date** | 2026-12-04 |
| **Author / session** | Hermes agent (Claude Opus 5.5), owner's Hermes chat, on `srv2208811` (no live node) |
| **Branch** | `stage1/ca-never-silently`, from `stage1/owner-console-pass` at `ffd534b` (#190, not yet merged: both change the claim screen); worktree `/home/hermes/wt/rn-h8-ca` |
| **Commits** | (filled at close-out) |
| **Status** | NEEDS_OWNER_DECISION (verifier round 2's R2-1; repair 2 ready) |
| **Change type** | fix |

## 0. Intent — the owner's words

- Issue #186, H8, from the whole-tree red-team pass on `main` @ `a5db18e` (2026-11-30): with `ca.crt.der` or `ca.key.der` removed, a restart gives `ca_created=true same_ca=false` (`tls.rs:load_or_create`'s catch-all arm), against the module's own "the CA is never re-issued".
- The owner, 2026-12-04, in the Hermes chat. The option put to them: **"A. Refuse to start the website and say why (I'd recommend this). The node's own screen explains that its identity was lost, and you confirm re-creating it there. Then you reinstall the new certificate on your devices."** Their answer: **"We'll implement A on all 3 issues."** Recorded on #186 (issuecomment-7401781652).

## Task Contract

1. **Outcome:** a node that has started before never makes a new CA by itself. If half or all of its CA is gone, it serves no website, says so on the node's screen and on port 80, and makes a new CA only when the owner types `NEW` on the node's screen; it then works again, and the owner installs the new certificate on each device.
2. **Scope:** stage 1 / B0 (5c.1 claim screen, D10 identity). **High-risk** (a trust boundary: the node's TLS identity; and the OS image's boot check).
   - `control-plane/crates/rikuri-control/src/tls.rs`: `load` (never makes a CA: a missing half or both is `IdentityLost`); `load_or_create` keeps making one, now only where it is called at a first start, and replaces a half left there; `recreate_ca`, the owner's action, which refuses while the CA is whole and removes the leftover half and the server certificate (which a new CA would not have signed); `refresh` uses `load`.
   - `boot.rs`: a first start is a state folder holding nothing but the CA's and the server certificate's files (repair 1: `node.json` alone missing is not one); the identity is made or loaded before anything else is first written, so a power cut in between leaves a first start, not a lost identity; a successful boot removes the `identity-lost` mark.
   - `identity.rs` (new): while the identity is lost, the plain listener answers every request 503 with `x-rikuri-identity: lost` and what to do; the daemon writes the `identity-lost` mark (read by the claim screen) and looks for a whole CA every 5 seconds, then boots again.
   - `console.rs`: with the mark present and the CA not whole, the screen says the certificate was lost and how to make a new one; a typed `NEW` makes it and shows its fingerprint; anything else makes nothing.
   - `apps/rikuri-control-plane/src/main.rs`: the daemon loops: a lost identity serves `identity.rs`'s answer until a whole CA appears or a signal stops it; the claim screen passes the typed line.
   - `image/rootfs/usr/lib/greenboot/check/required.d/50-rikuri-control-plane` and `image/tests/test_greenboot_control_plane.py`: with no CA file, the check asks port 80 and passes, with a message, on the lost-identity answer. Reason: rollback cannot bring a lost CA back, and the image rolled back to could be an older one that re-issues the CA silently.
   - `docs/runbooks/install-node.md`: what the owner sees and does. `tls.rs`'s module comment.
   - Tests red first.
   - **Not included:** a CA file that is present but does not parse (the daemon already fails to start, and greenboot reports it: unchanged); backup of the CA (stage 4's backup work); revoking or pinning anything in browsers; the heartbeat while the identity is lost (power cuts in that state are dated "unknown").
3. **Done when:**
   - unit: `load` refuses a CA with its key, its certificate or both missing and writes nothing; `recreate_ca` makes a new CA, removes the leftover and the server certificate, and refuses while the CA is whole; a restart after the CA key, the CA certificate, or both were removed is refused, with the remaining files untouched; a first start with a half CA left makes a whole new one; after `recreate_ca`, a boot works under the new CA and removes the mark;
   - through the real plain listener: the lost-identity answer is 503 with its header; the daemon's wait ends once `recreate_ca` has run;
   - the claim screen: the lost screen, `NEW` makes a CA and shows its fingerprint, anything else makes none;
   - greenboot: the lost answer passes with a message; a 503 without the header, or no answer, does not;
   - the red tests committed first and seen failing; local gate steps 2–7, 9, 10 pass; `Full gate (Ubuntu)`, `Rust mutants (changed lines)` and the image workflow (which runs the VM drill with the greenboot check) pass on the PR; one verifier pass with no open Important finding.
4. **Authority:** the files above; commit, push, a PR to `main`. High-risk: the owner merges. Verifier required.
5. **Limits:** one task; at most two repair cycles and two review rounds.

## 0b. Spec

- **First start, defined by the folder (repair 1, verifier I2).** A first boot writes the CA and the server certificate before anything else; any other file (`node.json`, `owner.json`, the heartbeat, the clock floor, a claim) means the node has started before and may have served its CA. Only a folder holding nothing but those TLS files (and `.tmp`/`.lock` leftovers) is a first start. (The first version keyed on `node.json` alone, which a lost `node.json` beside a lost CA half defeated.) A folder wiped whole is a new node (its owner is gone too).
- **A whole CA is a matching pair (repair 1, verifier I3).** `ca_problem` reports a file missing, a key that cannot be read, or a key whose public point is not in the certificate. `make_ca` writes the key then the certificate; between the two, the new key sits beside the old certificate, which `ca_problem` reports as not matching, so the daemon never boots on it, and a power cut there leaves a lost identity the owner can remake. (This also turns a CA key that no longer parses from a daemon that cannot start into a lost identity the owner can remake.)
- **Order at a first start:** CA and server certificate, then `node.json`. A power cut between them leaves no `node.json`, so the next start is still a first start and replaces any half CA, instead of asking the owner at a node nobody has seen yet.
- **Why the owner types `NEW`, not just Enter.** Enter already arms codes on that screen; a new CA makes every device distrust the node until it is reinstalled. A word typed on purpose separates the two.
- **Why port 80 answers.** A browser that opens the node by its plain address gets a page saying what happened and where to look, instead of a refused connection; and greenboot can tell "the control plane runs and its identity is lost" from "the control plane is broken".
- **Why greenboot passes then.** A required check's failure on an update's boot rolls the image back. The image did not lose the CA and cannot restore it; an image rolled back to that predates this change would silently make a new CA, the very thing this task forbids. The check passes and says why, and the owner acts at the console. It passes only when HTTPS gives no answer, a CA file (certificate or key) is missing on disk as the check itself sees it, and port 80 gives the lost answer: an image cannot claim a lost identity while its CA files are there. A key and certificate that do not match, both present, still fail the check (an edge the check cannot judge without parsing X.509; `make_ca`'s order makes it arise only from damage).

## 1. Plan

1. Red: unit tests in `tls.rs`, `boot.rs`, `console.rs`; `tests/identity.rs`; the greenboot tests; stubs that compile. Commit; record the red run.
2. Fix as in Scope. Runbook. Local checks; push; PR (depends on #190); CI; verifier.

## 3. Debug

- **Reproduced** by the red-team pass (#186) and here by the red tests.
- **Red commit** `92eb3bb` (tests; stubs that compile and change nothing; the greenboot check's `main` takes and ignores `ask_lost`). Red run on this host:
  - `safe-run.sh cargo test --workspace --locked --offline`, lib: `FAILED. 224 passed; 11 failed`: `boot::tests::a_restart_with_half_or_none_of_the_ca_is_refused_and_touches_nothing`, `boot::tests::after_the_owners_new_ca_the_node_boots_and_the_mark_goes`, six `console::tests` of the lost identity, `tls::tests::a_first_start_with_half_a_ca_left_makes_a_whole_new_one`, `tls::tests::load_refuses_a_half_or_absent_ca_and_writes_nothing`, `tls::tests::recreate_makes_a_new_ca_and_drops_the_leftover_and_the_server_certificate`;
  - `--test identity`: `FAILED. 0 passed; 2 failed`;
  - `unittest image/tests -p test_greenboot_control_plane.py`: `FAILED (failures=2, errors=1)`: `test_it_asks_the_plain_port_on_loopback`, `test_a_lost_identity_passes_and_says_where_the_owner_acts`, `test_the_header_is_read_in_any_case`.
- **A second defect found by the red run:** `a_first_start_with_half_a_ca_left_makes_a_whole_new_one` failed on `main`'s code not because a CA was made (that is right at a first start) but because the server certificate the old CA had signed was reused under the new CA (`server_issued` false): `load_or_create`'s reuse test compares names and dates, never the issuer. Every new CA now removes the server certificate first (`make_ca`).
- **Root cause, the class:** a catch-all arm that turned "a file is missing" into "make everything again", with no notion of whether the node had ever served the old CA.
- **Siblings swept:** `refresh` already refused a changed CA (`CaChanged`, kept) and now uses `load`; no other code writes `ca.*`. The claim screen writes the CA as the daemon's own user (`rikuri-claim-screen.service`: `User=rikuri-control`), so the files keep their owner and the state folder's 0700.

## 4. Verify

- **End to end with the real binaries** (scratch state folder, loopback ports 18443 and 18080; `main.rs` has no test harness):
  - first run: HTTPS 200;
  - CA key removed, daemon restarted: port 80 answers `503`, `x-rikuri-identity: lost`, `cache-control: no-store` and the text, also for `/ca.crt`; nothing listens on HTTPS; the state folder holds `identity-lost`;
  - `claim-screen` with `yes` typed: the lost screen, no CA made; with `NEW`: the new fingerprint shown;
  - within 7 seconds the daemon logs `the node has a whole CA again: starting`, HTTPS answers 200 under the new CA (old `52:20:3F:…:80:C0`, new `7D:04:89:…:72:8B:03`), and the mark is gone.
  - The greenboot check, loaded with its ports pointed at that daemon with both CA files removed: exit 0 and its message.
- **Hand mutations, each seen caught (14):** boot always taking the first-start path; `recreate_ca` replacing a whole CA; `make_ca` keeping the old server certificate; a first start keeping a half CA; the screen accepting any word, ignoring the mark, or ignoring a whole CA; boot keeping the mark; the wait never ending; no mark while serving; and in the greenboot check: any status, any header value, a case-sensitive header name, failing a lost node. CI's `Rust mutants (changed lines)` is the full run for Rust.
- **Known and left:** while the identity is lost, the screen's fingerprint section shows the old CA's certificate if that half remains (the one browsers still hold); the heartbeat does not beat in that state.

### Repair 1 (verifier round 1: FAIL)

Report: `/home/hermes/reviews/rikurinode/h8-ca-never-silently-verifier-r1.md`; its scripts in `/home/hermes/reviews/rikurinode/h8-r1-evidence/`.

- **I1: greenboot failed when only the key was lost.** The check asked port 80 only when the certificate file was missing; with it present, HTTPS was refused and the check failed after 120 s, which on an update boot is a rollback. Fixed: on any failure to reach HTTPS, with the certificate or the key missing (`ca_incomplete`), it asks port 80. Tests: `test_a_lost_key_with_the_certificate_kept_passes`, `test_the_lost_answer_with_the_whole_ca_on_disk_fails`, `test_ca_incomplete_reads_both_files`. Against the real daemon with only the key removed: exit 0. (The PR's first evidence named the key case while the script removed both files: corrected.)
- **I2: `node.json` and a CA half both lost made a CA silently.** Fixed by the folder rule above (`first_start`). Test: `node_json_lost_with_half_the_ca_is_still_a_lost_identity`, for a remaining claim, owner, heartbeat or clock floor.
- **I3: a new key beside the old certificate was taken as whole.** Fixed by the matching rule above (`ca_problem`). Test: `a_key_and_a_certificate_that_do_not_match_are_no_ca`.
- **I4, nit 3: the greenboot check's `HTTP/` and length tests survived mutation.** Test: `test_only_an_http_answer_is_the_lost_answer`.
- **I5–I8: `BootError::identity_lost` untested.** Test: `identity_lost_names_what_is_missing_and_nothing_else_is_lost`.
- **I9–I10: the new CA's dates.** Test: `a_new_ca_is_valid_from_now_for_ten_years`, which reads the two UTCTimes from the certificate (no new dependency; webpki does not check a trust anchor's dates, which is why `verifies` missed them).
- **I11: `main.rs`'s `!`.** `serve_until_whole` returns `Waited::Whole` or `Waited::Stopped`, matched in `main.rs`; the integration tests assert each.
- **Nits:** 1 fixed (the runbook's final newline); 2 fixed (the lost screen shows no fingerprint: the one left is the lost CA's); 4 and 5 put in the PR body.
- **Tests changed after the red commit, with the reason:** `a_first_start_with_half_a_ca_and_no_node_file_makes_a_whole_identity` became `a_first_start_cut_short_after_its_first_ca_file_starts_again_whole`: it removed only `node.json` and the certificate, which I2 showed is not what a cut-short first boot leaves; it now empties the folder of everything but the first CA file. The greenboot `Verdict` tests now pass a refusing `ask_lost`, so they never touch the host's port 80. `test_the_plain_port_is_asked_only_when_there_is_no_ca_file` became `test_a_wrong_answer_on_https_never_asks_the_plain_port` plus `test_the_lost_answer_with_the_whole_ca_on_disk_fails`: the rule it stated is the one I1 showed wrong. The `identity.rs` integration tests compare `Waited` values where they compared booleans.
- **Hand mutations of the repair, each seen caught (12):** no key/certificate match check; an unreadable key taken as whole; the CA's start in the future; the CA already expired; `first_start` ignoring other files; every file a leftover; `identity_lost` returning an empty text; in the greenboot check: no `HTTP/` test, no length test, ignoring the files, reading only the certificate.
- End to end again (key removed): port 80's lost answer, nothing on HTTPS, `yes` makes nothing, `NEW` makes the CA, HTTPS answers under it within 7 s, the mark goes.

### Verifier round 2 and repair 2 (NEEDS_OWNER_DECISION)

Report: `/home/hermes/reviews/rikurinode/h8-ca-never-silently-verifier-r2.md`; scripts in `h8-r2-evidence/`. I1–I3 closed against the real daemon (key-only greenboot exit 0; a whole or mismatched CA on disk never passes with a faked lost answer; `node.json` and key lost makes no CA; the race and the power cut between the two writes are refused and `NEW` recovers); I4–I10 killed. New Important finding **R2-1**: CI's `Rust mutants (changed lines)` failed on `c44e0f1` with 2 missed: `boot.rs` `first_start`'s leftover `||`→`&&` (no test put a `.tmp`/`.lock` file in a first-start folder) and `identity.rs`'s `==`→`!=` guarding only a log line. Under AGENTS.md §5 it goes to the owner; asked in the Hermes chat and on Telegram, 2026-12-04.

Repair 2, committed on the branch, **not pushed until the owner answers**:
- `leftovers_of_a_first_boot_cut_mid_write_keep_it_a_first_start`: `.tmp` and `.lock` files beside a half CA, still a first start. Hand mutation `||`→`&&`: FAILED as it should.
- The log line moves into the `select!` arm that yields `Waited::Whole`, so no comparison is left.
- Nit 2: the greenboot check and its test file end with a newline again. Nit 4: the check asks port 80 on any failure to reach HTTPS while a CA file is missing (the `isinstance` was redundant: a `ValueError` comes only from an answer, and a CA file is still checked).
- Nit 3, for the owner: Enter at the claim screen before the daemon's very first start (which on an install needs a first start that failed before making its CA) writes a claim file, so the next start is not a first start and reports the identity lost; it fails safe and `NEW` recovers. Nit 5: PR body corrected.
- `cargo fmt --check`, clippy: 0; `safe-run.sh cargo test --workspace --locked --offline`: 308 passed, 0 failed; image tests OK.

## Evidence log

```
Host srv2208811 (no live node), worktree /home/hermes/wt/rn-h8-ca, SAFE_RUN_ALLOW_NO_NAMESPACE=1 (AGENTS.md §7).
Gate steps run locally (step 1 needs docker; step 8 is ui.sh: CI; no ui/ file changes here):
 2  check_guard_wiring.py -> 0; guard_policy.py --check -> 0; unittest .claude/hooks -> 0
 3  unittest scripts/quality/tests -> 0 "OK (skipped=6)"; unittest image/tests -> 0 "OK" (775 tests)
 4  repo_hygiene.py . -> 0
 5  shellcheck -> 0
 6  git diff --check -> 0
 7  secret-scan.sh -> "no leaks found"
 9  cargo fmt --all --check; clippy --workspace --all-targets --locked --offline -D warnings -> 0;
    safe-run.sh cargo test --workspace --locked --offline -> 303 passed, 0 failed
10  cargo deny check -> "advisories ok, bans ok, licenses ok, sources ok"
```
```
Repair 1, same host:
cargo fmt --all --check; clippy --workspace --all-targets --locked --offline -D warnings -> 0
safe-run.sh cargo test --workspace --locked --offline -> 307 passed, 0 failed
unittest image/tests -> OK; git diff --check -> 0
```