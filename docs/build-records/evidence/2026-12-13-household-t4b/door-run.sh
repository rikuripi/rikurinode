#!/usr/bin/env bash
# Household task 4, verifier r1 I1 of #223: the real daemon's front door
# follows the name. One daemon (A, 10.9.0.1) in its own network namespace,
# set up as two-daemons.sh does; a second namespace (10.9.0.2) only sends a
# foreign claim of rikuri.local. Run as:
#   unshare -Urnm --propagation private bash door-run.sh
# Nothing here leaves the namespaces; the state folder is scratch.
set -u
W=/home/hermes/.hermes/cache/scratch/door1
BIN=/home/hermes/wt/rikurinode-household-t4b/control-plane/target/debug/rikuri-control-plane
HERE=$(cd "$(dirname "$0")" && pwd)
PASS='correct horse battery staple'
rm -rf "$W"; mkdir -p "$W/a/sys"
say() { printf '\n=== %s  %s\n' "$(date -u +%H:%M:%S.%3N)" "$*"; }

ip link set lo up
unshare -n sleep 600 & PB=$!
sleep 0.3
ip link add veth-a type veth peer name veth-b netns "$PB"
ip addr add 10.9.0.1/24 dev veth-a; ip link set veth-a up
ip route add default via 10.9.0.2
nsenter -t "$PB" -n sh -c 'ip link set lo up; ip addr add 10.9.0.2/24 dev veth-b; ip link set veth-b up; ip route add default via 10.9.0.1'
printf '127.0.0.1 localhost\n10.9.0.1 rikuri01.local\n' > "$W/hosts"
idx=$(ip -o link show veth-a | cut -d: -f1)
mkdir -p "$W/a/sys/veth-a"; ln -s /nonexistent "$W/a/sys/veth-a/device"; echo "$idx" > "$W/a/sys/veth-a/ifindex"
echo rikuri01 > "$W/a/hostname"

inner="mount -t tmpfs tmpfs /run && mount --bind $W/a/sys /sys/class/net && mount --bind $W/hosts /etc/hosts && mount --bind $W/a/hostname /etc/hostname && exec env RIKURI_STATE_DIR=$W/a/state RIKURI_LISTEN=10.9.0.1:443 RIKURI_HTTP_LISTEN=10.9.0.1:80 RUST_LOG=info timeout -s TERM 300 $BIN"
unshare -m --propagation private sh -c "$inner" >> "$W/a/log" 2>&1 &
echo $! > "$W/a/pid"
sleep 3
curl -s -m 5 "http://10.9.0.1/ca.crt" -o "$W/ca.pem"
door() {
  curl -s -m 2 --cacert "$W/ca.pem" --resolve rikuri.local:443:10.9.0.1 -o /dev/null \
    -w '%{http_code}' https://rikuri.local/api/setup
}

say "unclaimed: rikuri.local at A"
echo "rikuri.local: HTTP $(door)"

say "claim A; then rikuri.local asked every 0.1 s for 10 s (only changes printed)"
code=$(env RIKURI_STATE_DIR="$W/a/state" "$BIN" rearm-claim | sed -n 's/^claim code: //p')
curl -s -m 10 --cacert "$W/ca.pem" --resolve rikuri01.local:443:10.9.0.1 \
  -H 'Origin: https://rikuri01.local' -H 'Content-Type: application/json' \
  -o /dev/null -w "claim: HTTP %{http_code}\n" \
  -d "{\"code\":\"$code\",\"password\":\"$PASS\"}" https://rikuri01.local/api/claim
last=
for _ in $(seq 1 100); do
  s=$(door)
  if [ "$s" != "$last" ]; then echo "$(date -u +%H:%M:%S.%3N) rikuri.local: HTTP $s"; last=$s; fi
  sleep 0.1
done

say "another device claims the name (from 10.9.0.2); then rikuri.local every 0.1 s for 3 s"
nsenter -t "$PB" -n python3 "$HERE/mdns-claim.py"
last=
for _ in $(seq 1 30); do
  s=$(door)
  if [ "$s" != "$last" ]; then echo "$(date -u +%H:%M:%S.%3N) rikuri.local: HTTP $s"; last=$s; fi
  sleep 0.1
done

say "stop A"
kill -TERM "$(cat $W/a/pid)" 2>/dev/null; sleep 3; kill "$PB" 2>/dev/null
say "A's log (rikuri.local lines)"
grep -E 'rikuri.local' "$W/a/log" | grep -v 'names=' | cut -c1-200
