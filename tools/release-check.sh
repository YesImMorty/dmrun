#!/usr/bin/env bash
# Each command is a required CI job or part of the trusted release runner.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
profile=${DMRUN_PROFILE:-dev-fast}
case $profile in release|fast-release|dev-fast|dev) ;; *) echo "Unsupported DMRUN_PROFILE: $profile" >&2; exit 2 ;; esac
target=$(realpath -m "${CARGO_TARGET_DIR:-$root/target}")
dir=$profile
if [[ $dir == dev ]]; then dir=debug; fi
engine="$target/$dir/dmrun"
scratch=$(mktemp -d "${TMPDIR:-/tmp}/dmrun-release.XXXXXX")
trap 'rm -rf -- "$scratch"' EXIT

die() { echo "Release check blocked: $*" >&2; exit 1; }

build_engine() {
    cargo build --locked --profile "$profile" -p dmrun --bin dmrun "$@"
    [[ -x "$engine" ]] || die "missing engine at $engine"
    export DMRUN_BIN=$engine
}

# Build into an empty tree so a stale file cannot survive a build. In
# particular build-launcher-web otherwise reuses the old icon in dist/.
assets() {
    mkdir "$scratch/client" "$scratch/studio"
    cp -R client/{src,brand,index.html,tsconfig.json,build-native-shell.mjs,build-launcher-web.mjs,package.json} "$scratch/client/"
    ln -s "$root/client/node_modules" "$scratch/client/node_modules"
    cp -R studio/{src,assets,build.mjs,index.html,tsconfig.json} "$scratch/studio/"
    (
        cd "$scratch"
        node client/build-native-shell.mjs
        node client/build-launcher-web.mjs
        node studio/build.mjs
    )
    for directory in client/dist/launcher-web client/dist/native-shell studio/dist; do
        diff -qr -- "$directory" "$scratch/$directory" ||
            die "stale or unexpected files in $directory. Rebuild and commit the complete output."
    done
    echo 'PASS reproducible launcher, native shell and Studio bundles'
    # Synthetic files only. Real game dependencies stay outside the engine build.
    python3 -I -B tests/browser-assets.py
}

browser_path() {
    export DMRUN_CHROMIUM=${DMRUN_CHROMIUM:-$(command -v chromium || command -v google-chrome || true)}
    [[ -x "$DMRUN_CHROMIUM" ]] || die 'set DMRUN_CHROMIUM to a Chromium or Chrome binary'
}

