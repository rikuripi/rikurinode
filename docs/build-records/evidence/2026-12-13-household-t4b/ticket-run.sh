#!/usr/bin/env bash
# Household task 4, part (f): a one-time sign-in ticket between two real
# control-plane daemons, set up as two-daemons.sh sets them up (each in its own
# network namespace joined by a veth pair, an empty /run, its own
# /etc/hostname and /etc/hosts, a /sys/class/net view listing its veth as a
# device link). Run as:
#   unshare -Urnm --propagation private bash ticket-run.sh
# Nothing here leaves the namespaces; the state folders are scratch.
set -u
W=/home/hermes/.hermes/cache/scratch/ticket3
BIN=/home/hermes/wt/rikurinode-household-t4b/control-plane/target/debug/rikuri-control-plane
PASS='correct horse battery staple'
rm -rf "$W"; mkdir -p "$W/a" "$W/b"
say() { printf '\n=== %s  %s\n' "$(date -u +%H:%M:%S)" "$*"; }

ip link set lo up
unshare -n sleep 3000 & PB=$!
sleep 0.3
ip link add veth-a type veth peer name veth-b netns "$PB"
ip addr add 10.9.0.1/24 dev veth-a; ip link set veth-a up
ip route add default via 10.9.0.2
nsenter -t "$PB" -n sh -c 'ip link set lo up; ip addr add 10.9.0.2/24 dev veth-b; ip link set veth-b up; ip route add default via 10.9.0.1'
inB() { nsenter -t "$PB" -n "$@"; }

printf '127.0.0.1 localhost\n10.9.0.1 rikuri01.local\n10.9.0.2 rikuri02.local\n' > "$W/hosts"
for n in a b; do
  if [ $n = a ]; then link=veth-a; idx=$(ip -o link show veth-a | cut -d: -f1); name=rikuri01
  else link=veth-b; idx=$(inB ip -o link show veth-b | cut -d: -f1); name=rikuri02; fi
  mkdir -p "$W/$n/sys/$link"; ln -s /nonexistent "$W/$n/sys/$link/device"; echo "$idx" > "$W/$n/sys/$link/ifindex"
  echo "$name" > "$W/$n/hostname"
done

start() {
  local n=$1 ip
  [ "$n" = a ] && ip=10.9.0.1 || ip=10.9.0.2
  local inner="mount -t tmpfs tmpfs /run && mount --bind $W/$n/sys /sys/class/net && mount --bind $W/hosts /etc/hosts && mount --bind $W/$n/hostname /etc/hostname && exec env RIKURI_STATE_DIR=$W/$n/state RIKURI_LISTEN=$ip:443 RIKURI_HTTP_LISTEN=$ip:80 RUST_LOG=info timeout -s TERM 600 $BIN"
  if [ "$n" = a ]; then unshare -m --propagation private sh -c "$inner" >> "$W/$n/log" 2>&1 &
  else nsenter -t "$PB" -n unshare -m --propagation private sh -c "$inner" >> "$W/$n/log" 2>&1 & fi
  echo $! > "$W/$n/pid"
}
sub() { local n=$1; shift; env RIKURI_STATE_DIR="$W/$n/state" "$BIN" "$@"; }
ipof() { [ "$1" = a ] && echo 10.9.0.1 || echo 10.9.0.2; }
nameof() { [ "$1" = a ] && echo rikuri01.local || echo rikuri02.local; }
run_in() { if [ "$1" = a ]; then shift; "$@"; else shift; inB "$@"; fi; }
# post <ns> <node> <host> <path> <json> [curl args]: status and body.
post() {
  local from=$1 to=$2 host=$3 path=$4 json=$5; shift 5
  run_in "$from" curl -s -m 10 --cacert "$W/$to/ca.pem" --resolve "$host:443:$(ipof "$to")" \
    -H "Origin: https://$host" -H 'Content-Type: application/json' -w ' [HTTP %{http_code}]' \
    "$@" -d "$json" "https://$host$path"; echo
}
get() {
  local from=$1 to=$2 host=$3 path=$4; shift 4
  run_in "$from" curl -s -m 10 --cacert "$W/$to/ca.pem" --resolve "$host:443:$(ipof "$to")" \
    -w ' [HTTP %{http_code}]' "$@" "https://$host$path"; echo
}
mdns_ask() { run_in "$1" python3 "$(dirname "$0")/mdns-ask.py" 2; }

say "start both daemons, claim both"
start a; start b; sleep 3
for n in a b; do
  run_in $n curl -s -m 5 "http://$(ipof $n)/ca.crt" -o "$W/$n/ca.pem"
  code=$(sub $n rearm-claim | sed -n 's/^claim code: //p')
  post $n $n "$(nameof $n)" /api/claim "{\"code\":\"$code\",\"password\":\"$PASS\"}" -o /dev/null
done
say "one household: both registries list A (joined 1) and B (joined 2)"
for n in a b; do
  uuid=$(sed -n 's/.*"uuid": *"\([^"]*\)".*/\1/p' "$W/$n/state/node-uuid.json")
  key=$(openssl pkey -inform DER -in "$W/$n/state/node-key.der" -pubout -outform DER | tail -c 97 | base64 -w0)
  echo "$uuid" > "$W/$n/uuid"; echo "$key" > "$W/$n/key"
