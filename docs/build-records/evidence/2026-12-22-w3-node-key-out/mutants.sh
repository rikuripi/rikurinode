#!/bin/bash
# W3 hand mutants, from control-plane/. A mutant is CAUGHT only when a test
# failed (strict: `test result: FAILED` in the output); a compile error is
# reported as INVALID by the strict wrapper (exit 3), not as evidence.
set -u
S=/home/hermes/.hermes/skills/software-development/rikuri-verifier/scripts
cd /home/hermes/wt/rikurinode-w3/control-plane || exit 1
strict() {
  out=$(timeout 600 ../scripts/quality/safe-run.sh ../scripts/cargo.sh test --locked --offline -p rikuri-control 2>&1)
  if echo "$out" | grep -q 'test result: FAILED'; then return 1; fi
  if echo "$out" | grep -q '^error'; then echo "INVALID (compile error)" >&2; return 0; fi
  return 0
}
export -f strict
run() { bash "$S/mutate.sh" "$1" "$2" "$3" "$4" -- bash -c strict; }
B=crates/rikuri-control/src/boot.rs
C=crates/rikuri-control/src/console.rs
T=crates/rikuri-control/src/tls.rs
run "m1 finish_leave never finishes" $B 'if dir.read(LEAVING)?.is_none() {
        return Ok(false);' 'if true {
        return Ok(false);'
run "m2 finish_leave on every boot" $B 'if dir.read(LEAVING)?.is_none() {' 'if dir.read(LEAVING)?.is_some() {'
run "m3 earlier node key not a first file" $B '    EARLIER_NODE_KEY,
];' '    tls::SERVER_META,
];'
run "m4 drill ignores a lost identity" $C '"drill") && !identity_lost(dir)' '"drill") || !identity_lost(dir)'
run "m5 rikuri.local back in san_names" $T '    all.push("127.0.0.1".to_owned());' '    all.push("rikuri.local".to_owned());
    all.push("127.0.0.1".to_owned());'
run "m6 finish_join via LEAVING's forget" $B 'forget(dir, JOINING)?;' 'forget(dir, LEAVING)?;'
