#!/usr/bin/env bash
# Headless verification gate.
# Optional flags:
#   --fast              Run core fast checks with fast-release (or DMRUN_PROFILE)
#   --json[=PATH]       Emit JSON summary to stdout (or PATH if provided)
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd -P)
cd "$here"

check_mode=full
json_stdout=0
json_file=${DMRUN_CHECK_JSON:-}
passthrough_args=()
while (( $# )); do
    case $1 in
        --fast)
            check_mode=fast
            ;;
        --json)
            json_stdout=1
            ;;
        --json=*)
            json_file=${1#--json=}
            ;;
        -h|--help)
            cat <<'EOF'
usage: tests/check.sh [--fast] [--json[=PATH]]
EOF
            exit 0
            ;;
        *)
            passthrough_args+=("$1")
            ;;
    esac
    shift
done

# Auto-discover bubblewrap on NixOS when bwrap is not on PATH.
if ! command -v bwrap >/dev/null 2>&1; then
    for bwrap_bin in /nix/store/*-bubblewrap-0.13*/bin /nix/store/*-bubblewrap-*/bin; do
        if [[ -x "$bwrap_bin/bwrap" ]]; then
            export PATH="$bwrap_bin:$PATH"
            break
        fi
    done
fi

log_info() {
    if (( json_stdout )); then
        printf '%s\n' "$*" >&2
    else
        printf '%s\n' "$*"
    fi
}

default_profile=release
if [[ $check_mode == fast ]]; then
    default_profile=fast-release
fi
profile=${DMRUN_PROFILE:-$default_profile}
case $profile in
    release|fast-release|dev-fast|dev) ;;
    *) echo "DMRUN_PROFILE must be release, fast-release, dev-fast, or dev." >&2; exit 2 ;;
esac
target=$(realpath -m "${CARGO_TARGET_DIR:-$here/target}")
profile_dir=$profile
if [[ $profile == dev ]]; then
    profile_dir=debug
fi
if [[ ${DMRUN_SKIP_RUST:-0} != 1 ]]; then
    log_info "== Rust build ($profile) =="
    if (( json_stdout )); then
        cargo build --locked -p dmrun --profile "$profile" >&2
    else
        cargo build --locked -p dmrun --profile "$profile"
    fi
fi
dmrun=${DMRUN:-"$target/$profile_dir/dmrun"}
if ! dmrun=$(command -v -- "$dmrun"); then
    echo "Missing $profile executable. Set DMRUN or build dmrun with Cargo." >&2
    exit 1
fi
dmrun=$(realpath "$dmrun")
export DMRUN=$dmrun DMRUN_BIN=$dmrun

gate_start_ms=$(date +%s%3N)