done
reg="{\"version\":2,\"nodes\":[{\"uuid\":\"$(cat $W/a/uuid)\",\"name\":\"rikuri01\",\"key\":\"$(cat $W/a/key)\",\"joined\":1,\"removed\":false,\"pending\":false},{\"uuid\":\"$(cat $W/b/uuid)\",\"name\":\"rikuri02\",\"key\":\"$(cat $W/b/key)\",\"joined\":2,\"removed\":false,\"pending\":false}]}"
for n in a b; do printf '%s' "$reg" > "$W/$n/state/household.json.tmp"; mv "$W/$n/state/household.json.tmp" "$W/$n/state/household.json"; done
# Both started together, so each waits out the election's 90 s start window
# before the earliest-joined running node takes the name.
sleep 100
H=$(mdns_ask a | sed -n 's/.* A //p' | head -1)
if [ "$H" = 10.9.0.1 ]; then H=a; O=b; elif [ "$H" = 10.9.0.2 ]; then H=b; O=a; else
  say "nobody answers rikuri.local: stopping"
  kill -TERM "$(cat $W/a/pid)" "$(cat $W/b/pid)" 2>/dev/null; sleep 4; kill "$PB"; exit 1
fi
ON=$(nameof $O); ON=${ON%.local}
say "rikuri.local is answered by $H ($(ipof $H)); the other node is $O ($ON)"

say "the owner signs in at rikuri.local (the host), with the password"
post "$H" "$H" rikuri.local /api/session "{\"password\":\"$PASS\"}" -c "$W/front.cookies" -o "$W/front.json"
csrf=$(sed -n 's/.*"csrf_token":"\([^"]*\)".*/\1/p' "$W/front.json")
echo "csrf token read: ${csrf:+yes}"

# Since the review's I1 at cb2dd57 (owner, 2026-12-14) the named node takes a
# ticket only from the node it itself hears hosting rikuri.local; the host's
# heartbeat saying so reaches it up to one 30 s round after the takeover.
say "a ticket at once after the takeover ($ON may not have heard the host's hosting beat yet)"
post "$H" "$H" rikuri.local /api/household/ticket "{\"node\":\"$ON\"}" -b "$W/front.cookies" -H "X-CSRF-Token: $csrf" -o "$W/early.json"
early=$(sed -n 's/.*"url":"[^#]*#\([^"]*\)".*/\1/p' "$W/early.json")
post "$O" "$O" "$ON.local" /api/session/ticket "{\"ticket\":\"$early\"}" -o /dev/null
say "wait 31 s: one heartbeat round, so $ON hears the host say it hosts"
sleep 31

say "the host issues a ticket for $ON"
post "$H" "$H" rikuri.local /api/household/ticket "{\"node\":\"$ON\"}" -b "$W/front.cookies" -H "X-CSRF-Token: $csrf" -o "$W/issued.json"
url=$(sed -n 's/.*"url":"\([^"]*\)".*/\1/p' "$W/issued.json")
ticket=${url#*#}
echo "link: ${url%%#*}#<ticket of ${#ticket} characters>"

say "the link's page at $ON is the secure app"
get "$O" "$O" "$ON.local" /ticket -o /dev/null

say "$ON exchanges the ticket for its own session"
post "$O" "$O" "$ON.local" /api/session/ticket "{\"ticket\":\"$ticket\"}" -c "$W/other.cookies" -o /dev/null
say "signed in at $ON with that session (GET /api/session)"
get "$O" "$O" "$ON.local" /api/session -b "$W/other.cookies" -o /dev/null
say "the same ticket again: refused"
post "$O" "$O" "$ON.local" /api/session/ticket "{\"ticket\":\"$ticket\"}"
say "the ticket at the host, which it does not name: refused"
post "$H" "$H" "$(nameof $H)" /api/session/ticket "{\"ticket\":\"$ticket\"}"
say "a ticket asked of $ON, which does not answer rikuri.local: refused"
post "$O" "$O" "$ON.local" /api/household/ticket "{\"node\":\"$(nameof $H | sed 's/.local$//')\"}" -b "$W/other.cookies" \
  -H "X-CSRF-Token: $(get "$O" "$O" "$ON.local" /api/session -b "$W/other.cookies" | sed -n 's/.*"csrf_token":"\([^"]*\)".*/\1/p')"
say "a ticket used 61 s later: refused"
post "$H" "$H" rikuri.local /api/household/ticket "{\"node\":\"$ON\"}" -b "$W/front.cookies" -H "X-CSRF-Token: $csrf" -o "$W/issued2.json"
late=$(sed -n 's/.*"url":"[^#]*#\([^"]*\)".*/\1/p' "$W/issued2.json")
sleep 61
post "$O" "$O" "$ON.local" /api/session/ticket "{\"ticket\":\"$late\"}"

say "stop both"
kill -TERM "$(cat $W/a/pid)" "$(cat $W/b/pid)" 2>/dev/null; sleep 4; kill "$PB" 2>/dev/null
say "the ticket lines in both logs"
grep -h -E 'ticket' "$W/a/log" "$W/b/log" | sed -E 's/\x1b\[[0-9;]*m//g' | cut -c1-240