web() {
    assets
    browser_path
    npm --prefix client run typecheck
    npm --prefix client run build
    npm --prefix client run build:native-shell
    npm --prefix client run build:launcher-web
    npm --prefix client test
    node studio/build.mjs
    client/node_modules/.bin/tsc -p studio --noEmit
    node --test studio/test/*.mjs
    client/node_modules/.bin/tsc -p services/cf-hub/tsconfig.json --noEmit
    node --test services/cf-hub/test/hub.test.mjs
    (cd tools/vscode-dmrun && node build.mjs && node test/extension.test.mjs)
    node --test hub/federation.test.mjs
    node hub/validate-federation.mjs
    DMRUN_STUDIO_DIST="$root/studio/dist" npm --prefix client run test:layout
    node client/scripts/check-native-commands.mjs
    node client/scripts/check-audio-recovery.mjs
    npm --prefix client run test:studio
}

native() {
    build_engine
    cargo test --locked --manifest-path native-client/Cargo.toml --profile "$profile" \
        --no-default-features --lib --test protocol_prediction_suite
    cargo test --locked --manifest-path native-client/Cargo.toml --profile "$profile" \
        --no-default-features --test render_3a_suite -- --exact \
        all_3a_wgsl_render_compute_and_gi_shaders_validate_via_naga --color never | tee "$scratch/shaders.log"
    grep -Fq 'test result: ok. 1 passed; 0 failed;' "$scratch/shaders.log" ||
        die 'native WGSL validation test was not exercised'
    cargo build --locked --manifest-path native-client/Cargo.toml --profile "$profile" \
        --no-default-features --bin dmrun-delta
    DMRUN_TEST_DELTA="${CARGO_TARGET_DIR:-$root/native-client/target}/$dir/dmrun-delta" \
        python3 -B tests/client-release.py RealDelta
}

gpu() {
    build_engine
    export DMRUN_QA_GPU=1 DMRUN_QA_REQUIRE_SERVER=1
    cargo test --locked --manifest-path native-client/Cargo.toml --profile "$profile" \
        --no-default-features --test live_gameplay_qa --test render_3a_suite -- --nocapture --test-threads=1 \
        2>&1 | tee "$scratch/gpu.log"
    grep -qF 'ALL 10 PLAYER-JOURNEY STAGES PASSED' "$scratch/gpu.log" || die 'live discrete-GPU fixture did not finish'
}

jit() {
    build_engine --features jit
    # Other feature combinations share Cargo's top-level binary path.
    cp "$engine" "$scratch/dmrun-jit"
    cargo test --locked --profile "$profile" -p dmrun --features jit --lib \
        vm_cranelift_jit_compiles_hot_procs_and_bails_out_cleanly | tee "$scratch/jit-tests.log"
    grep -q '1 passed; 0 failed' "$scratch/jit-tests.log" || die 'Cranelift compilation/bailout test did not run'
    # The stock fixture ends with del(world), which bypasses VM statistics.
    # Stop its disposable copy at the tick limit after all assertions instead.
    sed '/^[[:space:]]*del(world)[[:space:]]*$/d' tests/diff/vm_quickening_jit.dme > "$scratch/vm_quickening_jit.dme"
    (
        cd "$scratch"
        for mode in ast bytecode jit; do
            export DMRUN_VM=on DMRUN_JIT=0 DMRUN_VM_STATS=1
            if [[ $mode == ast ]]; then export DMRUN_VM=off; fi
            if [[ $mode == jit ]]; then export DMRUN_JIT=1; fi
            ./dmrun-jit run vm_quickening_jit.dme --no-cache --headless --fast --ticks 4 >"$mode.log" 2>&1
            sed -n 's/^\[world\.log\] //p' "$mode.log" >"$mode.output"
            grep -q '^pruned_meta:' "$mode.output" || { cat "$mode.log"; die "$mode fixture did not finish"; }
        done
        diff -u ast.output bytecode.output
        diff -u ast.output jit.output
        grep -F '[vm-stats] enabled=false' ast.log || die 'AST mode was not exercised'
        grep -E 'bytecode_ops=[1-9][0-9]* .*jit_calls=0 ' bytecode.log || die 'bytecode counters missing'
        grep -E 'jit_compiled=[1-9][0-9]* jit_calls=[1-9][0-9]* ' jit.log || die 'JIT was not exercised'
    )
}

isolated() {
    # This phase must never run against a public listener or an existing world.
    python3 -c 'import socket, sys; sys.exit(0 if {n for _, n in socket.if_nameindex()} == {"lo"} else 1)' ||
        die 'run isolated in a network namespace containing only lo (see docs/release-gates.md)'
    # A binary left by an older checkout can pass readyz but implement a
    # different control protocol. Use the current sources and cached dependencies.
    build_engine --offline
    python3 -B tools/round-bench.py --size 80 --timers 5000 --clients 4 --runs 1 --seconds 1 \
        --max-overrun-pct 40 --max-ack-ms 2500 "$engine"
    python3 -B tests/role-release.py "$engine"
    node tests/studio-orphan.mjs "$engine"
    python3 -B tests/round-bench.py
    # The real browser tests create and close disposable worlds on loopback.
    browser_path
    export DMRUN_BIN=$engine
    npm --prefix client run build
    npm --prefix client run build:native-shell
    npm --prefix client run build:launcher-web
    node studio/build.mjs
    # Run independent loopback browser checks across 2 parallel lanes to utilize CI cores safely.
    (
        set -euo pipefail
        node client/scripts/check-web-input.mjs
        node client/scripts/check-entry-hold.mjs
        node client/scripts/check-diagnostic-summary.mjs
        node client/scripts/check-keyboard-paths.mjs
        node client/scripts/check-wall-fixtures.mjs
        node client/scripts/check-wall-clicks.mjs
        node client/scripts/check-game-layout.mjs
    ) &
    lane_a=$!
    (
        set -euo pipefail
        node client/scripts/check-world-editor.mjs
        node --test client/scripts/check-studio-switch.mjs
    ) &
    lane_b=$!
    wait "$lane_a"
    wait "$lane_b"
    # This ignored Rust fixture needs the real HTTP server and Chromium.
    # An empty --exact selection is a successful Cargo exit. Require one test.
    DMRUN_CLIENT_DIR="$root/client" CHROMIUM="$DMRUN_CHROMIUM" \
        cargo test --offline --locked --profile "$profile" -p dmrun --lib -- \
        --ignored --exact bridge::view::equipment_tests::stock_equipment_browser_pixels \
        --nocapture --test-threads=1 | tee "$scratch/equipment.log"
    grep -Fq 'test result: ok. 1 passed; 0 failed;' "$scratch/equipment.log" ||
        die "equipment replay test was not exercised"
    DMRUN_TIMING_ONLY=0 DMRUN_TIMING_SAMPLES=1 node client/scripts/check-entry-timing.mjs > "$scratch/entry-timing.json"
    python3 - "$scratch/entry-timing.json" <<'PY'
import json, sys
doc = json.load(open(sys.argv[1], encoding="utf-8"))
expected = {f"{host}-{zoom}x" for host in ("web", "native") for zoom in (1, 2)}
checked = {r["host"] for r in doc["checks"] if r["keyboard"] and r["commandReply"]}
named = {r["stage"] for r in doc["accessibility"] if r["nodes"]}
if doc["timingOnly"] or expected - checked or {h + "-direct" for h in expected} - named:
    sys.exit("Incomplete entry interaction or accessibility checks")
PY
    echo "PASS Web and shell entry, keyboard, command acknowledgement and accessibility"
}

stock_preflight() {
    for var in DM DD RUST_G_LIB; do
        [[ -n ${!var:-} && -f ${!var} ]] ||
            die "provide DM, DD (BYOND 516.1689) and RUST_G_LIB (32-bit rust-g 6.2.0). See docs/release-gates.md."
    done
    export DM DD RUST_G_LIB
    DM=$(realpath -s "$DM")
    DD=$(realpath -s "$DD")
    RUST_G_LIB=$(realpath -s "$RUST_G_LIB")
    [[ -x $DM && -x $DD ]] || die 'DM and DD must be executable'
    for fixture in tests/diff/icons/facings_rect.dmi tests/native/{equipment.dmi,garments.dmi,protocol-probe/beep.wav} \
        tests/savefile/stock-516.1689.{sav,export}; do
        [[ -s $fixture ]] || die "missing stock fixture $fixture"
    done
    compgen -G 'tests/diff/*.dme' >/dev/null || die 'missing differential worlds'
    if compgen -G 'tests/diff/out/*.byond.*' >/dev/null; then
        die 'oracle cache present. Use a fresh checkout so DreamDaemon actually runs.'
    fi
    python3 - "$RUST_G_LIB" <<'PY'
from pathlib import Path
import sys
with Path(sys.argv[1]).open("rb") as f:
    header = f.read(20)
if header[:6] != b"\x7fELF\x01\x01" or header[16:20] != b"\x03\x00\x03\x00":
    sys.exit("RUST_G_LIB must be the 32-bit x86 ELF shared library for stock BYOND")
PY
    [[ $(uname -s) == Linux ]] || die 'stock qualification requires Linux'
    stock_bwrap=$(type -P bwrap) || die 'bubblewrap required for the stock bridge matrix and Studio cache'
    stock_bwrap=$(realpath -s "$stock_bwrap")
    [[ -f $stock_bwrap && -x $stock_bwrap ]] || die 'expected an executable bubblewrap on the trusted runner PATH'
    (
        cd "$scratch"
        printf '/world/New()\n    shutdown()\n' > version.dme
        "$DM" version.dme > compiler.log 2>&1 || { cat compiler.log; die 'DreamMaker failed to compile'; }
        grep -Eq '(^|[^0-9])516\.1689([^0-9]|$)' compiler.log || die 'expected DreamMaker 516.1689'
        [[ $("$DD" -version 2>&1) =~ Version[[:space:]]516\.1689([^0-9]|$) ]] ||
            die 'expected DreamDaemon 516.1689'
    )
}

stock() {
    stock_preflight
    # Only the dedicated projection test below should receive the runner's
    # helper. Ordinary deployment checks must also work without projection.
    unset DMRUN_SKIP_RUST DMRUN DMRUN_BIN DMRUN_STUDIO_PREWARM_BWRAP
    DMRUN_PROFILE=$profile DMRUN_REQUIRE_BYOND=1 bash tests/check.sh --json="$scratch/verification.json"
    python3 - "$scratch/verification.json" <<'PY'
import json, sys
doc = json.load(open(sys.argv[1], encoding="utf-8"))
passed = {p["name"] for p in doc["phases"] if p["status"] == "pass"}
missing = {"rust", "difftest", "savefile", "bridge-stock", "world-endpoint", "extensions-stock", "deployment"} - passed
if missing or doc["mode"] != "full" or doc["failed"]:
    sys.exit(f"Incomplete stock qualification. Missing successful phases: {sorted(missing)}")
PY
    env -u DMRUN_CACHE_DIR -u DMRUN_CACHE DMRUN_STUDIO_PREWARM_BWRAP="$stock_bwrap" \
        node tests/studio-offline.mjs "$engine" --projected | tee "$scratch/projected.log"
    grep -Fq 'PASS v5 absent' "$scratch/projected.log" ||
        die 'Studio projected cache fallback checks did not finish'
}

case ${1:-} in
    web|assets|native|gpu|jit|isolated|stock) "$1" ;;
    stock-preflight) stock_preflight ;;
    *) echo "Usage: bash tools/release-check.sh {assets|web|native|gpu|jit|isolated|stock-preflight|stock}" >&2; exit 2 ;;
esac
