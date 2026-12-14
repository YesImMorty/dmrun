#!/usr/bin/env bash
# Sourced by run-dmrun-client.sh for NixOS installs. BIN is the final
# executable and loader is an optional command prefix owned by the launcher.
dmrun_nix_runtime() {
    local -a _nix_extra=()
    local _joined _web _name _arrow _path _rest _needed
    _add_nix_lib_dir() {
        local d="$1" e
        [[ -d "$d" ]] || return 0
        case ":${LD_LIBRARY_PATH:-}:" in
            *":$d:"*) return 0 ;;
        esac
        for e in "${_nix_extra[@]+"${_nix_extra[@]}"}"; do
            [[ "$e" == "$d" ]] && return 0
        done
        _nix_extra+=("$d")
    }
    _is_elf64() {
        local f="$1"
        [[ -r "$f" ]] || return 1
        # ELF header byte 4 (0-indexed): 0x02 == ELFCLASS64
        [[ "$(od -An -tx1 -j4 -N1 -- "$f" 2>/dev/null | tr -d ' \n')" == "02" ]]
    }
    _find_nix_elf64_dir() {
        local pattern="$1" f best=""
        for f in $pattern; do
            if _is_elf64 "$f"; then
                best=$(dirname -- "$f")
            fi
        done
        if [[ -n "$best" ]]; then
            _add_nix_lib_dir "$best"
        fi
    }
    # nix-ld may provide the interpreter without the GUI dependencies. Prefer the
    # GTK, GLib and Cairo paths from one WebKit build over mixing store revisions.
    _needed=$(LC_ALL=C ldd "$BIN" 2>/dev/null || true)
    if [[ "$_needed" == *"not found"* || -z "$_needed" ]]; then
        _web=""
        for _path in /nix/store/*-webkitgtk-*/lib/libwebkit2gtk-4.1.so.0; do
            if _is_elf64 "$_path"; then _web="$_path"; fi
        done
        if [[ -n "$_web" ]]; then
            _add_nix_lib_dir "$(dirname -- "$_web")"
            while read -r _name _arrow _path _rest; do
                [[ "$_arrow" == '=>' && "$_path" == /nix/store/*/lib/* ]] || continue
                case "$_name" in
                    libgtk-3.*|libgdk-3.*|libglib-2.0.*|libgio-2.0.*|libgobject-2.0.*|libcairo.*|libsoup-3.0.*|libgcc_s.*)
                        _add_nix_lib_dir "$(dirname -- "$_path")" ;;
                esac
            done < <(LC_ALL=C ldd "$_web" 2>/dev/null || true)
        fi
        _find_nix_elf64_dir '/nix/store/*-alsa-lib-*/lib/libasound.so.2'
        if [[ -z "$_web" ]] || ! command -v ldd >/dev/null; then
            _find_nix_elf64_dir '/nix/store/*-gtk+3-*/lib/libgtk-3.so.0'
            _find_nix_elf64_dir '/nix/store/*-glib-*/lib/libglib-2.0.so.0'
            _find_nix_elf64_dir '/nix/store/*-cairo-*/lib/libcairo.so.2'
            _find_nix_elf64_dir '/nix/store/*-gcc-*-lib/lib/libgcc_s.so.1'
        fi
    fi

    _find_nix_elf64_dir '/nix/store/*-vulkan-loader-*/lib/libvulkan.so.1'
    _find_nix_elf64_dir '/nix/store/*-libglvnd-*/lib/libEGL.so.1'
    _find_nix_elf64_dir '/nix/store/*-libglvnd-*/lib/libGL.so.1'
    _add_nix_lib_dir "/run/opengl-driver/lib"
    _find_nix_elf64_dir '/nix/store/*-wayland-*/lib/libwayland-client.so.0'
    _find_nix_elf64_dir '/nix/store/*-libxkbcommon-*/lib/libxkbcommon.so.0'
    _find_nix_elf64_dir '/nix/store/*-libx11-*/lib/libX11.so.6'
    _find_nix_elf64_dir '/nix/store/*-libX11-*/lib/libX11.so.6'
    _find_nix_elf64_dir '/nix/store/*-libxcursor-*/lib/libXcursor.so.1'
    _find_nix_elf64_dir '/nix/store/*-libXcursor-*/lib/libXcursor.so.1'
    _find_nix_elf64_dir '/nix/store/*-libxi-*/lib/libXi.so.6'
    _find_nix_elf64_dir '/nix/store/*-libXi-*/lib/libXi.so.6'
    _find_nix_elf64_dir '/nix/store/*-libxrandr-*/lib/libXrandr.so.2'
    _find_nix_elf64_dir '/nix/store/*-libXrandr-*/lib/libXrandr.so.2'
    if (( ${#_nix_extra[@]} > 0 )); then
        _joined=$(IFS=:; echo "${_nix_extra[*]}")
        export LD_LIBRARY_PATH="${LD_LIBRARY_PATH:+$LD_LIBRARY_PATH:}${_joined}"
    fi
    if [[ ! -e /lib64/ld-linux-x86-64.so.2 && "$(uname -m)" == x86_64 ]]; then
        # Use the loader of the host shell instead of an arbitrary store glibc.
        while read -r _path _rest; do
            if [[ "$_path" == /nix/store/*/ld-linux-x86-64.so.2 && -x "$_path" ]]; then
                loader=("$_path")
                break
            fi
        done < <(LC_ALL=C ldd "$BASH" 2>/dev/null || true)
        if (( ${#loader[@]} == 0 )); then
            for _path in /nix/store/*-glibc-*/lib/ld-linux-x86-64.so.2; do
                if _is_elf64 "$_path"; then loader=("$_path"); break; fi
            done
        fi
    fi
}

dmrun_nix_runtime
