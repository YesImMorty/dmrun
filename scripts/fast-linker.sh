#!/usr/bin/env bash
# Auto-accelerating linker wrapper for DMRun Rust builds on Linux x86_64.
#
# Detection order (unless overridden by DMRUN_LINKER):
#   1. mold   ($PATH, then /nix/store preferring Nix bintools-wrapped mold)
#   2. ld.lld ($PATH, then /nix/store preferring Nix bintools-wrapped lld)
#   3. Default system C compiler driver (cc)
#
# Safety:
#   - Non-Linux / non-x86_64 hosts and cross-compile invocations (e.g.
#     x86_64-pc-windows-gnu, -m32, *.exe/*.dll/*.wasm, or caller-specified
#     -fuse-ld=*) pass all arguments straight through to cc untouched.
#   - /nix/store discovery is cached per /nix/store mtime so repeated links
#     avoid rescanning tens of thousands of store entries.
#
# Environment variables:
#   DMRUN_LINKER=auto|mold|lld|gold|ld|default|off   (default: auto)
#   DMRUN_LINKER_CC=/path/to/cc                      (default: cc)
#   DMRUN_LINKER_VERBOSE=1                           (log selection to stderr)
#
# Diagnostic helper:
#   scripts/fast-linker.sh --dmrun-print-linker
set -euo pipefail

self_path=${BASH_SOURCE[0]}

pick_cc() {
    local candidate resolved
    for candidate in "${DMRUN_LINKER_CC:-}" cc gcc clang; do
        [[ -n "$candidate" ]] || continue
        resolved=$(command -v -- "$candidate" 2>/dev/null) || continue
        if [[ ! "$resolved" -ef "$self_path" ]]; then
            printf '%s\n' "$resolved"
            return 0
        fi
    done
    echo "fast-linker.sh: no C compiler driver (cc/gcc/clang) found on PATH" >&2
    exit 127
}

cc_bin=$(pick_cc)

# Pass through untouched on non-Linux/non-x86_64 hosts or cross-compile links.
should_passthrough() {
    local host_sm
    host_sm=$(uname -sm 2>/dev/null || echo "")
    [[ "$host_sm" == "Linux x86_64" ]] || return 0

    local expect_target=0 expect_out=0 arg
    for arg in "$@"; do
        if (( expect_target )); then
            expect_target=0
            case "$arg" in
                x86_64*linux*) ;;
                *) return 0 ;;
            esac
            continue
        fi
        if (( expect_out )); then
            expect_out=0
            case "$arg" in
                *.exe|*.dll|*.wasm|*.dylib|*.EXE|*.DLL) return 0 ;;
            esac
            continue
        fi
        case "$arg" in
            -fuse-ld=*|-m32|-Wl,--out-implib*|-Wl,--subsystem*|-Wl,--dll)
                return 0 ;;
            -target|--target)
                expect_target=1 ;;
            --target=*)
                case "${arg#--target=}" in
                    x86_64*linux*) ;;
                    *) return 0 ;;
                esac ;;
            -o)
                expect_out=1 ;;
            -o*.exe|-o*.dll|-o*.wasm|-o*.dylib|-o*.EXE|-o*.DLL)
                return 0 ;;
        esac
    done
    return 1
}

