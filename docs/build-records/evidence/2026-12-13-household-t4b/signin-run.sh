#!/usr/bin/env bash
# Household task 4, verifier I1 at ecb6d5f (owner 2026-12-15): the real
# daemon has no cross-node sign-in. One daemon (A, 10.9.0.1) in its own
# network namespace, as door-run.sh sets it up; it is claimed, then asked
# for the removed ticket routes and page, and signed in with the password.
# Run as:
#   unshare -Urnm --propagation private bash signin-run.sh
# Nothing here leaves the namespaces; the state folder is scratch.
set -u
W=/home/hermes/.hermes/cache/scratch/signin1
BIN=/home/hermes/wt/rikurinode-household-t4b/control-plane/target/debug/rikuri-control-plane
PASS='correct horse battery staple'
rm -rf "$W"; mkdir -p "$W/a/sys"
say() { printf '\n=== %s  %s\n' "$(date -u +%H:%M:%S)" "$*"; }

ip link set lo up
unshare -n sleep 120 & PB=$!
sleep 0.3
ip link add veth-a type veth peer name veth-b netns "$PB"
ip addr add 10.9.0.1/24 dev veth-a; ip link set veth-a up
nsenter -t "$PB" -n sh -c 'ip link set lo up; ip addr add 10.9.0.2/24 dev veth-b; ip link set veth-b up'
printf '127.0.0.1 localhost\n10.9.0.1 rikuri01.local\n' > "$W/hosts"
idx=$(ip -o link show veth-a | cut -d: -f1)
mkdir -p "$W/a/sys/veth-a"; ln -s /nonexistent "$W/a/sys/veth-a/device"; echo "$idx" > "$W/a/sys/veth-a/ifindex"
echo rikuri01 > "$W/a/hostname"

inner="mount -t tmpfs tmpfs /run && mount --bind $W/a/sys /sys/class/net && mount --bind $W/hosts /etc/hosts && mount --bind $W/a/hostname /etc/hostname && exec env RIKURI_STATE_DIR=$W/a/state RIKURI_LISTEN=10.9.0.1:443 RIKURI_HTTP_LISTEN=10.9.0.1:80 RUST_LOG=info timeout -s TERM 60 $BIN"
unshare -m --propagation private sh -c "$inner" >> "$W/a/log" 2>&1 &
echo $! > "$W/a/pid"
sleep 3
curl -s -m 5 "http://10.9.0.1/ca.crt" -o "$W/ca.pem"
at() {
  curl -s -m 10 --cacert "$W/ca.pem" --resolve rikuri01.local:443:10.9.0.1 \
    -H 'Origin: https://rikuri01.local' -H 'Content-Type: application/json' "$@"
}

say "claim A"
code=$(env RIKURI_STATE_DIR="$W/a/state" "$BIN" rearm-claim | sed -n 's/^claim code: //p')
at -o /dev/null -w "claim: HTTP %{http_code}\n" \
  -d "{\"code\":\"$code\",\"password\":\"$PASS\"}" https://rikuri01.local/api/claim

say "the removed ticket exchange: POST /api/session/ticket (status, any Set-Cookie)"
at -D "$W/h1" -o /dev/null -w "HTTP %{http_code}\n" -d '{"ticket":"eyJib2R5IjoiZm9yZ2VkIn0"}' \
  https://rikuri01.local/api/session/ticket
grep -ci '^set-cookie' "$W/h1" | sed 's/^/set-cookie lines: /'
say "the removed ticket issuance: POST /api/household/ticket"
at -o /dev/null -w "HTTP %{http_code}\n" -d '{"node":"rikuri02"}' https://rikuri01.local/api/household/ticket
say "the removed landing page: GET /ticket"
at -o /dev/null -w "HTTP %{http_code}\n" https://rikuri01.local/ticket
say "each node asks for the password itself: POST /api/session with it"
at -D "$W/h2" -o /dev/null -w "HTTP %{http_code}\n" -d "{\"password\":\"$PASS\"}" https://rikuri01.local/api/session
grep -ci '^set-cookie' "$W/h2" | sed 's/^/set-cookie lines: /'
say "the sign-in page another node's Open leads to: GET /signin"
at -o /dev/null -w "HTTP %{http_code}\n" https://rikuri01.local/signin

say "stop A"
kill -TERM "$(cat $W/a/pid)" 2>/dev/null; sleep 2; kill "$PB" 2>/dev/null
say "A's log (ticket, sign-in and route lines)"
grep -iE 'ticket|signed in|route' "$W/a/log" | cut -c1-200
