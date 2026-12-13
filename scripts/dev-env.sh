#!/usr/bin/env bash
# Zero-friction DMRun development environment bootstrap.
#
# Usage:
#   source scripts/dev-env.sh              # Export tools & paths into current shell
#   scripts/dev-env.sh <command> [args...] # Run a single command with the dev env
#   scripts/dev-env.sh                     # Print discovered tools & env summary
#   scripts/dev-env.sh --export            # Print shell export statements
#
# Auto-discovered environment:
#   DM / DD         BYOND 516.1689 (fallback 516.1688 or $PATH)
#   RUST_G_LIB      32-bit librust_g.so (6.2.0, fallback newest in /nix/store)
#   PATH            Prepends /nix/store bin dirs when absent from $PATH:
#                   bwrap (bubblewrap), mold (Nix-wrapped preferred), lld,
#                   sccache, cargo-nextest, gnumake, hyperfine
#   DMRUN_ROOT      Repository root directory
#   DMRUN_CACHE_DIR Default compiled-world / GAGS cache dir (<repo>/.dmrun-cache)
#   CARGO_INCREMENTAL Defaults to 1 for fast local edit-compile-test cycles
#
# Optional sccache acceleration (opt-in; never breaks builds when sccache is absent):
#   DMRUN_USE_SCCACHE=1 source scripts/dev-env.sh
#   # Sets RUSTC_WRAPPER=$(command -v sccache) and CARGO_INCREMENTAL=0 (required
#   # because sccache cannot cache incremental Rust artifacts).

_dmrun_dev_env_sourced=0
if (return 0 2>/dev/null); then
    _dmrun_dev_env_sourced=1
fi

if (( ! _dmrun_dev_env_sourced )); then
    set -euo pipefail
fi

_dmrun_dev_env_prepend_path() {
    local dir=$1
    [[ -n "$dir" && -d "$dir" ]] || return 0
    case ":$PATH:" in
        *":$dir:"*) ;;
        *) PATH="$dir${PATH:+:$PATH}" ;;
    esac
}

