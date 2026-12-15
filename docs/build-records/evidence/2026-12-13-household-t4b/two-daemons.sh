#!/usr/bin/env bash
# Household task 4: two real control-plane daemons on one network, each in its
# own network namespace (veth-a 10.9.0.1 <-> veth-b 10.9.0.2), each with an
# empty /run (no system bus), its own /etc/hostname and /etc/hosts and a
# /sys/class/net view that lists its veth as a device link (the image's allow
# list admits only links with a device). Run as:
#   unshare -Urnm --propagation private bash two-daemons.sh
# Nothing here leaves the namespaces; the state folders are scratch.
set -u
W=/home/hermes/.hermes/cache/scratch/two3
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

# start <a|b>: the daemon in its namespace, its log in $W/<n>/log.
start() {
  local n=$1 ip
  [ "$n" = a ] && ip=10.9.0.1 || ip=10.9.0.2
  local inner="mount -t tmpfs tmpfs /run && mount --bind $W/$n/sys /sys/class/net && mount --bind $W/hosts /etc/hosts && mount --bind $W/$n/hostname /etc/hostname && exec env RIKURI_STATE_DIR=$W/$n/state RIKURI_LISTEN=$ip:443 RIKURI_HTTP_LISTEN=$ip:80 RUST_LOG=info timeout -s TERM 900 $BIN"
  if [ "$n" = a ]; then unshare -m --propagation private sh -c "$inner" >> "$W/$n/log" 2>&1 &
  else nsenter -t "$PB" -n unshare -m --propagation private sh -c "$inner" >> "$W/$n/log" 2>&1 & fi
  echo $! > "$W/$n/pid"
}
# sub <a|b> <subcommand>: a console subcommand on that node's state.
sub() { local n=$1; shift; env RIKURI_STATE_DIR="$W/$n/state" "$BIN" "$@"; }
ipof() { [ "$1" = a ] && echo 10.9.0.1 || echo 10.9.0.2; }
nameof() { [ "$1" = a ] && echo rikuri01.local || echo rikuri02.local; }
run_in() { if [ "$1" = a ]; then shift; "$@"; else shift; inB "$@"; fi; }
# api <from-ns> <to-node> <host> <path> [curl args]: status and body.
api() {
  local from=$1 to=$2 host=$3 path=$4; shift 4
  run_in "$from" curl -s -m 5 --cacert "$W/$to/ca.pem" --resolve "$host:443:$(ipof "$to")" \
    -w ' [HTTP %{http_code}]' "$@" "https://$host$path"; echo
}
mdns_ask() { run_in "$1" python3 "$(dirname "$0")/mdns-ask.py" 2; }

say "start both daemons, unclaimed"
start a; start b; sleep 3
for n in a b; do
  run_in $n curl -s -m 5 "http://$(ipof $n)/ca.crt" -o "$W/$n/ca.pem"
  openssl x509 -in "$W/$n/ca.pem" -noout -subject >/dev/null 2>&1 && echo "$n: CA fetched" || echo "$n: no CA"
done
sleep 7
say "unclaimed: nobody answers rikuri.local (asked from B's side)"
mdns_ask b

say "claim both (rearm-claim prints a fresh code; POST /api/claim)"
for n in a b; do
  code=$(sub $n rearm-claim | sed -n 's/^claim code: //p')
  run_in $n curl -s -m 10 --cacert "$W/$n/ca.pem" --resolve "$(nameof $n):443:$(ipof $n)" \
    -H "Origin: https://$(nameof $n)" -H 'Content-Type: application/json' \
    -c "$W/$n/cookies" -o /dev/null -w "$n claim: HTTP %{http_code}\n" \
    -d "{\"code\":\"$code\",\"password\":\"$PASS\"}" "https://$(nameof $n)/api/claim"
done
sleep 12
say "two households of one: what each serves at rikuri.local, and who answers the name"
mdns_ask a; mdns_ask b
for n in a b; do echo "$n:"; api $n $n rikuri.local /api/setup -o /dev/null; done

say "one household: both registries list A (joined 1) and B (joined 2), with each node key"
for n in a b; do
  uuid=$(sed -n 's/.*"uuid": *"\([^"]*\)".*/\1/p' "$W/$n/state/node-uuid.json")
  key=$(openssl pkey -inform DER -in "$W/$n/state/node-key.der" -pubout -outform DER | tail -c 97 | base64 -w0)
  echo "$uuid" > "$W/$n/uuid"; echo "$key" > "$W/$n/key"
done
reg="{\"version\":2,\"nodes\":[{\"uuid\":\"$(cat $W/a/uuid)\",\"name\":\"rikuri01\",\"key\":\"$(cat $W/a/key)\",\"joined\":1,\"removed\":false,\"pending\":false},{\"uuid\":\"$(cat $W/b/uuid)\",\"name\":\"rikuri02\",\"key\":\"$(cat $W/b/key)\",\"joined\":2,\"removed\":false,\"pending\":false}]}"
for n in a b; do printf '%s' "$reg" > "$W/$n/state/household.json.tmp"; mv "$W/$n/state/household.json.tmp" "$W/$n/state/household.json"; done
sleep 45
say "after the beats: rikuri.local answered by"
mdns_ask b
for n in a b; do echo "rikuri.local served by $n:"; api $n $n rikuri.local /api/setup -o /dev/null; done
say "A's household page (signed in at rikuri01.local)"
api a a rikuri01.local /api/household -b "$W/a/cookies"
say "B's household page (signed in at rikuri02.local)"
api b b rikuri02.local /api/household -b "$W/b/cookies"

# H: the node that answers the name now; O: the other one.
H=$(mdns_ask a | sed -n 's/.* A //p' | head -1)
if [ "$H" = 10.9.0.1 ]; then H=a; O=b; elif [ "$H" = 10.9.0.2 ]; then H=b; O=a; else H=; fi
if [ -z "$H" ]; then say "nobody answers the name: stopping here"; else
say "stop the host, $H (SIGTERM): its goodbye, then $O takes the name over"
kill -TERM "$(cat $W/$H/pid)" 2>/dev/null
T0=$(date +%s)
mdns_ask "$O"
for i in $(seq 1 36); do
  sleep 5
  ans=$(mdns_ask "$H" | sed -n 's/.* A //p' | head -1)
  if [ "$ans" = "$(ipof $O)" ]; then echo "$O answers rikuri.local $(( $(date +%s) - T0 )) s after $H stopped"; break; fi
done
api "$O" "$O" rikuri.local /api/setup -o /dev/null
say "$O's household page now"
api "$O" "$O" "$(nameof $O)" /api/household -b "$W/$O/cookies"

say "start $H again: no take-back"
start "$H"
sleep 110
mdns_ask "$O"
for n in a b; do echo "rikuri.local served by $n:"; api $n $n rikuri.local /api/setup -o /dev/null; done
say "$H's household page after its restart (sessions are on disk, so its cookie still works)"
api "$H" "$H" "$(nameof $H)" /api/household -b "$W/$H/cookies"
fi
say "names unchanged (no rename): $(cat $W/a/hostname) $(cat $W/b/hostname)"

say "stop both"
kill -TERM "$(cat $W/a/pid)" "$(cat $W/b/pid)" 2>/dev/null; sleep 4; kill "$PB" 2>/dev/null
say "A's log (rikuri.local, heartbeat, household lines)"
grep -E 'rikuri.local|heartbeat|household|answer the name|node ID|stopp' "$W/a/log" | cut -c1-220
say "B's log"
grep -E 'rikuri.local|heartbeat|household|answer the name|node ID|stopp' "$W/b/log" | cut -c1-220
