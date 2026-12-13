#!/usr/bin/env bash
# Shared ELF normalization and cross-distro runtime helper library for DMRun Linux packagers.
#
# Why this exists:
# - Binaries built on NixOS embed `/nix/store/<hash>-glibc-.../lib/ld-linux-x86-64.so.2` as
#   their ELF PT_INTERP and `/nix/store/...` directories in DT_RUNPATH.
# - Standard FHS distros (Ubuntu/Debian/Fedora/Arch/openSUSE) expect `/lib64/ld-linux-x86-64.so.2`
#   and system library directories (never bundling host libc/libvulkan/libGL).
# - Keeping glibc out of DT_RUNPATH while setting PT_INTERP to the standard FHS dynamic linker
#   makes binaries portable across FHS distros AND NixOS (via nix-ld or launcher ld.so fallback).

find_patchelf() {
    if command -v patchelf >/dev/null 2>&1; then
        command -v patchelf
        return 0
    fi
    local cand
    for cand in /nix/store/*-patchelf-*/bin/patchelf; do
        if [[ -x "$cand" ]]; then
            printf '%s\n' "$cand"
            return 0
        fi
    done
    return 1
}

find_tool_or_nix() {
    local tool="$1"
    local nix_glob="${2:-}"
    if command -v "$tool" >/dev/null 2>&1; then
        command -v "$tool"
        return 0
    fi
    if [[ -n "$nix_glob" ]]; then
        local best="" cand
        for cand in $nix_glob; do
            if [[ -x "$cand" ]]; then
                best="$cand"
            fi
        done
        if [[ -n "$best" ]]; then
            printf '%s\n' "$best"
            return 0
        fi
    fi
    return 1
}

standard_interp_for_arch() {
    local arch="${1:-$(uname -m)}"
    case "$arch" in
        x86_64|amd64)   printf '/lib64/ld-linux-x86-64.so.2\n' ;;
        aarch64|arm64)  printf '/lib/ld-linux-aarch64.so.1\n' ;;
        *)              printf '/lib64/ld-linux-x86-64.so.2\n' ;;
    esac
}

# patch_elf_cross_distro <elf_path> <mode: fhs|universal|none> [arch]
#   fhs       : Set PT_INTERP to standard FHS loader, set RUNPATH to '$ORIGIN/../lib:$ORIGIN'
#               (strips all /nix/store paths; ideal for .deb / .rpm / AppImage).
#   universal : Set PT_INTERP to standard FHS loader, prepend '$ORIGIN/../lib:$ORIGIN' and
#               strip *-glibc-* entries while retaining non-glibc /nix/store paths so a
#               NixOS-built .run works both on FHS distros and on NixOS seamlessly.
#   none      : Do not modify the binary.
patch_elf_cross_distro() {
    local bin="$1"
    local mode="${2:-fhs}"
    local arch="${3:-$(uname -m)}"

    [[ "$mode" == "none" ]] && return 0
    [[ -f "$bin" && "$(head -c 4 -- "$bin")" == $'\x7fELF' ]] || return 0

    local patchelf_bin=""
    if ! patchelf_bin=$(find_patchelf); then
        echo "[lib-elf] warning: patchelf not found; leaving ELF headers of $(basename -- "$bin") unchanged" >&2
        return 0
    fi

    local target_interp
    target_interp=$(standard_interp_for_arch "$arch")

    local cur_interp=""
    cur_interp=$("$patchelf_bin" --print-interpreter "$bin" 2>/dev/null || true)
    if [[ -n "$cur_interp" && "$cur_interp" != "$target_interp" ]]; then
        "$patchelf_bin" --set-interpreter "$target_interp" "$bin"
    fi

    local cur_rpath=""
    cur_rpath=$("$patchelf_bin" --print-rpath "$bin" 2>/dev/null || true)

    local base_rpath='$ORIGIN/../lib:$ORIGIN'
    if [[ "$mode" == "fhs" ]]; then
        "$patchelf_bin" --set-rpath "$base_rpath" "$bin"
    elif [[ "$mode" == "universal" ]]; then
        local kept=() entry
        IFS=':' read -r -a entries <<< "$cur_rpath"
        for entry in "${entries[@]+"${entries[@]}"}"; do
            [[ -z "$entry" ]] && continue
            [[ "$entry" == '$ORIGIN' || "$entry" == '$ORIGIN/../lib' ]] && continue
            # NEVER keep a NixOS glibc directory in RUNPATH once PT_INTERP is standard FHS:
            # mixing host ld.so with a mismatched NixOS libc.so.6 causes GLIBC_PRIVATE errors.
            case "$entry" in
                */nix/store/*-glibc-*|/nix/store/*-glibc-*) continue ;;
            esac
            kept+=("$entry")
        done
        local final_rpath="$base_rpath"
        if (( ${#kept[@]} > 0 )); then
            local joined
            joined=$(IFS=:; echo "${kept[*]}")
            final_rpath="${base_rpath}:${joined}"
        fi
        "$patchelf_bin" --set-rpath "$final_rpath" "$bin"
    fi
}

# Inspect an ELF's DT_NEEDED entries and emit logical feature tags (webkit, gtk3, alsa).
inspect_elf_needed_tags() {
    local bin="$1"
    [[ -f "$bin" ]] || return 0
    local needed=""
    if command -v readelf >/dev/null 2>&1; then
        needed=$(readelf -d "$bin" 2>/dev/null | awk '/\(NEEDED\)/{print $NF}')
    elif command -v ldd >/dev/null 2>&1; then
        needed=$(ldd "$bin" 2>/dev/null | awk '{print $1}')
    fi
    grep -q 'libwebkit2gtk-4\.1' <<< "$needed" && echo "webkit"
    grep -q 'libgtk-3'           <<< "$needed" && echo "gtk3"
    grep -q 'libasound'          <<< "$needed" && echo "alsa"
    return 0
}
