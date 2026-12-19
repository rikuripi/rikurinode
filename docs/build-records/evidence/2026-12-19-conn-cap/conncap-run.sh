#!/usr/bin/env bash
# #232 recorded run: the real daemon under `ulimit -n 1024` (systemd's default
# soft limit, the red-team's setting), 1100 silent connections held from 40
# loopback addresses (or SPREAD), and the owner's request from another address meanwhile.
#   conncap-run.sh <binary> <label>
set -u
BIN=$1 LABEL=$2 SPREAD=${3:-40}
S=/home/hermes/.hermes/cache/scratch
D=$(mktemp -d -p "$S" "run-$LABEL.XXXX")
echo "== $LABEL: $BIN (sha256 $(sha256sum "$BIN" | cut -c1-16))"
(
  ulimit -n 1024
  exec env RIKURI_STATE_DIR="$D/state" RIKURI_LISTEN=127.0.0.1:18443 RIKURI_HTTP_LISTEN=127.0.0.1:18080 \
    RUST_LOG=info "$BIN" > "$D/daemon.log" 2>&1
) &
PID=$!
for _ in $(seq 1 100); do curl -s -o /dev/null http://127.0.0.1:18080/ca.crt && break; sleep 0.2; done
curl -s http://127.0.0.1:18080/ca.crt > "$D/ca.pem"
echo "daemon pid $PID, open-file limit: $(grep 'Max open files' /proc/$PID/limits)"
echo "before: fds $(ls /proc/$PID/fd | wc -l), $(grep VmRSS /proc/$PID/status)"
owner() {
  curl -s -o /dev/null -w "owner GET /api/setup from 127.0.0.2: HTTP %{http_code} in %{time_total}s\n" \
    --max-time 5 --interface 127.0.0.2 --resolve localhost:18443:127.0.0.1 --cacert "$D/ca.pem" \
    https://localhost:18443/api/setup || echo "owner GET /api/setup from 127.0.0.2: FAILED (curl exit $?)"
}
owner
python3 "$S/conncap-hold.py" 127.0.0.1 18443 1100 10 "$SPREAD" 6 &
HOLD=$!
sleep 3
echo "while held: fds $(ls /proc/$PID/fd | wc -l), $(grep VmRSS /proc/$PID/status)"
owner
wait $HOLD
sleep 1
echo "after release: fds $(ls /proc/$PID/fd | wc -l)"
owner
kill $PID; wait $PID 2>/dev/null
echo "log: 'accept failed' lines: $(grep -c 'accept failed' "$D/daemon.log"); 'connection refused: too many open' lines: $(grep -c 'connection refused: too many open' "$D/daemon.log")"
grep -m1 'connection refused: too many open' "$D/daemon.log" | cut -c1-300
grep -m1 'accept failed' "$D/daemon.log" | cut -c1-300
echo "== end $LABEL"
