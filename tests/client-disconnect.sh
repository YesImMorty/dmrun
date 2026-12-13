#!/usr/bin/env bash
# NixOS headless regression. Use the release binary from this checkout.
# DreamDaemon supplies the operand oracle. The socket sessions below use dmrun.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
bash "$root/tests/difftest.sh" client_disconnect

for mode in on off; do
    echo "Testing socket disconnect with DMRUN_VM=$mode"
    bwrap --unshare-net --unshare-pid --die-with-parent --ro-bind / / --dev /dev --proc /proc \
        --tmpfs /tmp --ro-bind "$root/server/target/release/dmrun" /tmp/dmrun \
        --ro-bind "$root/tests/diff/client_disconnect.dme" /tmp/room.dme \
        --ro-bind "$root/client/test/client-disconnect.mjs" /tmp/check.mjs \
        --chdir /tmp --clearenv --setenv PATH "$PATH" --setenv HOME /tmp --setenv DMRUN_VM "$mode" \
        bash -eu <<'ROOM'
/tmp/dmrun run room.dme -D DISCONNECT_NETWORK --http 18470 >server.log 2>&1 &
server=$!
trap 'kill "$server" 2>/dev/null || true; wait "$server" 2>/dev/null || true' EXIT
node /tmp/check.mjs 18470 || { cat server.log >&2; exit 1; }
ROOM
done
