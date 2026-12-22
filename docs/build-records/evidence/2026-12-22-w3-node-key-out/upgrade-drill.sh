#!/bin/bash
# W3 upgrade drill: the old binary (fd798da, = origin/main be7f8be's code)
# makes a state folder; the new binary (5c0ca13) starts on it.
set -u
W=/home/hermes/.hermes/cache/scratch/w3drill
OLD=$W/old-bin NEW=$W/new-bin
D=$(mktemp -d "$W/run.XXXX")
export RIKURI_NAMES=rikuri01.local RIKURI_LISTEN=127.0.0.1:18443 RIKURI_HTTP_LISTEN=127.0.0.1:18080

start() { # $1 binary, $2 state dir, $3 log
  unshare -Urm sh -c 'mount -t tmpfs tmpfs /run && exec env RIKURI_STATE_DIR="$1" "$2"' sh "$2" "$1" >"$3" 2>&1 &
  PID=$!
  for _ in $(seq 1 100); do
    curl -s -o /dev/null http://127.0.0.1:18080/ && return 0
    sleep 0.1
  done
  echo "did not start"; cat "$3"
}
stop() { kill -TERM "$PID"; wait "$PID" 2>/dev/null; }
sans() { openssl s_client -connect 127.0.0.1:18443 -servername localhost </dev/null 2>/dev/null \
  | openssl x509 -noout -ext subjectAltName | tail -1 | sed 's/^ *//'; }
pem() { openssl x509 -inform der -in "$1/ca.crt.der" -out "$D/ca-$2.pem"; }
setup() { curl -s --cacert "$D/ca-$2.pem" -o "$D/setup.json" -w '%{http_code}' https://localhost:18443/api/setup; \
  echo " $(head -c 120 "$D/setup.json")"; }
plain() { curl -s -D - -o /dev/null http://127.0.0.1:18080/ | tr -d '\r' | grep -iE '^HTTP|x-rikuri'; }

echo "== A. a plain update: old binary makes the folder, new binary starts on it"
A=$D/a/state
start "$OLD" "$A" "$D/a-old.log"
echo "old: SANs: $(sans)"
echo "old: files: $(ls "$A" | tr '\n' ' ')"
echo "old: CA sha256 $(sha256sum "$A/ca.crt.der" | cut -c1-16); node-key.der sha256 $(sha256sum "$A/node-key.der" | cut -c1-16)"
stop
start "$NEW" "$A" "$D/a-new.log"
pem "$A" a
echo "new: SANs: $(sans)"
echo "new: /api/setup over HTTPS, verified against the node's CA: $(setup x a)"
echo "new: CA sha256 $(sha256sum "$A/ca.crt.der" | cut -c1-16); node-key.der sha256 $(sha256sum "$A/node-key.der" | cut -c1-16) (left as it was)"
echo "new: log: $(grep -o 'server_certificate_issued=[a-z]*' "$D/a-new.log") $(grep -o 'server_certificate_names=[^ ]*' "$D/a-new.log")"
echo "new: log mentions node key: $(grep -ci 'node.key' "$D/a-new.log")"
stop
echo "rollback: the old binary again on the same folder"
start "$OLD" "$A" "$D/a-back.log"
echo "old again: /api/setup: $(setup x a)"
stop

echo
echo "== B. a node in a household with its node key lost"
B=$D/b/state
start "$OLD" "$B" "$D/b-old1.log"; stop
echo '{}' > "$B/household.json"; rm "$B/node-key.der"
start "$OLD" "$B" "$D/b-old2.log"
echo "old: plain port: $(plain | tr '\n' ' ')"
echo "old: HTTPS: $(curl -sk -o /dev/null -w '%{http_code}' https://127.0.0.1:18443/api/setup || true)"
stop
start "$NEW" "$B" "$D/b-new.log"
pem "$B" b
echo "new: plain port: $(plain | tr '\n' ' ')"
echo "new: /api/setup over HTTPS: $(setup x b)"
echo "new: SANs: $(sans)"
echo "new: files: $(ls "$B" | tr '\n' ' ')"
stop
echo "logs in $D"
