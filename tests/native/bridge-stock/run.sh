#!/usr/bin/env bash
# Live WebSocket to stock DreamDaemon, without a graphical client.
set -euo pipefail
if [[ ${1:-} != --inside ]]; then
    root=$(realpath "$(dirname "$0")/../../..")
    compiler=$(realpath "${DM:-$(command -v DreamMaker)}")
    daemon=$(realpath "${DD:-$(command -v DreamDaemon)}")
    binary=$(realpath "${DMRUN_BIN:-$root/server/target/release/dmrun}")
    mkdir "${1:?new evidence directory}"
    evidence=$(realpath "$1")
    # Each fixture gets its own network and process namespace. Exiting it reaps
    # both test servers after smoke.mjs has checked Logout and Del.
    for mode in guest named; do
        bwrap --die-with-parent --unshare-net --unshare-pid --ro-bind / / --dev /dev --proc /proc \
            --tmpfs /tmp --ro-bind "$root" /tmp/engine --bind "$evidence" /tmp/evidence \
            --ro-bind "$compiler" /tmp/compiler --ro-bind "$daemon" /tmp/daemon \
            --ro-bind "$binary" /tmp/dmrun --setenv TMPDIR /tmp/evidence --chdir /tmp/evidence \
            bash /tmp/engine/tests/native/bridge-stock/run.sh --inside "$mode"
    done
    exit
fi

export DMRUN_BRIDGE_TRACE=1
mode=$2
work="/tmp/evidence/$mode"
mkdir "$work"
cd "$work"
export HOME="$work"
cp /tmp/engine/tests/native/bridge-stock/room.{dme,dmf} .
cp /tmp/engine/tests/native/{equipment,garments}.dmi .
cp /tmp/engine/tests/native/protocol-probe/beep.wav .
if [[ $mode == named ]]; then
    sed -i '1i#define NAMED' room.dme
fi
/tmp/compiler room.dme > "/tmp/evidence/$mode.compile.log" 2>&1
/tmp/daemon room.dmb 18370 -trusted -invisible > "/tmp/evidence/$mode.stock.log" 2>&1 &
stock=$!
for _ in {1..100}; do
    grep -q 'MATRIX READY' "/tmp/evidence/$mode.stock.log" && break
    kill -0 "$stock" 2>/dev/null
    sleep .1
done
grep -Fq 'MATRIX READY 516.1689' "/tmp/evidence/$mode.stock.log"
/tmp/dmrun bridge byond://127.0.0.1:18370 "--$mode" --bind 127.0.0.1 --http 18371 \
    > "/tmp/evidence/$mode.bridge.log" 2>&1 &
timeout 90 node /tmp/engine/tests/native/bridge-stock/smoke.mjs "$mode" \
    > "/tmp/evidence/$mode.result.log" 2>&1 || { cat "/tmp/evidence/$mode.result.log"; exit 1; }
cat "/tmp/evidence/$mode.result.log"
