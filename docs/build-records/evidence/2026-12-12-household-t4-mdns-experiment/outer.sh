#!/bin/sh
# Starts run.sh in fresh namespaces: user (mapped through /etc/subuid so
# resolved can drop to its own user), network, mount, UTS and PID. No host
# network, no host /run (so no system bus), and nothing survives the run.
set -u
D=$(cd "$(dirname "$0")" && pwd)
REPO=$(cd "$D/../../../.." && pwd)
exec unshare --map-auto --map-root-user --net --mount --uts --pid --fork --mount-proc \
    sh "$D/run.sh" "$REPO" "$1"