# Use one matching BYOND pair for each oracle. Favor the newer pinned build for
# the difftests and run the savefile corpus against both pinned builds if present.
if [[ -z ${DM:-} && -z ${DD:-} ]]; then
    for byond_bin in /nix/store/*-byond-516.1689/bin /nix/store/*-byond-516.1688/bin; do
        if [[ -x $byond_bin/DreamMaker && -x $byond_bin/DreamDaemon ]]; then
            DM=$byond_bin/DreamMaker DD=$byond_bin/DreamDaemon
            break
        fi
    done
fi
has_byond=0
if DM=$(command -v -- "${DM:-DreamMaker}" 2>/dev/null) && DD=$(command -v -- "${DD:-DreamDaemon}" 2>/dev/null); then
    DM=$(realpath -s "$DM")
    DD=$(realpath -s "$DD")
    export DM DD
    has_byond=1
elif [[ ${DMRUN_REQUIRE_BYOND:-0} == 1 ]]; then
    echo "Set DM and DD to a matching DreamMaker and DreamDaemon for the differential gate." >&2
    exit 1
else
    log_info "SKIP BYOND oracle phases (DreamMaker/DreamDaemon not found; set DM & DD or DMRUN_REQUIRE_BYOND=1)."
fi
if [[ -z ${RUST_G_LIB:-} ]]; then
    for library in /nix/store/*-rust-g-6.2.0/lib/librust_g.so; do
        if [[ -f $library ]]; then
            export RUST_G_LIB=$library
            break
        fi
    done
fi
if [[ -n ${RUST_G_LIB:-} ]]; then
    export RUST_G_LIB="$(realpath -s "$RUST_G_LIB")"
fi

scratch=$(mktemp -d "${SMOKE_TMP:-${TMPDIR:-/tmp}}/dmrun-check.XXXXXX")
scratch=$(realpath "$scratch")
declare -A phase_pids=()
phases=()
passed=0
cleanup() {
    local worker
    for worker in "${phase_pids[@]}"; do
        kill -- "-$worker" 2>/dev/null || true
    done
    wait || true
    if (( passed )); then
        rm -rf "$scratch"
    else
        echo "Check logs retained in $scratch" >&2
    fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# Some fixtures resolve server/target/release/dmrun themselves. Give them a
# private tree with the selected executable and only copy writable/script-path
# fixtures; symlink large read-only subtrees (diff, evidence, release, etc.).
fixtures=$scratch/fixtures
mkdir -p "$fixtures/tests/native" "$fixtures/server/target/release"
ln -s "$dmrun" "$fixtures/server/target/release/dmrun"
ln -s "$here/client" "$here/examples" "$fixtures"
for path in "$here/tests"/*; do
    base=${path##*/}
    case $base in
        mouse)
            cp -a "$path" "$fixtures/tests/"
            ;;
        native)
            for npath in "$path"/*; do
                nbase=${npath##*/}
                case $nbase in
                    account|client-new|late-icons)
                        cp -a "$npath" "$fixtures/tests/native/"
                        ;;
                    *)
                        if [[ -f $npath ]]; then
                            cp -a "$npath" "$fixtures/tests/native/"
                        else
                            ln -s "$npath" "$fixtures/tests/native/$nbase"
                        fi
                        ;;
                esac
            done
            ;;
        *)
            if [[ -f $path ]]; then
                cp -a "$path" "$fixtures/tests/"
            else
                ln -s "$path" "$fixtures/tests/$base"
            fi
            ;;
    esac
done

# Probe fixed listener ports together. Between this probe and each fixture's
# startup, parallel checks also make connections and bind to port zero. Avoid
# the kernel's dynamic port range so those sockets cannot reuse our defaults.
# Explicit overrides may request shared ports.
ports=$(python3 - "${SMOKE_HTTP:-0}" "${SMOKE_WS:-0}" "${NATIVE_TEST_PORT:-0}" "${INPUT_TEST_PORT:-0}" <<'PY'
from contextlib import ExitStack
from pathlib import Path
import random
import socket
import sys

requests = list(zip(map(int, sys.argv[1:]), (1, 1, 3, 1)))
try:
    low, high = map(int, Path("/proc/sys/net/ipv4/ip_local_port_range").read_text().split())
except (OSError, ValueError):
    low, high = 32768, 65535
rng = random.SystemRandom()

def bind(stack, port):
    listener = stack.enter_context(socket.socket())
    listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    listener.bind(("0.0.0.0", port))
    listener.listen(1)
    return listener.getsockname()[1]

with ExitStack() as stack:
    explicit = {port + offset for port, width in requests if port for offset in range(width)}
    for port in sorted(explicit):
        bind(stack, port)

    def reserve(width):
        ranges = [range(20000, low - width + 1), range(high + 1, 65537 - width)]
        for candidates in sorted(ranges, key=len, reverse=True):
            for base in rng.sample(candidates, min(100, len(candidates))):
                with ExitStack() as attempt:
                    try:
                        for offset in range(width):
                            bind(attempt, base + offset)
                    except OSError:
                        continue
                    stack.enter_context(attempt.pop_all())
                    return base
        # Very wide dynamic ranges can leave no suitable high ports.
        print("No separate listener range available, using a kernel-selected port", file=sys.stderr)
        for _ in range(100):
            with ExitStack() as attempt:
                base = bind(attempt, 0)
                if base + width > 65536:
                    continue
                try:
                    for offset in range(1, width):
                        bind(attempt, base + offset)
                except OSError:
                    continue
                stack.enter_context(attempt.pop_all())
                return base
        raise RuntimeError("could not reserve adjacent ports for the native UI test")

    print(*(port or reserve(width) for port, width in requests))
PY
)
read -r http ws native_port input_port <<< "$ports"
log_info "Test listeners: http=$http ws=$ws native=$native_port..$((native_port+2)) input=$input_port"

