# Build Record — Household task 1: the household CA's name constraints and `rikuri.local` in every certificate (D29 P1, P2)

| | |
|---|---|
| **Date** | 2026-12-11 |
| **Author / session** | Claude (Hermes conductor, unattended build session) |
| **Branch** | `household/t1-name-constraints` (worktree `~/wt/rikurinode-household-t1`) |
| **Commits** | `1f2302e` (red tests), `b5bc6b8` (the change), `b19a7b3` (docs), then this record's update |
| **Status** | VERIFIED: verifier round 2 PASS at `ec9650e`; PR #217 ready for review; the owner merges (high-risk) |
| **Change type** | feature |

## Task Contract

1. **Outcome:** a CA the node makes from now on can vouch only for `.local` names, `localhost`, loopback and private addresses, so a stolen node's CA key cannot be used to impersonate a bank or any public site to a household device; and every server certificate also names `rikuri.local`, so one CA install will cover the household's shared front door wherever it is hosted.
2. **Scope:** household HTTPS task 1 of [the household HTTPS plan, §8](../architecture/household-https-plan.md#8-the-work-in-order-before-stage-1-closes-the-master-checklist) (owner directive 2026-12-11). Files: `control-plane/crates/rikuri-control/src/tls.rs` (CA parameters, the certificate's names, the LAN-address filter and its log line) and its tests; the plan's status and §8 checklist; D29's row in the platform plan; the threat model's T28 row; this record. **Risk tier: high-risk** (the node's CA and certificates: authentication and keys). **Not included:** the device-class measurement on iPhone/iPad/Android/desktop browsers, which is its own experiment and needs the owner's devices (§8 item 1b, not started); answering to `rikuri.local` (task 4); refusing a pre-D29 CA for a household (task 3, join); node keys (task 2); any UI change.
3. **Done when:** (a) a newly made CA (first start and the owner's `recreate_ca`) carries a critical name-constraints extension, proven by a test on the DER; (b) a client that trusts only that CA (rustls-webpki, and OpenSSL in a recorded run) accepts certificates it signs for `.local`, `localhost`, loopback and the private ranges, and refuses public names, look-alikes and addresses just outside each range, proven by tests; (c) every server certificate names `rikuri.local`, at first issue and after a re-issue, proven by tests and by the real daemon's certificate read with `openssl` in a recorded run; (d) a LAN address outside the private ranges is left out of the certificate with a log line, and the rest of the certificate still verifies, proven by a test; (e) a CA made before this change (no constraints) stays whole and is used, proven by a test; (f) the gate's local steps pass and `Full gate (Ubuntu)` is green on the PR head; (g) the plan's §8 shows task 1 "in PR #N".
4. **Authority:** files above; the task branch, commits, push and a draft PR; local Docker through the repo's scripts only. The independent verifier is required (high-risk) and is run by the conductor, not by this session. The owner merges.
5. **Limits:** one task; at most two repair cycles and two review rounds; 90-minute session budget.

## 0. Intent — the owner's words, approved before design
- [x] Problem: one household CA whose key is on every node is a skeleton key for every website on every household device if a node is stolen, unless the CA itself is limited to the household's names (proposal P1, P9).
- [x] Outcome: "the household CA's X.509 name constraints (.local and the household's names only) and rikuri.local in every node certificate (plan P1, P2), with the device-class measurement as its own experiment (P1)" (owner directive, 2026-12-11).
- [x] Who/what it affects: every CA a node makes from now on, every server certificate it issues; devices that install the CA.
- [x] Open questions: none blocking. Two details beyond the owner's wording are listed under "please confirm" below.
- [x] Owner approved the intent: owner directives of 2026-12-11 (the proposal's old-node notes approved; "build the whole household HTTPS plan as the directives list it ... Start task 1"), relayed by the Hermes conductor.

Also recorded here, as the owner asked, because every remaining task follows it: the owner's **standing rule** of 2026-12-11 (no stub or "future" path ships; no unproven claim; every failure path visible and tested; red tests first, mutation-checked, a recorded run against the real daemon; the household plan's §8 as the master checklist). It is copied into the plan's §8.

## 0b. Spec
- [x] Requirements: (1) critical name constraints on the CA (RFC 5280 §4.2.1.10): permitted DNS `local` and `localhost`; permitted IP `127.0.0.0/8`, `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`, `169.254.0.0/16`, `::1/128`, `fc00::/7`, `fe80::/10` (the proposal's list); (2) `rikuri.local` in every server certificate's names; (3) a LAN address outside those ranges never enters a certificate, because one name outside the constraints makes a strict client refuse the whole certificate (test `the_household_ca_signs_only_household_names`, the mixed case); (4) one table of ranges feeds both the constraints and the address filter, so they cannot drift (test `in_household_matches_the_constraints`).
- [x] Design: the constraints are added in `ca_params()`, which `make_ca` uses for every new CA (first start and `recreate_ca`). Rejected: an intermediate CA with constraints (protects nothing when every node holds the root key, P1); dropping `localhost` from the certificate instead of permitting it (changes today's names for no security gain: `localhost` cannot be reached over the LAN).
- [x] Policy: no behaviour-changing default for existing installs: a CA made before this change is not re-made (#186 H8 stands), it keeps working alone (P10; refusing it for a household belongs to task 3). The standing rule: no stub ships; the device measurement is not claimed.
- [x] Please confirm (mechanism beyond the owner's wording): (i) `localhost` is a permitted DNS subtree beside `local`, because every certificate already names `localhost` and a constraint on `local` alone would make strict clients refuse the whole certificate; undo: drop `localhost` from both the constraints and `Names`. (ii) A LAN address outside the private ranges (for example a carrier-grade NAT address `100.64.0.0/10` or a public address) is left out of the certificate and logged; the node is then reached by name; undo: add the range to the table (it widens what a stolen key can impersonate). (iii) Added by repair 1 (PR #217 review, round 1): a configured name (`RIKURI_NAMES`) the household CA cannot vouch for (a public name, a public address written as a name) is likewise left out of the certificate and logged, rather than refused at start; the node still accepts it as a `Host`. Why: one such name in the certificate made strict clients refuse the whole certificate, `localhost` and `rikuri.local` included; refusing to start instead would fail the boot check and roll back an update over a setting. Consequence: a Tor onion or Tailscale name added later under ADR 0011 (which keeps the node's own CA as the trust path) would not be in the certificate, because a household CA's constraints cannot cover it; how those remote paths get a certificate is decided when they are built (a later stage). Undo: refuse such names in `Names::new` instead.

## 1. Plan
- [x] One sentence: new CAs get critical name constraints; server certificates add `rikuri.local` and drop out-of-household LAN addresses with a log line.
- [x] Blast radius: `tls.rs` only (CA creation and certificate names). No state format change: `server.json` lists names as before; a node upgraded with this change re-issues its server certificate once at start because the names differ (adds `rikuri.local`), which `load` already does for a names change. The CA is never touched.
- [x] Current behaviour characterized: `ca_params()` sets `BasicConstraints::Unconstrained` and no name constraints (read at `8315aa3`); `san_names` lists names, loopback and the LAN address.
- [x] Files, order: red tests with a refusing stub (commit 1), implementation (commit 2), docs (commit 3).
- [x] Risks: an address range missing from the table would make the node's own certificate fail on a strict client; covered by tests at each range's edges and by the LAN filter.
- [x] Verification defined up front: "Done when" above.

## 2. Build
- [x] New code meets the bar: one table of ranges, no new dependency (rcgen 0.14.10 already writes name constraints), no state format change
- [x] Security question: touches authentication/keys (the CA). Gate: the name-constraint tests and the recorded OpenSSL run.

## 3. Debug
- N/A (feature). Red tests first per the standing rule: commit 1 holds the tests and a stub that compiles and refuses (`in_household` false, empty log line, no constraints).

## 4. Verify
- [x] Unit tests: `cargo test --locked --offline` in `safe-run.sh`, the workspace: rikuri-control's library 314 passed, every integration suite passed (evidence E3). Seven new tests in `tls.rs` (E1); failure paths covered: a public name, a look-alike, every address just outside each range refused; an outside LAN address left out with one WARN line, an inside one named with none.
- [x] Watched it work in the running system: the real daemon on loopback, its CA and certificate read with `openssl` and `curl`, and OpenSSL refusing leaves its CA key signs for outside names (E5). On this server the daemon's LAN address is a public address, so the run also showed the out-of-household path for real: the WARN line, and the certificate without that address.
- [x] Regression guard proven to FAIL on the old code: the red commit `1f2302e` (E1).
- [x] Hand mutants: 19 of 19 caught (E4); repair 1: 12 of 12 caught (E8).
- [x] Independent verification, round 1 (conductor, `openai-codex/gpt-5.6-sol`, at `68295ae`, report `~/reviews/rikurinode/pr217-68295aef3-r1.md`): FAIL, one Important finding, repaired below ("Review round 1 and repair 1").
- [x] Independent verification, round 2 (conductor, `openai-codex/gpt-5.6-sol`): first at `e1aa4ca`, NOT YET PROVEN (report `~/reviews/rikurinode/pr217-e1aa4ca92-r2.md`; the two unviable CI mutants could not be inspected); the evidence was supplied in E12 with no code change, and the same round re-run at `ec9650e`: **PASS**, open Important findings none, nits none (report `~/reviews/rikurinode/pr217-ec9650e13-r2.md`). Review rounds used: 2 of 2; repairs used: 1 of 2. No nit to dispose of.
- [x] Diff matches the plan. One addition: `names::tests` and its `logged` helper became `pub(crate)` so the TLS test reads the log line (test-only code).

## 5. Close Out
- [x] Full gate, local: all 11 steps passed at `b19a7b3`, smoke 29/29 (E6), and again after repair 1 (E11). CI's `Full gate (Ubuntu)` was green on the reviewed head `ec9650e`; the closeout commit after it changes only this record, and CI's run on the final head is the reference.
- [ ] Merge: high-risk, so the owner merges (AGENTS.md §6). After the merge, the plan's §8 row 1 moves from "In PR #217" to merged, with evidence (standing rule (e)).
- [x] Knowledge layer: the plan's status, §8 (the master checklist, with the owner's standing rule) and §10 (answered questions); D29 decided, D30 and D31 recorded in the owner's words; the threat model's T28. No help page or runbook states the certificate's names or the CA's limits, so none changes (`git grep -n "rikuri.local\|name constraint" -- docs/runbooks ui/src` checked).

## Skipped items — visible, never silent
- The device-class measurement (P1: iPhone/iPad, Android, desktop browsers) is not run: it needs the owner's devices and is its own experiment (plan §8 item 1b, not started). Until it runs, the constraints are proven only for rustls-webpki and OpenSSL.

## Test changes after the red commit (reasons)
- `OUTSIDE` listed `febf::1`, which is inside `fe80::/10` (`fe80` to `febf`): my data error in the red commit, found when the green run disagreed. Replaced by `fec0::1` (just outside) and `febf::1` moved to `INSIDE` as the range's upper edge. Nothing loosened: both edges are now asserted.
- `the_first_start_makes_a_ca_and_a_server_certificate_for_the_names` and `the_lan_address_is_a_name_a_browser_accepts` gain `rikuri.local` in their expected name lists: the intended change (P2).
- `an_address_outside_the_household_is_left_out_and_the_rest_serves` now also reads the log (one WARN line with the message; none for an inside address), which hand mutant M14 showed was needed.
- Repair 1 adds two tests (red commit `de99bb5`) and changes no existing test.

## Review round 1 and repair 1 (repairs used: 1 of 2; review rounds: 1 of 2)

- **Finding (Important, bugs / security boundary):** a syntactically valid `RIKURI_NAMES` entry outside `.local` (the review used `example.com`) went into the server certificate; under the new constraints that one name made a strict client refuse the whole certificate, `localhost` and `rikuri.local` included. Reproduced by the reviewer against the real daemon with `smoke.py --start`: `FAIL HTTPS ... certificate for localhost chains to the served CA: ... permitted subtree violation`.
- **Disposition: fixed** (`2a407f9`). `name_in_household` (same `HOUSEHOLD_DNS` and `HOUSEHOLD_RANGES` tables as the constraints; a name is inside when it equals a permitted DNS base or ends in `.<base>`; a name that parses as an address goes through `in_household`) filters `san_names`; each configured name left out is logged as a WARN when a certificate is issued. Chosen over refusing the configuration at start, which would fail the boot check over a setting; listed as "please confirm" (iii). The reviewer's reproduction now passes (E9) and the real daemon shows the WARN lines and the certificate without the names (E10).
- Red first: `de99bb5` adds `name_in_household_matches_the_constraints` (every `INSIDE`/`OUTSIDE` entry, plus `local`, `a.localhost`, `xlocal`, `notlocalhost`, `local.com`) and `a_configured_name_outside_the_household_is_left_out_and_the_rest_serves` (the review's case, plus `8.8.8.8` as a name, plus reuse logging nothing), with a stub that accepts every name (E7).
- Docs changed with it: THREAT_MODEL T28, the plan's §8 row 1, and README's names paragraph (it states which names the certificate carries; outside the original file list, the knowledge-layer rule requires it).

## Skipped items — visible, never silent (repair 1)
- CI's `Rust mutants (changed lines)` on the repaired head is the required mutation run: observed at `e1aa4ca` after this was first written, 28 caught, 2 unviable (compile errors, reproduced), 0 missed (E12).

## Evidence log

E1. Red run at `1f2302e` (tests plus a refusing stub), `safe-run.sh cargo test --locked --offline -p rikuri-control --lib tls::`:

```
test tls::tests::a_ca_from_before_without_constraints_stays_and_is_used ... FAILED
test tls::tests::a_new_ca_carries_critical_name_constraints ... FAILED
test tls::tests::an_address_outside_the_household_is_left_out_and_the_rest_serves ... FAILED
test tls::tests::in_household_matches_the_constraints ... FAILED
test tls::tests::every_server_certificate_names_rikuri_local ... FAILED
test tls::tests::the_household_ca_signs_only_household_names ... FAILED
test result: FAILED. 26 passed; 6 failed; 0 ignored; 0 measured; 282 filtered out
```

Every failure is an assertion (no compile error).

E2. Green at `b5bc6b8`: `cargo fmt --all --check` clean; `cargo clippy --workspace --all-targets --locked --offline -- -D warnings` finished with no warning.

E3. `safe-run.sh cargo test --locked --offline` (the workspace) at `b5bc6b8`:

```
test result: ok. 314 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 2 passed; ... ok. 6 passed; ... ok. 2 passed; ... ok. 4 passed; ... ok. 22 passed;
ok. 8 passed; ... ok. 20 passed; ... ok. 8 passed; ... ok. 4 passed; ... ok. 9 passed; ... ok. 2 passed
```

E4. Hand mutants (`mutate.sh`, each against `cargo test -p rikuri-control --lib tls::` in `safe-run.sh`; all compile):

```
M1 constraints removed: CAUGHT
M2 localhost not permitted: CAUGHT
M3 rikuri.local not named: CAUGHT
M4 LAN filter removed: CAUGHT
M5 172.16/12 -> /11: CAUGHT
M6 172.16/12 -> /13: CAUGHT
M7 v4 mask off by one: CAUGHT
M8 v4 == -> !=: CAUGHT
M9 v6 == -> !=: CAUGHT
M10 family mismatch true: CAUGHT
M11 fe80/10 -> /9: CAUGHT
M12 fc00/7 -> /8: CAUGHT
M13 169.254 range dropped to 169.255: CAUGHT
M14 warn removed: CAUGHT
M15 warn on inside address: CAUGHT
M16 127/8 -> /16: CAUGHT
M17 10/8 -> /9: CAUGHT
M18 192.168/16 -> /17: CAUGHT
M19 v6 mask off by one: CAUGHT
```

`unwrap_or(0)` in `in_household`'s masks is not mutated: it is reached only for a `/0` range, which the table does not hold. CI's `Rust mutants (changed lines)` is the required mutation run.

E5. Recorded run against the real daemon (`cargo build -p rikuri-control-plane` at `b5bc6b8`; script `$TMPDIR/t1-run.sh`: a fresh state folder, `RIKURI_NAMES=rikuri01.local`, HTTPS on `127.0.0.1:18443`, plain on `127.0.0.1:18080`). The server's public address is replaced by `<public IPv4>` here:

```
== the CA served at http://127.0.0.1:18080/ca.crt: its name constraints
            X509v3 Name Constraints: critical
                Permitted:
                  DNS:local
                  DNS:localhost
                  IP:127.0.0.0/255.0.0.0
                  IP:10.0.0.0/255.0.0.0
                  IP:172.16.0.0/255.240.0.0
                  IP:192.168.0.0/255.255.0.0
                  IP:169.254.0.0/255.255.0.0
                  IP:0:0:0:0:0:0:0:1/FFFF:FFFF:FFFF:FFFF:FFFF:FFFF:FFFF:FFFF
                  IP:FC00:0:0:0:0:0:0:0/FE00:0:0:0:0:0:0:0
                  IP:FE80:0:0:0:0:0:0:0/FFC0:0:0:0:0:0:0:0
== the certificate served on 127.0.0.1:18443: its names
X509v3 Subject Alternative Name:
    IP Address:127.0.0.1, IP Address:0:0:0:0:0:0:0:1, DNS:localhost, DNS:rikuri.local, DNS:rikuri01.local, DNS:srv2208811.local
Verify return code: 0 (ok)
== curl over HTTPS as rikuri.local (resolved to loopback), trusting only the CA
rikuri.local: TLS ok, HTTP 421
rikuri01.local: TLS ok, HTTP 200
== OpenSSL: leaves the node's CA key signs, one name each (a thief's view)
DNS:shop.local                   .../leaf.pem: OK
DNS:example.com                  error .../leaf.pem: verification failed
DNS:rikuri.local.example.com     error .../leaf.pem: verification failed
IP:192.168.5.5                   .../leaf.pem: OK
IP:8.8.8.8                       error .../leaf.pem: verification failed
IP:100.64.0.1                    error .../leaf.pem: verification failed
== daemon log (TLS lines)
WARN rikuri_control::tls: TLS identity: the LAN address <public IPv4> is outside the household's private ranges; the certificate leaves it out, so open the node by its name
INFO rikuri_control_plane: node identity: ... ca_created=true server_certificate_issued=true server_certificate_names=["127.0.0.1", "::1", "localhost", "rikuri.local", "rikuri01.local", "srv2208811.local"]
```

The `421` for `rikuri.local` is the node refusing a host it does not serve yet (task 4): the certificate carries the name, the node does not answer to it. (`srv2208811.local` is this server's own hostname, which the daemon adds to its names.)

E6. Local full gate at `b19a7b3` (the change as pushed for PR #217), `RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh` on the agent server (no live node; Docker through the repo's scripts): exit 0, every step ran, including the UI build and render tests (step 8) and the smoke run (step 9).

```
smoke: RESULT PASS 29/29 checks
full-gate: warning: advisory audit: no token (GITHUB_TOKEN or GH_TOKEN), so the last run was not checked
full-gate: all 11 steps passed
```

Step 11 only warns and did not check the audit's age here (no token). CI's `Full gate (Ubuntu)` on the PR head is the reference; not yet observed when this was written.

E7. Repair 1 red run at `de99bb5` (two new tests plus a stub `name_in_household` that accepts every name), `safe-run.sh cargo test --locked -p rikuri-control --lib tls::`:

```
---- tls::tests::a_configured_name_outside_the_household_is_left_out_and_the_rest_serves stdout ----
assertion `left == right` failed:
  left: 0
 right: 2
---- tls::tests::name_in_household_matches_the_constraints stdout ----
assertion `left == right` failed: example.com: name_in_household and the CA's constraints disagree
  left: true
 right: false
test result: FAILED. 32 passed; 2 failed; 0 ignored; 0 measured; 282 filtered out
```

Both failures are assertions. Green at `2a407f9`: `34 passed; 0 failed`; `cargo fmt --all --check` clean; `cargo clippy --locked --all-targets -- -D warnings` finished with no warning.

E8. Repair 1 hand mutants (`mutate.sh`, each against `cargo test --locked -p rikuri-control --lib tls::` in `safe-run.sh`; all compile; script `$TMPDIR/t1-r1-mutants.sh`):

```
filter removed from san_names: CAUGHT
filter negated in san_names: CAUGHT
name log removed: CAUGHT
name log filter negated: CAUGHT
ip branch removed: CAUGHT
ip branch true: CAUGHT
exact match dropped: CAUGHT
suffix any: CAUGHT
suffix false: CAUGHT
any to all: CAUGHT
returns true: CAUGHT
returns false: CAUGHT
```

E9. The reviewer's reproduction on the repaired daemon (`cargo build --locked -p rikuri-control-plane` at `2a407f9`), `RIKURI_NAMES=example.com SAFE_RUN_ALLOW_NO_NAMESPACE=1 scripts/quality/safe-run.sh python3 scripts/quality/smoke.py --start control-plane/target/debug/rikuri-control-plane`, and again with `RIKURI_NAMES=rikuri01.local,8.8.8.8,example.com`:

```
PASS HTTPS 127.0.0.1:37597 certificate for localhost chains to the served CA
smoke: RESULT PASS 29/29 checks
smoke exit: 0
PASS HTTPS 127.0.0.1:37099 certificate for localhost chains to the served CA
smoke: RESULT PASS 29/29 checks
smoke exit: 0
```

E10. The real daemon with `RIKURI_NAMES=example.com,8.8.8.8,rikuri01.local` (script `$TMPDIR/t1-r1-daemon.sh`: a fresh state folder, HTTPS on `127.0.0.1:18443`, plain on `127.0.0.1:18080`; the server's public address replaced by `<public IPv4>`):

```
== the certificate served on 127.0.0.1:18443: its names
X509v3 Subject Alternative Name:
    IP Address:127.0.0.1, IP Address:0:0:0:0:0:0:0:1, DNS:localhost, DNS:rikuri.local, DNS:rikuri01.local, DNS:srv2208811.local
Verify return code: 0 (ok)
== curl trusting only the CA
localhost: exit 0 HTTP 200
rikuri.local: exit 0 HTTP 421
rikuri01.local: exit 0 HTTP 200
example.com: exit 60 HTTP 000
== daemon log (TLS and identity lines)
WARN rikuri_control::tls: TLS identity: the LAN address <public IPv4> is outside the household's private ranges; the certificate leaves it out, so open the node by its name
WARN rikuri_control::tls: TLS identity: the configured name 8.8.8.8 (RIKURI_NAMES) is outside the household's .local names and private ranges; the certificate leaves it out, so open the node by its .local name
WARN rikuri_control::tls: TLS identity: the configured name example.com (RIKURI_NAMES) is outside the household's .local names and private ranges; the certificate leaves it out, so open the node by its .local name
INFO rikuri_control_plane: node identity: ... ca_created=true server_certificate_issued=true server_certificate_names=["127.0.0.1", "::1", "localhost", "rikuri.local", "rikuri01.local", "srv2208811.local"]
```

`example.com` exits 60 (certificate does not name it): the name is left out, as intended; the rest of the certificate verifies.

E11. Local full gate at `81963fe` (repair 1 as pushed), `RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh` on the agent server: exit 0, all 11 steps ran (the UI build and render tests in step 8, the smoke run in step 9; rikuri-control's library `316 passed; 0 failed`). The `smoke: RESULT FAIL 1/1` line inside step 9 is the smoke subcommand's own negative test (`the_smoke_subcommand_fails_without_its_environment`), which passed.

```
smoke: RESULT PASS 29/29 checks
full-gate: warning: advisory audit: no token (GITHUB_TOKEN or GH_TOKEN), so the last run was not checked
full-gate: all 11 steps passed
```

CI's `Full gate (Ubuntu)` and `Rust mutants (changed lines)` on the repaired head are the reference; not yet observed when this was written.

E12. CI's `Rust mutants (changed lines)` at `e1aa4ca` (run 48843219921, conclusion `success`, head SHA `e1aa4ca92ab3686c2aa1a5aae73050c59d1ae8ec`): 30 mutants, 28 caught, 2 unviable, 0 missed, 0 timeout. Its `outcomes.json` (artifact `mutants-out`, downloaded with `gh run download 48843219921 -n mutants-out`, sha256 `109d4783…7e6d`) is kept as [evidence/2026-12-11-household-t1/ci-mutants-48843219921-outcomes.json](evidence/2026-12-11-household-t1/ci-mutants-48843219921-outcomes.json). Added after verifier round 2 returned NOT YET PROVEN only because the two unviable mutants could not be inspected (`~/reviews/rikurinode/pr217-e1aa4ca92-r2.md`). No code changed.

The two unviable mutants, from `unviable.txt`; `outcomes.json` records each as `"summary": "Unviable"`, failing in the `Build` phase (`cargo test --no-run --verbose --workspace --locked`, exit 101, 0.95 s), before any test ran:

```
crates/rikuri-control/src/tls.rs:246:5: replace household_constraints -> NameConstraints with Default::default()
crates/rikuri-control/src/tls.rs:422:5: replace load -> Result<Identity, TlsError> with Ok(Default::default())
```

The artifact holds no build logs, so the cause was reproduced here: each mutant's own CI diff (`diff/…line_246_col_5.diff`, `diff/…line_422_col_5.diff`) applied with `patch` to `tls.rs` at `e1aa4ca`, `cargo test --no-run --workspace --locked --offline`, the file restored after each (script `$TMPDIR/mut217/repro.sh`; worktree clean afterwards):

```
=== mutant ...line_246_col_5.diff
error[E0277]: the trait bound `NameConstraints: Default` is not satisfied
   --> crates/rikuri-control/src/tls.rs:246:5
exit(cargo test --no-run)=101
=== mutant ...line_422_col_5.diff
error[E0277]: the trait bound `tls::Identity: Default` is not satisfied
   --> crates/rikuri-control/src/tls.rs:422:8
exit(cargo test --no-run)=101
worktree restored: clean
```

Both are unviable because the return types have no `Default` (rcgen's `NameConstraints`, and `Identity`, which holds a rustls `ServerConfig`), not for an environmental reason. What they stand for is still tested:

- `household_constraints` giving no constraints: two hand mutants that compile, run against the workspace's `cargo test --locked --offline --no-fail-fast` in `safe-run.sh` at `e1aa4ca` (script `$TMPDIR/mut217/hand.sh`, file restored after each, worktree clean afterwards). Both fail as test assertions, not compile errors:

```
=== hand mutant: household_constraints -> empty NameConstraints (what Default would be)
test tls::tests::a_new_ca_carries_critical_name_constraints ... FAILED
test tls::tests::the_household_ca_signs_only_household_names ... FAILED
test result: FAILED. 314 passed; 2 failed; ...
=== hand mutant: household_constraints -> DNS names only, no IP ranges
test tls::tests::the_household_ca_signs_only_household_names ... FAILED
test result: FAILED. 315 passed; 1 failed; ...
```

- `load`: CI caught both of its mutants on changed lines (`tls.rs:454:47` and `tls.rs:457:52`, `delete !`, in `caught.txt`). A `load` returning a default identity cannot be written at all, so no test is needed for that.

Mutation result for this head: no missed or timed-out mutant; both unviable ones are compile errors, confirmed above.
