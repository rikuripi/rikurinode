#!/usr/bin/env bash
# #232 hand mutants over serve.rs, one at a time, file restored after each.
M="bash /home/hermes/.hermes/skills/software-development/rikuri-verifier/scripts/mutate.sh"
T="bash /home/hermes/.hermes/cache/scratch/conncap-strict.sh"
F=crates/rikuri-control/src/serve.rs
cd /home/hermes/wt/rikurinode-conn-cap/control-plane || exit 3
$M "M1 total >= -> >" $F 'counts.open >= self.limits.connections' 'counts.open > self.limits.connections' -- $T
$M "M2 per-peer >= -> >" $F 'from_peer >= self.limits.per_peer' 'from_peer > self.limits.per_peer' -- $T
$M "M3 || -> &&" $F 'self.limits.connections || from_peer' 'self.limits.connections && from_peer' -- $T
$M "M4 open not counted" $F '        counts.open += 1;' '' -- $T
$M "M5 peer not counted" $F 'counts.by_peer.insert(peer, from_peer + 1);' 'counts.by_peer.insert(peer, from_peer);' -- $T
$M "M6 drop keeps total" $F 'counts.open = counts.open.saturating_sub(1);' '' -- $T
$M "M7 drop keeps peer" $F '*n = n.saturating_sub(1);' '' -- $T
$M "M8 n==0 -> n==1" $F 'if *n == 0 {' 'if *n == 1 {' -- $T
$M "M9 peer never forgotten" $F 'counts.by_peer.remove(&self.peer);' '' -- $T
$M "M10 refusal not counted" $F 'counts.report.refused += 1;' '' -- $T
$M "M11 refusal time not kept" $F 'counts.report.last_refused_unix = unix_now();' '' -- $T
$M "M12 loop does not count failure" $F '                    gate.accept_failed();' '' -- $T
$M "M13 failure not counted" $F 'counts.report.accept_failed += 1;' '' -- $T
$M "M14 failure time not kept" $F 'counts.report.last_accept_failed_unix = unix_now();' '' -- $T
$M "M15 deadline never fires" $F 'if this.sleep.as_mut().poll(cx).is_ready() {' 'if false {' -- $T
$M "M16 deadline is the header timeout" $F 'sleep: Box::pin(tokio::time::sleep(body)),' 'sleep: Box::pin(tokio::time::sleep(HEADER_TIMEOUT)),' -- $T
$M "M17 place freed before served" $F '                            served.await;
                            drop(admitted);' '                            drop(admitted);
                            served.await;' -- $T
$M "M18 256 -> 255" $F 'connections: 256,' 'connections: 255,' -- $T
$M "M19 32 -> 33" $F 'per_peer: 32,' 'per_peer: 33,' -- $T
$M "M20 30 s -> 31 s" $F 'body: Duration::from_secs(30),' 'body: Duration::from_secs(31),' -- $T
$M "M21 body read error not passed on" $F 'return Poll::Ready(frame.map(|f| f.map_err(Into::into)));' 'return Poll::Ready(None);' -- $T
$M "M22 refused connection kept (admit always)" $F '            return None;
        }
        counts.open += 1;' '        }
        counts.open += 1;' -- $T
echo BATCH DONE