run_rust() {
    cd "$here"
    cargo test --workspace --locked --profile "$profile"
}

run_client() {
    if [[ ${DMRUN_SKIP_CLIENT_UNIT:-0} == 1 ]]; then
        node "$here/client/scripts/build-fast.mjs" --quiet
    elif [[ -f "$here/client/scripts/test-fast.mjs" ]]; then
        node "$here/client/scripts/test-fast.mjs" --all --typecheck
    else
        (cd "$here/client" && npx --no-install tsc -p .)
        local suite
        local -a node_tests=(client/test/{auth,socket,animate,audio,atlas-batch,blend,browse,color,exit-confirmation,game-feel,game-skins,gpu-graph,graphics-quality,held-input,layer,maptext,mask,movement-telemetry,particle-generator-spaces,particles,player-shell,render-cache,sanitize,skin-windows,sprite-animation,sprites-assets,submap-particles,tile-atlas,tile-grid,transform,view-delta}.mjs)
        for suite in client/test/{main-integration,map-cursor}.mjs; do
            if [[ -f $suite ]]; then node_tests+=("$suite"); fi
        done
        node --test "${node_tests[@]}" tests/native/bridge-entry.mjs
    fi
    node "$here/tests/release-scene.mjs" "$dmrun"
}

run_native() {
    cd "$fixtures"
    python3 -B tests/native/account/gateway-challenge.py "$dmrun"
    node tests/native/client-new/result.mjs "$dmrun"
    NATIVE_TEST_PORT=$native_port node tests/native/ui.mjs
    node tests/native/late-icons/run.mjs --hud
    INPUT_TEST_PORT=$input_port node tests/net-input-budget.mjs "$dmrun"
}

run_extensions() {
    cd "$fixtures"
    python3 tests/rustg_http.py
    python3 tests/rustg_git.py
    python3 tests/rustg_uuid.py
}

run_stock_extensions() {
    cd "$fixtures"
    bash tests/rustg_cave.sh
    bash tests/rustg_dbp.sh
    bash tests/rustg_sound.sh
}

run_deployment() {
    cd "$here"
    node tests/deployment.mjs "$dmrun"
    node tests/studio-deployment.mjs "$dmrun"
    node tests/studio-world.mjs "$dmrun"
    node tests/studio-offline.mjs "$dmrun"
    # Separate checkout paths need no sandbox helper. Exercise them on Linux
    # even on ordinary CI hosts without permission to create mount namespaces.
    if [[ $(uname -s) == Linux ]]; then
        env -u DMRUN_CACHE_DIR -u DMRUN_CACHE node tests/studio-offline.mjs "$dmrun" --cache
        if [[ -n "${DMRUN_STUDIO_PREWARM_BWRAP:-}" ]]; then
            env -u DMRUN_CACHE_DIR -u DMRUN_CACHE node tests/studio-offline.mjs "$dmrun" --projected
        else
            echo 'SKIP Studio projected cache in this phase (requires DMRUN_STUDIO_PREWARM_BWRAP).'
        fi
    fi
}

run_world_checks() {
    cd "$fixtures"
    cat > "$TMPDIR/invalid.dme" <<'DM'
#error invalid build
/world/New()
    world.log << "started"
    shutdown()
DM
    if "$dmrun" run "$TMPDIR/invalid.dme" --headless > "$TMPDIR/invalid.log" 2>&1 ||
       ! grep -q 'world failed to parse' "$TMPDIR/invalid.log" ||
       grep -q 'world.log.*started' "$TMPDIR/invalid.log"; then
        echo "FAIL parse error handling" >&2
        return 1
    fi
    "$dmrun" run "$TMPDIR/invalid.dme" --headless --allow-parse-errors > "$TMPDIR/allowed.log" 2>&1
    grep -q 'world.log.*started' "$TMPDIR/allowed.log"
    echo "PASS parse error handling"
    bash tests/symlink-dme.sh
    bash tests/savefile-persistence.sh "$dmrun"
    python3 -B "$here/tools/migrate-savefiles.py" self-test --dmrun "$dmrun"
    DMRUN_TEST_BINARY="$dmrun" python3 -B "$here/tests/savefile/migration.py"
    node tests/graceful-shutdown.mjs "$dmrun"
    node tests/hot_reload.mjs "$dmrun"
}

