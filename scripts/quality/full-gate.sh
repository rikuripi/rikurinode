#!/usr/bin/env bash
# The full gate: the same script locally and in CI (.github/workflows/ci.yml),
# so their results cannot drift. Every step must pass; none is skipped.
# The Rust steps joined with the first code (AGENTS.md > Verification by
# maturity); the debt ratchet joined step 4 with B0.3, and the smoke run step 9
# (scripts/quality/smoke.py). The last
# step only warns: the weekly advisory audit's last success on main is seen,
# or its absence is (TEST-05); a stale audit is not this change's fault.
# Records: docs/build-records/2026-10-10-bootstrap.md,
# docs/build-records/2026-10-12-b0-1-control-plane-workspace.md,
# docs/build-records/2026-10-21-weekly-advisory-audit.md,
# docs/build-records/2026-11-11-5c3a-ui-pipeline.md (the setup pages, step 8),
# docs/build-records/2026-12-07-b0-3-debt-ratchet.md (the debt ratchet, step 4)
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

SHELLCHECK_VERSION=0.11.0
GITLEAKS_VERSION=8.30.1
CARGO_DENY_VERSION=0.20.2
# The Rust version is spelled once, in rust-toolchain.toml; rustup installs it.
RUST_VERSION="$(sed -n 's/^channel = "\(.*\)"$/\1/p' rust-toolchain.toml)"
CARGO=(scripts/cargo.sh)   # cargo with its cache in the checkout (D24)
MANIFEST=control-plane/Cargo.toml
step() { printf '\n== %s\n' "$1"; }
fail() { echo "full-gate: $1" >&2; exit 1; }

step "1/11 pinned tools"
command -v python3 >/dev/null || fail "python3 is missing"
# The setup pages build and render in pinned images (scripts/quality/ui.sh).
command -v docker >/dev/null || fail "docker is missing"
sc="$(shellcheck --version 2>/dev/null | sed -n 's/^version: //p')" || true
[ "$sc" = "$SHELLCHECK_VERSION" ] || fail "shellcheck $SHELLCHECK_VERSION required, found '${sc:-none}'"
gl="$(gitleaks version 2>/dev/null)" || true
[ "$gl" = "$GITLEAKS_VERSION" ] || fail "gitleaks $GITLEAKS_VERSION required, found '${gl:-none}'"
[ -n "$RUST_VERSION" ] || fail "rust-toolchain.toml names no channel"
rc="$("${CARGO[@]}" --version 2>/dev/null | awk '{print $2}')" || true
[ "$rc" = "$RUST_VERSION" ] || fail "cargo $RUST_VERSION required (rust-toolchain.toml; rustup installs it), found '${rc:-none}'"
cd_="$(cargo-deny --version 2>/dev/null | awk '{print $2}')" || true
[ "$cd_" = "$CARGO_DENY_VERSION" ] || fail "cargo-deny $CARGO_DENY_VERSION required, found '${cd_:-none}'"

step "2/11 AI-session guard: wired to the tools in its matcher, hooks on; policy as generated; every example and failure mode"
python3 scripts/quality/check_guard_wiring.py || fail "the guard is not wired (above)"
python3 scripts/quality/guard_policy.py --check || fail "the guard policy was edited by hand (above)"
python3 -m unittest discover -s .claude/hooks -p 'test_*.py'

step "3/11 the quality tools' own tests (hygiene, guard wiring, guard policy, test-safety layer), and the OS image check's"
python3 -m unittest discover -s scripts/quality/tests -p 'test_*.py'
python3 -m unittest discover -s image/tests -p 'test_*.py'

step "4/11 repository hygiene: nothing tracked that belongs on the machine; known debt forms held at their floors"
python3 scripts/quality/repo_hygiene.py .
# Against the commit this change left origin/main at: a floor only falls.
python3 scripts/quality/debt_ratchet.py --base origin/main .

step "5/11 shell lint"
shellcheck --severity=style scripts/quality/*.sh scripts/quality/hooks/* scripts/cargo.sh

step "6/11 whitespace errors in every tracked file, committed or not"
git diff --check "$(git hash-object -t tree /dev/null)" HEAD
git diff HEAD --check

step "7/11 secret scan of history"
scripts/quality/secret-scan.sh

step "8/11 the setup pages: locked packages, type check and build, then the render tests at phone, tablet and desktop widths (pinned images, no network after the install)"
scripts/quality/ui.sh build
scripts/quality/ui.sh test

step "9/11 Rust: dependencies as locked, formatted, clippy clean (warnings are errors), tests green inside the test-safety layer; then the smoke run against the built daemon"
"${CARGO[@]}" fetch --locked --manifest-path "$MANIFEST"
"${CARGO[@]}" fmt --all --check --manifest-path "$MANIFEST"
"${CARGO[@]}" clippy --workspace --all-targets --locked --offline --manifest-path "$MANIFEST" -- -D warnings
# No network inside the layer: --offline makes a missing crate a failure, not a hang.
scripts/quality/safe-run.sh "${CARGO[@]}" test --workspace --locked --offline --manifest-path "$MANIFEST"
# B0.3: the daemon itself, started on loopback with a scratch state folder:
# every port, page and API answer by its content marker
# (docs/build-records/2026-12-08-b0-3-smoke.md).
"${CARGO[@]}" build --locked --offline -p rikuri-control-plane --manifest-path "$MANIFEST"
scripts/quality/safe-run.sh python3 scripts/quality/smoke.py --start control-plane/target/debug/rikuri-control-plane

step "10/11 Rust dependencies: licences, advisories, bans and sources (control-plane/deny.toml)"
"${CARGO[@]}" deny --manifest-path "$MANIFEST" --locked check

step "11/11 the weekly advisory audit's last run on main (TEST-05: warns when older than eight days, failed or unreadable; never fails the gate)"
python3 scripts/quality/advisory_audit_age.py

printf '\nfull-gate: all 11 steps passed\n'
