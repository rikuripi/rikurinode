#!/usr/bin/env bash
# #232: the daemon's memory and descriptors with 256 TLS connections held
# open mid-request from 8 addresses (the cap), on this host.
set -u
BIN=$1
S=/home/hermes/.hermes/cache/scratch
D=$(mktemp -d -p "$S" "measure.XXXX")
env RIKURI_STATE_DIR="$D/state" RIKURI_LISTEN=127.0.0.1:18443 RIKURI_HTTP_LISTEN=127.0.0.1:18080 "$BIN" > "$D/daemon.log" 2>&1 &
PID=$!
for _ in $(seq 1 100); do curl -s -o /dev/null http://127.0.0.1:18080/ca.crt && break; sleep 0.2; done
echo "idle: fds $(ls /proc/$PID/fd | wc -l), $(grep VmRSS /proc/$PID/status), $(grep Threads /proc/$PID/status)"
python3 "$S/conncap-trickle.py" 18443 256 12 8 &
T=$!
sleep 8
echo "256 TLS mid-request: fds $(ls /proc/$PID/fd | wc -l), $(grep VmRSS /proc/$PID/status), $(grep VmHWM /proc/$PID/status), $(grep Threads /proc/$PID/status)"
wait $T
kill $PID; wait $PID 2>/dev/null
echo "host: $(nproc) CPUs, $(grep MemTotal /proc/meminfo)"
