# Build Record — the node's CA is never re-issued silently (stage 1; #186 H8)

| | |
|---|---|
| **Date** | 2026-12-04 |
| **Author / session** | Hermes agent (Claude Opus 5.5), owner's Hermes chat, on `srv2208811` (no live node) |
| **Branch** | `stage1/ca-never-silently`, from `stage1/owner-console-pass` at `ffd534b` (#190, not yet merged: both change the claim screen); worktree `/home/hermes/wt/rn-h8-ca` |
| **Commits** | (filled at close-out) |
| **Status** | IN PROGRESS |
| **Change type** | fix |

## 0. Intent — the owner's words

- Issue #186, H8, from the whole-tree red-team pass on `main` @ `a5db18e` (2026-11-30): with `ca.crt.der` or `ca.key.der` removed, a restart gives `ca_created=true same_ca=false` (`tls.rs:load_or_create`'s catch-all arm), against the module's own "the CA is never re-issued".
- The owner, 2026-12-04, in the Hermes chat. The option put to them: **"A. Refuse to start the website and say why (I'd recommend this). The node's own screen explains that its identity was lost, and you confirm re-creating it there. Then you reinstall the new certificate on your devices."** Their answer: **"We'll implement A on all 3 issues."** Recorded on #186 (issuecomment-7401781652).

## Task Contract

1. **Outcome:** a node that has started before never makes a new CA by itself. If half or all of its CA is gone, it serves no website, says so on the node's screen and on port 80, and makes a new CA only when the owner types `NEW` on the node's screen; it then works again, and the owner installs the new certificate on each device.
2. **Scope:** stage 1 / B0 (5c.1 claim screen, D10 identity). **High-risk** (a trust boundary: the node's TLS identity; and the OS image's boot check).
   - `control-plane/crates/rikuri-control/src/tls.rs`: `load` (never makes a CA: a missing half or both is `IdentityLost`); `load_or_create` keeps making one, now only where it is called at a first start, and replaces a half left there; `recreate_ca`, the owner's action, which refuses while the CA is whole and removes the leftover half and the server certificate (which a new CA would not have signed); `refresh` uses `load`.
   - `boot.rs`: a first start is a state folder without `node.json`; the identity is made or loaded before `node.json` is first written, so a power cut between them leaves a first start, not a lost identity; a successful boot removes the `identity-lost` mark.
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

- **First start, defined by `node.json`.** Before this change the CA and `node.json` were both made at the first start; every installed node has both. A state folder without `node.json` has never served a certificate, so making a CA there trusts nothing that existed. A folder wiped whole is a new node (its owner is gone too).
- **Order at a first start:** CA and server certificate, then `node.json`. A power cut between them leaves no `node.json`, so the next start is still a first start and replaces any half CA, instead of asking the owner at a node nobody has seen yet.
- **Why the owner types `NEW`, not just Enter.** Enter already arms codes on that screen; a new CA makes every device distrust the node until it is reinstalled. A word typed on purpose separates the two.
- **Why port 80 answers.** A browser that opens the node by its plain address gets a page saying what happened and where to look, instead of a refused connection; and greenboot can tell "the control plane runs and its identity is lost" from "the control plane is broken".
- **Why greenboot passes then.** A required check's failure on an update's boot rolls the image back. The image did not lose the CA and cannot restore it; the image rolled back to may predate this change and silently make a new CA, the very thing this task forbids. The check passes and says why, and the owner acts at the console.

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