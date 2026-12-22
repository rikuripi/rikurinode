#!/bin/bash
# The baseline for mutants.sh: the same strict command on the unmutated tree
# must exit 0, or every CAUGHT above is meaningless.
set -u
cd /home/hermes/wt/rikurinode-w3/control-plane || exit 1
strict() {
  out=$(timeout 600 ../scripts/quality/safe-run.sh ../scripts/cargo.sh test --locked --offline -p rikuri-control 2>&1)
  echo "$out" | grep -E '^test result' | awk '{s+=$4; f+=$6} END {print "passed", s, "failed", f}'
  if echo "$out" | grep -q 'test result: FAILED'; then return 1; fi
  return 0
}
export -f strict
bash -c strict
echo "baseline exit: $?"
