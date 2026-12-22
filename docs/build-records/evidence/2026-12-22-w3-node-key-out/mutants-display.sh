#!/bin/bash
# W3 evidence phase: the mutant CI's changed-lines run missed at ba6642a
# (boot.rs `<impl fmt::Display for BootError>::fmt -> Ok(Default::default())`)
# and one per arm, against `boot::tests::a_boot_error_says_its_cause`. From
# control-plane/. CAUGHT only when a test failed (strict); a compile error is
# reported as INVALID, not as evidence.
set -u
S=/home/hermes/.hermes/skills/software-development/rikuri-verifier/scripts
cd /home/hermes/wt/rikurinode-w3/control-plane || exit 1
strict() {
  out=$(timeout 600 ../scripts/quality/safe-run.sh ../scripts/cargo.sh test --locked --offline -p rikuri-control --lib boot::tests 2>&1)
  if echo "$out" | grep -q 'test result: FAILED'; then return 1; fi
  if echo "$out" | grep -q '^error'; then echo "INVALID (compile error)" >&2; return 0; fi
  return 0
}
export -f strict
echo "baseline:"; strict && echo "baseline green" || echo "BASELINE RED"
run() { bash "$S/mutate.sh" "$1" "$2" "$3" "$4" -- bash -c strict; }
B=crates/rikuri-control/src/boot.rs
run "m7 BootError::fmt -> Ok(Default::default()) (CI's missed mutant)" $B '        match self {
            BootError::State(e) => write!(f, "{e}"),
            BootError::Random(e) => write!(f, "{e}"),
            BootError::Tls(e) => write!(f, "{e}"),
            BootError::Claim(e) => write!(f, "{e}"),
        }' '        Ok(Default::default())'
run "m8 State arm says nothing" $B 'BootError::State(e) => write!(f, "{e}"),' 'BootError::State(_) => Ok(()),'
run "m9 Random arm says nothing" $B 'BootError::Random(e) => write!(f, "{e}"),' 'BootError::Random(_) => Ok(()),'
run "m10 Tls arm says nothing" $B 'BootError::Tls(e) => write!(f, "{e}"),' 'BootError::Tls(_) => Ok(()),'
run "m11 Claim arm says nothing" $B 'BootError::Claim(e) => write!(f, "{e}"),' 'BootError::Claim(_) => Ok(()),'
