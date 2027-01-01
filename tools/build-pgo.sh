#!/usr/bin/env bash
# Reproducible 2-stage LLVM Profile-Guided Optimization (PGO) build for Linux dmrun.
#
# Stage 1: Build instrumented `dmrun` with `-Cprofile-generate`.
# Stage 2: Execute `examples/bench/bench.dme` (plus any other `examples/bench/*.dme`
#          and user-supplied `--workload` `.dme` files) in headless mode to collect
#          raw LLVM profiles (`.profraw`), then merge with `llvm-profdata merge`.
# Stage 3: Rebuild `dmrun` with `-Cprofile-use` using the merged profile.
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: tools/build-pgo.sh [options]

Build a Linux PGO-optimized `dmrun` server binary using a reproducible 2-stage
LLVM profile-generate / profile-use pipeline.

Options:
  --features <list>      Cargo features for `dmrun` (default: jemalloc,jit).
                         Pass "" or use --no-features to disable optional features.
  --no-features          Build without optional Cargo features.
  --out <path>           Destination path for the final PGO-optimized binary
                         (default: <repo>/target/pgo/dmrun).
  --profile <name>       Cargo build profile (default: release).
  --target <triple>      Target triple (default: rustc host triple).
  --ticks <N>            Max ticks per training `.dme` workload (default: 20).
  --workload <path.dme>  Additional `.dme` workload to run during training
                         (repeatable; always runs examples/bench/*.dme first).
  --keep-profdata <dir>  Copy merged.profdata (and raw profiles) to <dir>.
  -h, --help             Show this help text.

Environment:
  LLVM_PROFDATA          Optional explicit path to `llvm-profdata`.
  EXTRA_RUSTFLAGS        Optional additional flags passed via RUSTFLAGS.

Prerequisites:
  rustup component add llvm-tools-preview
EOF
}

die() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}

if [[ "$(uname -s)" != "Linux" ]]; then
    die "tools/build-pgo.sh is intended for Linux hosts (detected: $(uname -s))"
fi

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"

FEATURES="jemalloc,jit"
OUT_PATH=""
PROFILE="release"
TARGET_TRIPLE=""
TICKS="20"
KEEP_PROFDATA=""
EXTRA_WORKLOADS=()

while [[ $# -gt 0 ]]; do
    case "$1" in
        --features)
            [[ $# -ge 2 ]] || die "--features requires an argument"
            FEATURES="$2"
            shift 2
            ;;
        --features=*)
            FEATURES="${1#*=}"
            shift
            ;;
        --no-features)
            FEATURES=""
            shift
            ;;
        --out)
            [[ $# -ge 2 ]] || die "--out requires a path"
            OUT_PATH="$2"
            shift 2
            ;;
        --out=*)
            OUT_PATH="${1#*=}"
            shift
            ;;
        --profile)
            [[ $# -ge 2 ]] || die "--profile requires a name"
            PROFILE="$2"
            shift 2
            ;;
        --profile=*)
            PROFILE="${1#*=}"
            shift
            ;;
        --target)
            [[ $# -ge 2 ]] || die "--target requires a triple"
            TARGET_TRIPLE="$2"
            shift 2
            ;;
        --target=*)
            TARGET_TRIPLE="${1#*=}"
            shift
            ;;
        --ticks)
            [[ $# -ge 2 ]] || die "--ticks requires an integer"
            TICKS="$2"
            shift 2
            ;;
        --ticks=*)
            TICKS="${1#*=}"
            shift
            ;;
        --workload)
            [[ $# -ge 2 ]] || die "--workload requires a .dme path"
            EXTRA_WORKLOADS+=("$2")
            shift 2
            ;;
        --workload=*)
            EXTRA_WORKLOADS+=("${1#*=}")
            shift
            ;;
        --keep-profdata)
            [[ $# -ge 2 ]] || die "--keep-profdata requires a directory path"
            KEEP_PROFDATA="$2"
            shift 2
            ;;
        --keep-profdata=*)
            KEEP_PROFDATA="${1#*=}"
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            die "unknown option: $1 (see --help)"
            ;;
    esac
done

if ! [[ "$TICKS" =~ ^[0-9]+$ ]]; then
    die "--ticks must be a non-negative integer (got: $TICKS)"
fi

command -v cargo >/dev/null 2>&1 || die "cargo not found in PATH"
command -v rustc >/dev/null 2>&1 || die "rustc not found in PATH"

HOST_TRIPLE="$(rustc -vV | awk '/^host: / {print $2}')"
[[ -n "$HOST_TRIPLE" ]] || die "failed to detect rustc host triple"
if [[ -z "$TARGET_TRIPLE" ]]; then
    TARGET_TRIPLE="$HOST_TRIPLE"
fi

if [[ -z "$OUT_PATH" ]]; then
    OUT_PATH="${ROOT}/target/pgo/dmrun"
fi

find_llvm_profdata() {
    if [[ -n "${LLVM_PROFDATA:-}" ]]; then
        [[ -x "$LLVM_PROFDATA" ]] || die "LLVM_PROFDATA is not executable: $LLVM_PROFDATA"
        printf '%s\n' "$LLVM_PROFDATA"
        return 0
    fi

    local sysroot rust_profdata
    sysroot="$(rustc --print sysroot)"
    rust_profdata="${sysroot}/lib/rustlib/${HOST_TRIPLE}/bin/llvm-profdata"
    if [[ -x "$rust_profdata" ]]; then
        printf '%s\n' "$rust_profdata"
        return 0
    fi

    if command -v llvm-profdata >/dev/null 2>&1; then
        printf 'warning: rustc sysroot llvm-profdata not found; falling back to %s (may mismatch rustc LLVM version)\n' \
            "$(command -v llvm-profdata)" >&2
        command -v llvm-profdata
        return 0
    fi

    cat >&2 <<'EOF'
error: `llvm-profdata` not found.
Install the matching LLVM tools for your active Rust toolchain with:
  rustup component add llvm-tools-preview
EOF
    exit 1
}

PROFDATA_BIN="$(find_llvm_profdata)"

# Collect training workloads: examples/bench/bench.dme first, then any other
# examples/bench/*.dme in deterministic sorted order, plus --workload arguments.
WORKLOADS=()
BENCH_MAIN="${ROOT}/examples/bench/bench.dme"
if [[ -f "$BENCH_MAIN" ]]; then
    WORKLOADS+=("$BENCH_MAIN")
fi

shopt -s nullglob
BENCH_OTHERS=("${ROOT}"/examples/bench/*.dme)
shopt -u nullglob
if [[ ${#BENCH_OTHERS[@]} -gt 0 ]]; then
    mapfile -t SORTED_BENCH < <(printf '%s\n' "${BENCH_OTHERS[@]}" | LC_ALL=C sort)
    for dme in "${SORTED_BENCH[@]}"; do
        if [[ "$dme" != "$BENCH_MAIN" ]]; then
            WORKLOADS+=("$dme")
        fi
    done
fi

for extra in "${EXTRA_WORKLOADS[@]}"; do
    [[ -f "$extra" ]] || die "workload file not found: $extra"
    WORKLOADS+=("$(realpath -e -- "$extra")")
done

if [[ ${#WORKLOADS[@]} -eq 0 ]]; then
    die "no training .dme workloads found under ${ROOT}/examples/bench/ or via --workload"
fi

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/dmrun-pgo.XXXXXXXX")"
PROFRAW_DIR="${WORK_DIR}/profraw"
MERGED_PROFDATA="${WORK_DIR}/merged.profdata"
STAGE1_TARGET="${WORK_DIR}/target-gen"
STAGE2_TARGET="${WORK_DIR}/target-use"
mkdir -p "$PROFRAW_DIR" "$STAGE1_TARGET" "$STAGE2_TARGET"

cleanup() {
    rm -rf -- "$WORK_DIR"
}
trap cleanup EXIT

CARGO_ARGS=(
    build
    --locked
    --manifest-path "${ROOT}/Cargo.toml"
    --profile "$PROFILE"
    --target "$TARGET_TRIPLE"
    -p dmrun
    --bin dmrun
)
if [[ -n "$FEATURES" ]]; then
    CARGO_ARGS+=(--features "$FEATURES")
fi

PROFILE_DIR="$PROFILE"
if [[ "$PROFILE" == "dev" ]]; then
    PROFILE_DIR="debug"
fi

HAS_JIT=0
if [[ ",${FEATURES}," == *",jit,"* ]]; then
    HAS_JIT=1
fi

EXTRA_FLAGS="${EXTRA_RUSTFLAGS:-}"

printf '==> [PGO] host=%s target=%s profile=%s features=%s\n' \
    "$HOST_TRIPLE" "$TARGET_TRIPLE" "$PROFILE" "${FEATURES:-<none>}"
printf '==> [PGO] llvm-profdata=%s\n' "$PROFDATA_BIN"
printf '==> [PGO] Stage 1/3: building instrumented dmrun (-Cprofile-generate)\n'

RUSTFLAGS="-Cprofile-generate=${PROFRAW_DIR}${EXTRA_FLAGS:+ ${EXTRA_FLAGS}}" \
CARGO_TARGET_DIR="$STAGE1_TARGET" \
    cargo "${CARGO_ARGS[@]}"

STAGE1_BIN="${STAGE1_TARGET}/${TARGET_TRIPLE}/${PROFILE_DIR}/dmrun"
[[ -x "$STAGE1_BIN" ]] || die "instrumented binary not found at: $STAGE1_BIN"

printf '==> [PGO] Stage 2/3: running %d training workload(s)\n' "${#WORKLOADS[@]}"
for dme in "${WORKLOADS[@]}"; do
    printf '    -> bytecode: %s\n' "$dme"
    LLVM_PROFILE_FILE="${PROFRAW_DIR}/dmrun-%p-%m.profraw" \
    DMRUN_VM=on \
    DMRUN_JIT=0 \
        "$STAGE1_BIN" run "$dme" --headless --fast --no-cache --ticks "$TICKS"

    if [[ "$HAS_JIT" -eq 1 ]]; then
        printf '    -> jit:      %s\n' "$dme"
        LLVM_PROFILE_FILE="${PROFRAW_DIR}/dmrun-%p-%m.profraw" \
        DMRUN_VM=on \
        DMRUN_JIT=1 \
            "$STAGE1_BIN" run "$dme" --headless --fast --no-cache --ticks "$TICKS"
    fi
done

shopt -s nullglob
PROFRAW_FILES=("${PROFRAW_DIR}"/*.profraw)
shopt -u nullglob
if [[ ${#PROFRAW_FILES[@]} -eq 0 ]]; then
    die "training workloads produced no .profraw files in ${PROFRAW_DIR}"
fi

printf '==> [PGO] Merging %d raw profile(s) with llvm-profdata\n' "${#PROFRAW_FILES[@]}"
"$PROFDATA_BIN" merge -o "$MERGED_PROFDATA" "${PROFRAW_FILES[@]}"
[[ -s "$MERGED_PROFDATA" ]] || die "merged profile is empty: $MERGED_PROFDATA"

if [[ -n "$KEEP_PROFDATA" ]]; then
    mkdir -p "$KEEP_PROFDATA"
    cp -- "$MERGED_PROFDATA" "${KEEP_PROFDATA}/merged.profdata"
    cp -- "${PROFRAW_FILES[@]}" "${KEEP_PROFDATA}/"
    printf '==> [PGO] Saved profiles to %s\n' "$KEEP_PROFDATA"
fi

printf '==> [PGO] Stage 3/3: building PGO-optimized dmrun (-Cprofile-use)\n'
RUSTFLAGS="-Cprofile-use=${MERGED_PROFDATA}${EXTRA_FLAGS:+ ${EXTRA_FLAGS}}" \
CARGO_TARGET_DIR="$STAGE2_TARGET" \
    cargo "${CARGO_ARGS[@]}"

STAGE2_BIN="${STAGE2_TARGET}/${TARGET_TRIPLE}/${PROFILE_DIR}/dmrun"
[[ -x "$STAGE2_BIN" ]] || die "optimized binary not found at: $STAGE2_BIN"

OUT_DIR="$(dirname -- "$OUT_PATH")"
mkdir -p "$OUT_DIR"
install -m 0755 -- "$STAGE2_BIN" "$OUT_PATH"

printf '==> [PGO] Done: %s\n' "$OUT_PATH"
