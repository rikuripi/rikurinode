#!/usr/bin/env bash
# #232 repair 1 (verifier r1 I-1): CI's four surviving cargo-mutants over the
# Deadline body, applied by hand, file restored after each.
M="bash /home/hermes/.hermes/skills/software-development/rikuri-verifier/scripts/mutate.sh"
T="bash /home/hermes/wt/rikurinode-conn-cap/docs/build-records/evidence/2026-12-19-conn-cap/conncap-strict.sh"
F=crates/rikuri-control/src/serve.rs
cd /home/hermes/wt/rikurinode-conn-cap/control-plane || exit 3
echo "baseline:"; if $T; then echo "baseline green"; else echo "BASELINE RED"; exit 1; fi
$M "R1 BodyTooSlow::fmt -> Ok(Default::default())" $F 'f.write_str("the request body did not arrive in time")' 'Ok(Default::default())' -- $T
$M "R2 is_end_stream -> true" $F 'self.inner.is_end_stream()' 'true' -- $T
$M "R3 is_end_stream -> false" $F 'self.inner.is_end_stream()' 'false' -- $T
$M "R4 size_hint -> Default::default()" $F 'self.inner.size_hint()' 'Default::default()' -- $T
