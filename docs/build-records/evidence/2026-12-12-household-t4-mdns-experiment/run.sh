#!/bin/sh
# Disposable experiment harness (household task 4, plan P8, option B). Not production.
# Usage: run.sh <repo root> <case>; outer.sh starts it inside a fresh user,
# network, mount, UTS and PID namespace (nothing reaches the host's network,
# /run or system bus). Two network namespaces joined by a veth pair stand for
# the node (192.168.77.1, this namespace) and a phone on the LAN (192.168.77.2).
# The node runs the host's real systemd-resolved (systemd 259) with the image's
# own resolved.conf.d files, and the prototype responder from proto_mdns.py.
set -u
REPO=$1
CASE=$2
D=$(dirname "$0")
PY=$D/proto_mdns.py
mount -t tmpfs tmpfs /run
mkdir -p /run/netns /run/systemd/resolved.conf.d /run/exp
cp "$REPO"/image/rootfs/usr/lib/systemd/resolved.conf.d/*.conf /run/systemd/resolved.conf.d/
hostname rikuri-exp
ip link set lo up
ip netns add phone
ip link add v0 type veth peer name v1
ip link set v1 netns phone
ip addr add 192.168.77.1/24 dev v0
ip link set v0 up
PH="nsenter --net=/run/netns/phone"
$PH ip addr add 192.168.77.2/24 dev v1
$PH ip link set v1 up
$PH ip link set lo up

start_resolved() {
    /usr/lib/systemd/systemd-resolved >/run/exp/resolved.log 2>&1 &
    RES=$!
    i=0
    while [ ! -S /run/systemd/resolve/io.systemd.Resolve ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i+1)); done
    sleep 2  # resolved probes its own host name for about 1 s before answering for it
    echo "resolved pid $RES; its UDP 5353 sockets:"
    # trailing blanks stripped from ss's columns (the repository's whitespace check)
    { ss -uanp 2>/dev/null | grep ':5353' || ss -uan | grep ':5353'; } | sed 's/[[:space:]]*$//'
}
start_proto() {
    python3 "$PY" respond 192.168.77.1 192.168.77.1 >/run/exp/proto.log 2>&1 &
    PROTO=$!
    sleep 1.5
    echo "prototype pid $PROTO; log so far:"; cat /run/exp/proto.log
}
phone_queries() {
    echo "--- the phone asks (legacy unicast query from an ephemeral port, RFC 6762 §6.7):"
    $PH python3 "$PY" query rikuri-exp.local 192.168.77.2 --legacy; echo "exit $?"
    $PH python3 "$PY" query rikuri.local 192.168.77.2 --legacy; echo "exit $?"
    echo "--- the phone asks (full mDNS query from port 5353, answers multicast):"
    $PH python3 "$PY" query rikuri-exp.local 192.168.77.2 --mdns; echo "exit $?"
    $PH python3 "$PY" query rikuri.local 192.168.77.2 --mdns; echo "exit $?"
}

echo "=== case $CASE ($(uname -r); $(/usr/lib/systemd/systemd-resolved --version | head -1))"
echo "resolved.conf.d:"; grep -H . /run/systemd/resolved.conf.d/*.conf | grep -v ':#'
case $CASE in
resolved-first)
    start_resolved; start_proto; phone_queries
    echo "--- the node itself resolves rikuri.local through resolved (varlink):"
    varlinkctl call /run/systemd/resolve/io.systemd.Resolve io.systemd.Resolve.ResolveHostname '{"name":"rikuri.local","family":2}'; echo "exit $?"
    echo "--- a query sent unicast to the node's address, port 5353 (not the group):"
    $PH python3 "$PY" query rikuri.local 192.168.77.2 --unicast 192.168.77.1; echo "exit $?"
    $PH python3 "$PY" query rikuri-exp.local 192.168.77.2 --unicast 192.168.77.1; echo "exit $?"
    echo "--- goodbye on stop: the phone listens while the prototype is stopped"
    $PH python3 "$PY" listen 192.168.77.2 2 > /run/exp/listen.log 2>&1 &
    L=$!; sleep 0.3; kill -TERM $PROTO; wait $PROTO; echo "prototype exit $?"; wait $L; cat /run/exp/listen.log
    echo "--- resolved still answers its own name after the prototype left:"
    $PH python3 "$PY" query rikuri-exp.local 192.168.77.2 --legacy; echo "exit $?"
    echo "--- the prototype's log:"; cat /run/exp/proto.log
    ;;
proto-first)
    start_proto; start_resolved; phone_queries
    echo "--- a query sent unicast to the node's address, port 5353 (not the group):"
    $PH python3 "$PY" query rikuri-exp.local 192.168.77.2 --unicast 192.168.77.1; echo "exit $?"
    echo "--- the prototype's log:"; cat /run/exp/proto.log
    ;;
conflict)
    echo "--- a foreign responder on the phone already holds rikuri.local"
    $PH python3 "$PY" claim 192.168.77.2 192.168.77.2 >/run/exp/foreign.log 2>&1 &
    F=$!; sleep 1.5
    start_resolved
    python3 "$PY" respond 192.168.77.1 192.168.77.1 >/run/exp/proto.log 2>&1
    echo "prototype exit $? (3 = withdrew)"; cat /run/exp/proto.log
    echo "--- the phone's answers for rikuri.local now (one address, never a renamed rikuri-2.local):"
    $PH python3 "$PY" query rikuri.local 192.168.77.2 --legacy; echo "exit $?"
    $PH python3 "$PY" query rikuri-2.local 192.168.77.2 --legacy; echo "exit $?"
    kill $F
    ;;
late-conflict)
    start_resolved; start_proto
    echo "--- after the prototype holds the name, a foreign responder announces it too"
    $PH python3 "$PY" claim 192.168.77.2 192.168.77.2 >/run/exp/foreign.log 2>&1 &
    F=$!; sleep 2.5
    if kill -0 $PROTO 2>/dev/null; then echo "prototype still running"; else wait $PROTO; echo "prototype exit $? (3 = withdrew)"; fi
    cat /run/exp/proto.log
    kill $F
    ;;
esac
echo "--- resolved's log:"; cat /run/exp/resolved.log
kill "$RES" 2>/dev/null
