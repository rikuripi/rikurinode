#!/usr/bin/env bash
# Strict test run for #232's hand mutants: exit 1 only when a test failed
# (or the run timed out); a compile error exits 0 and so shows as SURVIVED.
cd /home/hermes/wt/rikurinode-conn-cap/control-plane || exit 3
source ~/.cargo/env
out=$(timeout 300 ../scripts/quality/safe-run.sh cargo test --locked --offline -p rikuri-control --lib serve:: 2>&1; echo "rc=$?")
out2=$(timeout 300 ../scripts/quality/safe-run.sh cargo test --locked --offline -p rikuri-control --test conn_cap 2>&1; echo "rc=$?")
all="$out
$out2"
if grep -q "test result: FAILED" <<<"$all" || grep -q "rc=124" <<<"$all"; then exit 1; fi
if grep -q "error\[E\|could not compile" <<<"$all"; then echo "COMPILE ERROR" >&2; exit 0; fi
exit 0