stop_server() {
    if [[ -n $pid ]]; then
        kill "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
        pid=
    fi
}

run_smoke() {
    local label=$1
    shift
    "$dmrun" run "$TMPDIR/hello/hello.dme" --http "$http" "$@" > "$TMPDIR/$label.log" 2>&1 &
    pid=$!
    for attempt in {1..100}; do
        if grep -qF "[net] open http://localhost:$http/" "$TMPDIR/$label.log"; then break; fi
        kill -0 "$pid" 2>/dev/null || return 1
        sleep 0.05
    done
    grep -qF "[net] open http://localhost:$http/" "$TMPDIR/$label.log"
    local primary=$http
    if [[ $# != 0 ]]; then primary=$ws; fi
    if ! WS_PORT=$primary WS_PORT_SECOND=$http node client/test/smoke.mjs > "$TMPDIR/$label.out" 2>&1; then
        tail -n 35 "$TMPDIR/$label.out" >&2
        return 1
    fi
    stop_server
    grep -Eq '你周围有：(Alice.*猫.*猫|猫.*Alice.*猫|猫.*猫.*Alice)' "$TMPDIR/$label.out"
    grep -Eq 'Around you: (李雷.*cat.*cat|.*cat.*李雷.*cat|.*cat.*cat.*李雷)' "$TMPDIR/$label.out"
    if grep -Eiq 'runtime error|Runtime in' "$TMPDIR/$label.log"; then return 1; fi
    echo "PASS $label (two locales)"
}

run_smokes() {
    cd "$here"
    pid=
    trap stop_server EXIT
    (cd "$fixtures" && MOUSE_HTTP=$http MOUSE_WS=$ws node tests/mouse/mouse.mjs)
    mkdir -p "$TMPDIR/hello"
    cp -a examples/hello/{code,icons,i18n,maps,dmrun.json,hello.dme} "$TMPDIR/hello/"
    run_smoke smoke --ws "$ws"
    run_smoke shared-port
}

run_network_checks() {
    run_native
    run_smokes
}

phase_records=()

start_phase() {
    local label=$1
    shift
    mkdir "$scratch/$label"
    log_info "== Starting $label =="
    (
        # The parent gives this phase a process group. Keep its children in it
        # so cancellation can stop an entire phase, including its servers.
        set +m
        export TMPDIR=$scratch/$label SMOKE_TMP=$scratch/$label
        local t0 t1 rc=0
        t0=$(date +%s%3N)
        # A function on the left of || runs with errexit suppressed throughout.
        # Isolate it so an early failure survives later successful commands,
        # while this wrapper can still record elapsed time and the exit status.
        set +e
        (set -e; "$@")
        rc=$?
        t1=$(date +%s%3N)
        printf '%d\n' "$((t1 - t0))" > "$scratch/$label.ms"
        exit "$rc"
    ) > "$scratch/$label.log" 2>&1 &
    phase_pids[$label]=$!
    phases+=("$label")
}

# Leave room for Cargo, TypeScript and the small network fixtures on busy hosts.
cores=$(nproc)
diff_jobs=$((cores > 4 ? cores - 4 : 1))

set -m
if [[ ${DMRUN_SKIP_RUST:-0} != 1 ]]; then
    start_phase rust run_rust
else
    log_info "SKIP Rust build and tests (DMRUN_SKIP_RUST=1)."
fi
start_phase client run_client
if (( has_byond )); then
    start_phase difftest env DMRUN_DIFF_JOBS="${DMRUN_DIFF_JOBS:-$diff_jobs}" bash tests/difftest.sh
fi
if [[ $check_mode == full ]]; then
    if (( has_byond )); then
        start_phase savefile bash tests/savefile/oracle.sh "$dmrun"
        for byond_bin in /nix/store/*-byond-516.1688/bin /nix/store/*-byond-516.1689/bin; do
            if [[ -x $byond_bin/DreamMaker && -x $byond_bin/DreamDaemon &&
                  ! $byond_bin/DreamMaker -ef $DM ]]; then
                version_dir=${byond_bin%/bin}
                start_phase "savefile-${version_dir##*-byond-}" env DM="$byond_bin/DreamMaker" DD="$byond_bin/DreamDaemon" \
                    bash tests/savefile/oracle.sh "$dmrun"
            fi
        done
        if [[ $("$DD" -version 2>&1) == *"Version 516.1689"* ]]; then
            start_phase bridge-stock bash tests/native/bridge-stock/run.sh "$scratch/bridge-stock/matrix"
        else
            log_info "SKIP stock bridge matrix (requires BYOND 516.1689)."
        fi
        start_phase world-endpoint python3 tests/native/world-endpoint.py
    fi
    start_phase shared-port python3 tests/native/shared-port.py
    if (( (http >= native_port && http <= native_port + 2) || http == input_port ||
          (ws >= native_port && ws <= native_port + 2) || ws == input_port )); then
        # A caller may explicitly reuse a port across the two phases.
        start_phase network run_network_checks
    else
        start_phase native run_native
        start_phase smokes run_smokes
    fi
    start_phase extensions run_extensions
    if (( has_byond )) && [[ -n ${RUST_G_LIB:-} ]]; then
        start_phase extensions-stock run_stock_extensions
    else
        log_info "SKIP stock rust-g cave, noise and sound oracles (requires DM, DD and 32-bit RUST_G_LIB)."
    fi
    start_phase deployment run_deployment
    start_phase world-checks run_world_checks
else
    start_phase smokes run_smokes
    start_phase world-checks run_world_checks
fi

gate_failed=0
phase_passes=0 phase_failures=0
collect_phases() {
    local label status elapsed_ms state
    for label in "${phases[@]}"; do
        status=0
        wait "${phase_pids[$label]}" || status=$?
        elapsed_ms=0
        if [[ -f "$scratch/$label.ms" ]]; then
            read -r elapsed_ms < "$scratch/$label.ms" || elapsed_ms=0
        fi
        unset 'phase_pids[$label]'
        log_info "== $label =="
        if (( json_stdout )); then
            cat "$scratch/$label.log" >&2
        else
            cat "$scratch/$label.log"
        fi
        if (( status == 0 )); then
            log_info "PASS phase $label"
            phase_passes=$((phase_passes + 1))
            state=pass
        else
            log_info "FAIL phase $label (exit $status)"
            phase_failures=$((phase_failures + 1))
            gate_failed=1
            state=fail
        fi
        phase_records+=("$(printf '{"name":"%s","status":"%s","exit_code":%d,"elapsed_ms":%d}' "$label" "$state" "$status" "$elapsed_ms")")
    done
    phases=()
}
collect_phases

gate_end_ms=$(date +%s%3N)
gate_elapsed_ms=$((gate_end_ms - gate_start_ms))
log_info "== $phase_passes phases passed, $phase_failures phases failed"

if (( json_stdout )) || [[ -n $json_file ]]; then
    phases_json=$(IFS=,; printf '[%s]' "${phase_records[*]}")
    byond=not_run
    if (( has_byond )); then byond=attempted; fi
    summary_json=$(printf '{"mode":"%s","profile":"%s","byond_oracle":"%s","passed":%d,"failed":%d,"elapsed_ms":%d,"phases":%s}' \
        "$check_mode" "$profile" "$byond" "$phase_passes" "$phase_failures" "$gate_elapsed_ms" "$phases_json")
    if [[ -n $json_file ]]; then
        printf '%s\n' "$summary_json" > "$json_file"
    fi
    if (( json_stdout )); then
        printf '%s\n' "$summary_json"
    fi
fi

(( gate_failed == 0 ))
passed=1