_dmrun_dev_env_pick_latest() {
    local cand best=""
    local -a valid=()
    for cand in "$@"; do
        [[ -e "$cand" ]] && valid+=("$cand")
    done
    (( ${#valid[@]} == 0 )) && return 1
    if (( ${#valid[@]} == 1 )); then
        printf '%s\n' "${valid[0]}"
        return 0
    fi
    best=$(
        for cand in "${valid[@]}"; do
            local base=${cand#/nix/store/}
            printf '%s\t%s\n' "${base#*-}" "$cand"
        done | LC_ALL=C sort -t $'\t' -k1,1V | tail -n 1 | cut -f2
    )
    [[ -n "$best" ]] && printf '%s\n' "$best"
}

_dmrun_dev_env_discover_nix() {
    # Output 9 pipe-delimited fields:
    #   mtime|byond_bin|rust_g_lib|bwrap_bin|mold_bin|lld_bin|sccache_bin|nextest_bin|make_bin|hyperfine_bin
    [[ -d /nix/store ]] || return 1

    local nix_mtime cache_base cache_file
    nix_mtime=$(stat -c %Y /nix/store 2>/dev/null || echo 0)
    cache_base=${XDG_CACHE_HOME:-${HOME:-/tmp}/.cache}
    cache_file="$cache_base/dmrun/dev-env-v1.cache"

    if [[ -r "$cache_file" ]]; then
        local c_line="" c_mtime=""
        IFS= read -r c_line < "$cache_file" 2>/dev/null || true
        c_mtime=${c_line%%|*}
        if [[ -n "$c_line" && "$c_mtime" == "$nix_mtime" ]]; then
            local _m c_byond c_rustg c_bwrap c_mold c_lld c_sccache c_nextest c_make c_hyper
            IFS='|' read -r _m c_byond c_rustg c_bwrap c_mold c_lld c_sccache c_nextest c_make c_hyper <<< "$c_line"
            local ok=1
            [[ -z "$c_byond"   || ( -x "$c_byond/DreamMaker" && -x "$c_byond/DreamDaemon" ) ]] || ok=0
            [[ -z "$c_rustg"   || -f "$c_rustg" ]] || ok=0
            [[ -z "$c_bwrap"   || -x "$c_bwrap/bwrap" ]] || ok=0
            [[ -z "$c_mold"    || -x "$c_mold/mold" || -x "$c_mold/ld.mold" ]] || ok=0
            [[ -z "$c_lld"     || -x "$c_lld/ld.lld" ]] || ok=0
            [[ -z "$c_sccache" || -x "$c_sccache/sccache" ]] || ok=0
            [[ -z "$c_nextest" || -x "$c_nextest/cargo-nextest" ]] || ok=0
            [[ -z "$c_make"    || -x "$c_make/make" ]] || ok=0
            [[ -z "$c_hyper"   || -x "$c_hyper/hyperfine" ]] || ok=0
            if (( ok )); then
                printf '%s\n' "$c_line"
                return 0
            fi
        fi
    fi

    # Single-pass directory scan over /nix/store avoids repeated 100k-entry globs.
    local -a byond_89=() byond_88=() rustg_62=() rustg_any=()
    local -a bwrap_c=() mold_wrap_c=() mold_raw_c=() lld_wrap_c=() lld_raw_c=()
    local -a sccache_c=() nextest_c=() make_c=() hyper_c=()
    local entry path
    while IFS= read -r entry; do
        case "$entry" in
            *.drv|*-fish-completions|*_fish-completions|*-man|*-doc|*-info|*.patch|*.diff|*.sh)
                continue ;;
            *-byond-516.1689)
                path="/nix/store/$entry/bin"
                [[ -x "$path/DreamMaker" && -x "$path/DreamDaemon" ]] && byond_89+=("$path") ;;
            *-byond-516.1688)
                path="/nix/store/$entry/bin"
                [[ -x "$path/DreamMaker" && -x "$path/DreamDaemon" ]] && byond_88+=("$path") ;;
            *-rust-g-6.2.0)
                path="/nix/store/$entry/lib/librust_g.so"
                [[ -f "$path" ]] && rustg_62+=("$path") ;;
            *-rust-g-*)
                path="/nix/store/$entry/lib/librust_g.so"
                [[ -f "$path" ]] && rustg_any+=("$path") ;;
            *-bubblewrap-*)
                path="/nix/store/$entry/bin/bwrap"
                [[ -x "$path" ]] && bwrap_c+=("$path") ;;
            *-mold-*-wrapper-*|*-mold-wrapped-*)
                path="/nix/store/$entry/bin/ld.mold"
                [[ -x "$path" ]] && mold_wrap_c+=("$path") ;;
            *-mold-*)
                path="/nix/store/$entry/bin/mold"
                [[ -x "$path" ]] && mold_raw_c+=("$path") ;;
            *-llvm-binutils-wrapper-*)
                path="/nix/store/$entry/bin/ld.lld"
                [[ -x "$path" ]] && lld_wrap_c+=("$path") ;;
            *-lld-*)
                path="/nix/store/$entry/bin/ld.lld"
                [[ -x "$path" ]] && lld_raw_c+=("$path") ;;
            *-sccache-*)
                path="/nix/store/$entry/bin/sccache"
                [[ -x "$path" ]] && sccache_c+=("$path") ;;
            *-cargo-nextest-*)
                path="/nix/store/$entry/bin/cargo-nextest"
                [[ -x "$path" ]] && nextest_c+=("$path") ;;
            *-gnumake-*)
                path="/nix/store/$entry/bin/make"
                [[ -x "$path" ]] && make_c+=("$path") ;;
            *-hyperfine-*)
                path="/nix/store/$entry/bin/hyperfine"
                [[ -x "$path" ]] && hyper_c+=("$path") ;;
        esac
    done < <(ls -U /nix/store 2>/dev/null | grep -E -- '-(byond-516\.168[89]|rust-g-|bubblewrap-|mold-|llvm-binutils-wrapper-|lld-|sccache-|cargo-nextest-|gnumake-|hyperfine-)' || true)

    local byond_bin="" rustg_lib="" bwrap_bin="" mold_bin="" lld_bin=""
    local sccache_bin="" nextest_bin="" make_bin="" hyper_bin="" tmp_p=""

    if (( ${#byond_89[@]} )); then
        byond_bin=$(_dmrun_dev_env_pick_latest "${byond_89[@]}") || byond_bin=""
    elif (( ${#byond_88[@]} )); then
        byond_bin=$(_dmrun_dev_env_pick_latest "${byond_88[@]}") || byond_bin=""
    fi

    if (( ${#rustg_62[@]} )); then
        rustg_lib=$(_dmrun_dev_env_pick_latest "${rustg_62[@]}") || rustg_lib=""
    elif (( ${#rustg_any[@]} )); then
        rustg_lib=$(_dmrun_dev_env_pick_latest "${rustg_any[@]}") || rustg_lib=""
    fi

    if (( ${#bwrap_c[@]} )) && tmp_p=$(_dmrun_dev_env_pick_latest "${bwrap_c[@]}"); then
        bwrap_bin=${tmp_p%/*}
    fi
    if (( ${#mold_wrap_c[@]} )) && tmp_p=$(_dmrun_dev_env_pick_latest "${mold_wrap_c[@]}"); then
        mold_bin=${tmp_p%/*}
    elif (( ${#mold_raw_c[@]} )) && tmp_p=$(_dmrun_dev_env_pick_latest "${mold_raw_c[@]}"); then
        mold_bin=${tmp_p%/*}
    fi
    if (( ${#lld_wrap_c[@]} )) && tmp_p=$(_dmrun_dev_env_pick_latest "${lld_wrap_c[@]}"); then
        lld_bin=${tmp_p%/*}
    elif (( ${#lld_raw_c[@]} )) && tmp_p=$(_dmrun_dev_env_pick_latest "${lld_raw_c[@]}"); then
        lld_bin=${tmp_p%/*}
    fi
    if (( ${#sccache_c[@]} )) && tmp_p=$(_dmrun_dev_env_pick_latest "${sccache_c[@]}"); then
        sccache_bin=${tmp_p%/*}
    fi
    if (( ${#nextest_c[@]} )) && tmp_p=$(_dmrun_dev_env_pick_latest "${nextest_c[@]}"); then
        nextest_bin=${tmp_p%/*}
    fi
    if (( ${#make_c[@]} )) && tmp_p=$(_dmrun_dev_env_pick_latest "${make_c[@]}"); then
        make_bin=${tmp_p%/*}
    fi
    if (( ${#hyper_c[@]} )) && tmp_p=$(_dmrun_dev_env_pick_latest "${hyper_c[@]}"); then
        hyper_bin=${tmp_p%/*}
    fi

    local result="$nix_mtime|$byond_bin|$rustg_lib|$bwrap_bin|$mold_bin|$lld_bin|$sccache_bin|$nextest_bin|$make_bin|$hyper_bin"
    local cache_dir=${cache_file%/*}
    if mkdir -p "$cache_dir" 2>/dev/null; then
        local tmp="$cache_file.$$"
        if printf '%s\n' "$result" > "$tmp" 2>/dev/null; then
            mv -f "$tmp" "$cache_file" 2>/dev/null || rm -f "$tmp" 2>/dev/null || true
        fi
    fi
    printf '%s\n' "$result"
}

_dmrun_dev_env_init() {
    local script_src="${BASH_SOURCE[0]}"
    local repo_root
    repo_root=$(cd -- "$(dirname -- "$script_src")/.." && pwd -P)

    export DMRUN_ROOT="$repo_root"
    export DMRUN_CACHE_DIR="${DMRUN_CACHE_DIR:-$repo_root/.dmrun-cache}"

    local nix_info="" _m="" nix_byond="" nix_rustg="" nix_bwrap="" nix_mold=""
    local nix_lld="" nix_sccache="" nix_nextest="" nix_make="" nix_hyper=""
    if nix_info=$(_dmrun_dev_env_discover_nix 2>/dev/null); then
        IFS='|' read -r _m nix_byond nix_rustg nix_bwrap nix_mold nix_lld nix_sccache nix_nextest nix_make nix_hyper <<< "$nix_info"
    fi

    # BYOND DreamMaker / DreamDaemon (516.1689 preferred, fallback 516.1688 or $PATH)
    if [[ -z "${DM:-}" || ! -x "${DM:-}" ]]; then
        if [[ -n "$nix_byond" && -x "$nix_byond/DreamMaker" ]]; then
            DM=$(realpath -s "$nix_byond/DreamMaker")
        elif command -v DreamMaker >/dev/null 2>&1; then
            DM=$(realpath -s "$(command -v DreamMaker)")
        fi
    fi
    if [[ -z "${DD:-}" || ! -x "${DD:-}" ]]; then
        if [[ -n "$nix_byond" && -x "$nix_byond/DreamDaemon" ]]; then
            DD=$(realpath -s "$nix_byond/DreamDaemon")
        elif command -v DreamDaemon >/dev/null 2>&1; then
            DD=$(realpath -s "$(command -v DreamDaemon)")
        fi
    fi
    [[ -n "${DM:-}" ]] && export DM
    [[ -n "${DD:-}" ]] && export DD

    # Stock 32-bit rust_g library for oracle tests
    if [[ -z "${RUST_G_LIB:-}" || ! -f "${RUST_G_LIB:-}" ]]; then
        if [[ -n "$nix_rustg" && -f "$nix_rustg" ]]; then
            RUST_G_LIB=$(realpath -s "$nix_rustg")
        fi
    fi
    [[ -n "${RUST_G_LIB:-}" ]] && export RUST_G_LIB

    # Prepend Nix-cached developer tools to PATH only if not already available
    if ! command -v hyperfine >/dev/null 2>&1 && [[ -n "$nix_hyper" ]]; then
        _dmrun_dev_env_prepend_path "$nix_hyper"
    fi
    if ! command -v make >/dev/null 2>&1 && [[ -n "$nix_make" ]]; then
        _dmrun_dev_env_prepend_path "$nix_make"
    fi
    if ! command -v cargo-nextest >/dev/null 2>&1 && [[ -n "$nix_nextest" ]]; then
        _dmrun_dev_env_prepend_path "$nix_nextest"
    fi
    if ! command -v sccache >/dev/null 2>&1 && [[ -n "$nix_sccache" ]]; then
        _dmrun_dev_env_prepend_path "$nix_sccache"
    fi
    if ! command -v ld.lld >/dev/null 2>&1 && [[ -n "$nix_lld" ]]; then
        _dmrun_dev_env_prepend_path "$nix_lld"
    fi
    if ! command -v ld.mold >/dev/null 2>&1 && ! command -v mold >/dev/null 2>&1 && [[ -n "$nix_mold" ]]; then
        _dmrun_dev_env_prepend_path "$nix_mold"
    fi
    if ! command -v bwrap >/dev/null 2>&1 && [[ -n "$nix_bwrap" ]]; then
        _dmrun_dev_env_prepend_path "$nix_bwrap"
    fi
    export PATH

    # Optional sccache wrapper: opt in via DMRUN_USE_SCCACHE=1.
    # sccache cannot cache incremental Rust artifacts, so disable CARGO_INCREMENTAL
    # only when sccache is actively enabled and present on PATH.
    if [[ "${DMRUN_USE_SCCACHE:-0}" == "1" ]]; then
        if command -v sccache >/dev/null 2>&1; then
            export RUSTC_WRAPPER="${RUSTC_WRAPPER:-$(command -v sccache)}"
            export CARGO_INCREMENTAL=0
        else
            echo "dev-env.sh: DMRUN_USE_SCCACHE=1 set but sccache not found; continuing without RUSTC_WRAPPER" >&2
            export CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-1}"
        fi
    else
        export CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-1}"
    fi
}

_dmrun_dev_env_init

if (( ! _dmrun_dev_env_sourced )); then
    if (( $# == 0 )) || [[ "$1" == "--print" ]]; then
        printf 'DMRUN_ROOT=%s\n' "${DMRUN_ROOT:-}"
        printf 'DMRUN_CACHE_DIR=%s\n' "${DMRUN_CACHE_DIR:-}"
        printf 'CARGO_INCREMENTAL=%s\n' "${CARGO_INCREMENTAL:-}"
        printf 'RUSTC_WRAPPER=%s\n' "${RUSTC_WRAPPER:-<unset>}"
        printf 'DM=%s\n' "${DM:-<not found>}"
        printf 'DD=%s\n' "${DD:-<not found>}"
        printf 'RUST_G_LIB=%s\n' "${RUST_G_LIB:-<not found>}"
        printf 'bwrap=%s\n' "$(command -v bwrap 2>/dev/null || echo '<not found>')"
        printf 'mold=%s\n' "$(command -v mold 2>/dev/null || echo '<not found>')"
        printf 'ld.lld=%s\n' "$(command -v ld.lld 2>/dev/null || echo '<not found>')"
        printf 'make=%s\n' "$(command -v make 2>/dev/null || echo '<not found>')"
        printf 'sccache=%s\n' "$(command -v sccache 2>/dev/null || echo '<not found>')"
        printf 'cargo-nextest=%s\n' "$(command -v cargo-nextest 2>/dev/null || echo '<not found>')"
        if [[ -x "$DMRUN_ROOT/scripts/fast-linker.sh" ]]; then
            printf 'fast-linker=%s\n' "$("$DMRUN_ROOT/scripts/fast-linker.sh" --dmrun-print-linker)"
        fi
        exit 0
    elif [[ "$1" == "--export" ]]; then
        printf 'export DMRUN_ROOT=%q\n' "$DMRUN_ROOT"
        printf 'export DMRUN_CACHE_DIR=%q\n' "$DMRUN_CACHE_DIR"
        printf 'export CARGO_INCREMENTAL=%q\n' "$CARGO_INCREMENTAL"
        printf 'export PATH=%q\n' "$PATH"
        [[ -n "${DM:-}" ]] && printf 'export DM=%q\n' "$DM"
        [[ -n "${DD:-}" ]] && printf 'export DD=%q\n' "$DD"
        [[ -n "${RUST_G_LIB:-}" ]] && printf 'export RUST_G_LIB=%q\n' "$RUST_G_LIB"
        [[ -n "${RUSTC_WRAPPER:-}" ]] && printf 'export RUSTC_WRAPPER=%q\n' "$RUSTC_WRAPPER"
        exit 0
    fi
    exec "$@"
fi

unset -f _dmrun_dev_env_prepend_path _dmrun_dev_env_pick_latest _dmrun_dev_env_discover_nix _dmrun_dev_env_init
unset _dmrun_dev_env_sourced