pick_latest_nix_dir() {
    local cand best=""
    local -a valid=()
    for cand in "$@"; do
        [[ -x "$cand" ]] && valid+=("$cand")
    done
    (( ${#valid[@]} == 0 )) && return 1
    if (( ${#valid[@]} == 1 )); then
        printf '%s\n' "${valid[0]%/*}"
        return 0
    fi
    best=$(
        for cand in "${valid[@]}"; do
            local base=${cand#/nix/store/}
            printf '%s\t%s\n' "${base#*-}" "$cand"
        done | LC_ALL=C sort -t $'\t' -k1,1V | tail -n 1 | cut -f2
    )
    [[ -n "$best" ]] && printf '%s\n' "${best%/*}"
}

cache_file_path() {
    local base=${XDG_CACHE_HOME:-${HOME:-/tmp}/.cache}
    printf '%s/dmrun/fast-linker-v1.cache\n' "$base"
}

nix_mold_dir=""
nix_lld_dir=""
nix_cache_loaded=0

load_nix_linkers() {
    (( nix_cache_loaded )) && return 0
    nix_cache_loaded=1
    [[ -d /nix/store ]] || return 0

    local nix_mtime cache_file c_mtime="" c_mold="" c_lld=""
    nix_mtime=$(stat -c %Y /nix/store 2>/dev/null || echo 0)
    cache_file=$(cache_file_path)

    if [[ -r "$cache_file" ]]; then
        IFS='|' read -r c_mtime c_mold c_lld < "$cache_file" 2>/dev/null || true
        if [[ "$c_mtime" == "$nix_mtime" ]]; then
            local valid=1
            if [[ -n "$c_mold" && ! -x "$c_mold/ld.mold" && ! -x "$c_mold/mold" ]]; then
                valid=0
            fi
            if [[ -n "$c_lld" && ! -x "$c_lld/ld.lld" ]]; then
                valid=0
            fi
            if (( valid )); then
                nix_mold_dir=$c_mold
                nix_lld_dir=$c_lld
                return 0
            fi
        fi
    fi

    shopt -s nullglob
    # Prefer Nix bintools-wrapped linkers so RUNPATH / Nix purity flags are preserved.
    nix_mold_dir=$(pick_latest_nix_dir /nix/store/*-mold-*-wrapper-*/bin/ld.mold /nix/store/*-mold-wrapped-*/bin/ld.mold) || \
        nix_mold_dir=$(pick_latest_nix_dir /nix/store/*-mold-*/bin/ld.mold /nix/store/*-mold-*/bin/mold) || \
        nix_mold_dir=""

    nix_lld_dir=$(pick_latest_nix_dir /nix/store/*-llvm-binutils-wrapper-*/bin/ld.lld) || \
        nix_lld_dir=$(pick_latest_nix_dir /nix/store/*-lld-*/bin/ld.lld) || \
        nix_lld_dir=""
    shopt -u nullglob

    # Best-effort atomic cache update; never fail builds in read-only environments.
    local cache_dir=${cache_file%/*}
    if mkdir -p "$cache_dir" 2>/dev/null; then
        local tmp="$cache_file.$$"
        if printf '%s|%s|%s\n' "$nix_mtime" "$nix_mold_dir" "$nix_lld_dir" > "$tmp" 2>/dev/null; then
            mv -f "$tmp" "$cache_file" 2>/dev/null || rm -f "$tmp" 2>/dev/null || true
        fi
    fi
}

find_mold_dir() {
    local p dir
    if p=$(command -v ld.mold 2>/dev/null) && [[ -x "$p" ]]; then
        printf '%s\n' "${p%/*}"
        return 0
    fi
    if p=$(command -v mold 2>/dev/null) && [[ -x "$p" ]]; then
        dir=${p%/*}
        if [[ -x "$dir/ld.mold" || -x "$dir/mold" ]]; then
            printf '%s\n' "$dir"
            return 0
        fi
    fi
    load_nix_linkers
    if [[ -n "$nix_mold_dir" && ( -x "$nix_mold_dir/ld.mold" || -x "$nix_mold_dir/mold" ) ]]; then
        printf '%s\n' "$nix_mold_dir"
        return 0
    fi
    return 1
}

find_lld_dir() {
    local p
    if p=$(command -v ld.lld 2>/dev/null) && [[ -x "$p" ]]; then
        printf '%s\n' "${p%/*}"
        return 0
    fi
    load_nix_linkers
    if [[ -n "$nix_lld_dir" && -x "$nix_lld_dir/ld.lld" ]]; then
        printf '%s\n' "$nix_lld_dir"
        return 0
    fi
    return 1
}

chosen_kind="default"
chosen_dir=""
chosen_mode="cc"

resolve_linker() {
    local req=${DMRUN_LINKER:-auto}
    case "$req" in
        ld|bfd|default|off|none|system)
            chosen_kind="default"
            chosen_dir=""
            chosen_mode="cc"
            return 0
            ;;
        gold)
            if command -v ld.gold >/dev/null 2>&1 || [[ -x "${cc_bin%/*}/ld.gold" ]]; then
                chosen_kind="gold"
                chosen_dir=""
                chosen_mode="fuse"
                return 0
            fi
            ;;
        mold)
            if chosen_dir=$(find_mold_dir); then
                chosen_kind="mold"
                if [[ -x "$chosen_dir/ld.mold" ]]; then
                    chosen_mode="fuse"
                else
                    chosen_mode="mold-run"
                fi
                return 0
            fi
            ;;
        lld)
            if chosen_dir=$(find_lld_dir); then
                chosen_kind="lld"
                chosen_mode="fuse"
                return 0
            fi
            ;;
        auto|"")
            if chosen_dir=$(find_mold_dir); then
                chosen_kind="mold"
                if [[ -x "$chosen_dir/ld.mold" ]]; then
                    chosen_mode="fuse"
                else
                    chosen_mode="mold-run"
                fi
                return 0
            fi
            if chosen_dir=$(find_lld_dir); then
                chosen_kind="lld"
                chosen_mode="fuse"
                return 0
            fi
            ;;
        *)
            echo "fast-linker.sh: unknown DMRUN_LINKER='$req', falling back to default cc" >&2
            ;;
    esac
    chosen_kind="default"
    chosen_dir=""
    chosen_mode="cc"
}

if [[ $# -eq 1 && "$1" == "--dmrun-print-linker" ]]; then
    if ! should_passthrough; then
        resolve_linker
    fi
    case "$chosen_kind" in
        mold)
            if [[ "$chosen_mode" == "mold-run" ]]; then
                printf 'mold (%s/mold via -run; cc=%s)\n' "$chosen_dir" "$cc_bin"
            else
                printf 'mold (%s/ld.mold; cc=%s)\n' "$chosen_dir" "$cc_bin"
            fi
            ;;
        lld)
            printf 'lld (%s/ld.lld; cc=%s)\n' "$chosen_dir" "$cc_bin"
            ;;
        gold)
            printf 'gold (cc=%s)\n' "$cc_bin"
            ;;
        *)
            printf 'default (cc=%s)\n' "$cc_bin"
            ;;
    esac
    exit 0
fi

if should_passthrough "$@"; then
    if [[ "${DMRUN_LINKER_VERBOSE:-0}" == "1" ]]; then
        echo "[fast-linker] passthrough -> $cc_bin" >&2
    fi
    exec "$cc_bin" "$@"
fi

resolve_linker

if [[ "${DMRUN_LINKER_VERBOSE:-0}" == "1" ]]; then
    echo "[fast-linker] kind=$chosen_kind mode=$chosen_mode dir=${chosen_dir:-<system>} cc=$cc_bin" >&2
fi

case "$chosen_mode" in
    fuse)
        # Only pass -B for non-standard directories (e.g. /nix/store/.../bin) so we
        # never shadow a custom toolchain's binutils on non-NixOS systems.
        case "$chosen_dir" in
            ""|/usr/bin|/bin|/usr/local/bin)
                exec "$cc_bin" "-fuse-ld=${chosen_kind}" "$@"
                ;;
            *)
                exec "$cc_bin" "-B${chosen_dir}" "-fuse-ld=${chosen_kind}" "$@"
                ;;
        esac
        ;;
    mold-run)
        exec "$chosen_dir/mold" -run "$cc_bin" "$@"
        ;;
    *)
        exec "$cc_bin" "$@"
        ;;
esac
