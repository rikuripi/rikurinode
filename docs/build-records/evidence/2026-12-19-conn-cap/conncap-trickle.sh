#!/usr/bin/env bash
# #232 recorded run: the body deadline on the real daemon. 32 TLS connections
# from one address send whole POST headers and one body byte, then wait.
#   conncap-trickle.sh <binary> <label>
set -u
BIN=$1 LABEL=$2
S=/home/hermes/.hermes/cache/scratch
D=$(mktemp -d -p "$S" "trickle-$LABEL.XXXX")
echo "== $LABEL: $BIN (sha256 $(sha256sum "$BIN" | cut -c1-16))"
env RIKURI_STATE_DIR="$D/state" RIKURI_LISTEN=127.0.0.1:18443 RIKURI_HTTP_LISTEN=127.0.0.1:18080 "$BIN" > "$D/daemon.log" 2>&1 &
PID=$!
for _ in $(seq 1 100); do curl -s -o /dev/null http://127.0.0.1:18080/ca.crt && break; sleep 0.2; done
python3 "$S/conncap-trickle.py" 18443 32 40
echo "after: fds $(ls /proc/$PID/fd | wc -l)"
kill $PID; wait $PID 2>/dev/null
echo "== end $LABEL"
