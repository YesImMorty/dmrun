#!/usr/bin/env bash
# Cross-distro wrapper for DMRun Native Desktop Client (Linux).
#
# Resolves symlinks (so ~/.local/bin/dmrun-client or /usr/bin/dmrun-client always
# finds its install directory), exports DMRUN_CLIENT_HOME, delegates GPU/NixOS
# environment setup to run-dmrun-client.sh, provides a NixOS ld.so fallback when
# nix-ld is absent, and prints exact distro install commands on missing shared libs.

set -euo pipefail

resolve_self_dir() {
    local src="${BASH_SOURCE[0]}"
    while [[ -L "$src" ]]; do
        local dir target
        dir=$(cd -P -- "$(dirname -- "$src")" && pwd)
        target=$(readlink -- "$src")
        [[ "$target" == /* ]] && src="$target" || src="$dir/$target"
    done
    cd -P -- "$(dirname -- "$src")" && pwd
}

SCRIPT_DIR=$(resolve_self_dir)
export DMRUN_CLIENT_HOME="${DMRUN_CLIENT_HOME:-$SCRIPT_DIR}"
if [[ -z "${DMRUN_BIN:-}" && -x "$SCRIPT_DIR/bin/dmrun" ]]; then
    export DMRUN_BIN="$SCRIPT_DIR/bin/dmrun"
fi
if [[ -z "${DMRUN_STUDIO_WEB_DIR:-}" && -f "$SCRIPT_DIR/studio/dist/index.html" ]]; then
    export DMRUN_STUDIO_WEB_DIR="$SCRIPT_DIR/studio/dist"
fi
if [[ -z "${DMRUN_LAUNCHER_PRESETS:-}" && -f "$SCRIPT_DIR/launcher-presets.json" ]]; then
    export DMRUN_LAUNCHER_PRESETS="$SCRIPT_DIR/launcher-presets.json"
fi

BIN="$SCRIPT_DIR/bin/dmrun-client"
RUN_SH="$SCRIPT_DIR/run-dmrun-client.sh"
INTEGRATE_SH="$SCRIPT_DIR/lib/integrate-linux.sh"

# Built-in helper flags handled by the wrapper.
if [[ "${1:-}" == "--check-deps" ]]; then
    if [[ -x "$INTEGRATE_SH" ]]; then
        exec "$INTEGRATE_SH" check-deps "$BIN"
    fi
    echo "error: integrate-linux.sh not found in $SCRIPT_DIR/lib/" >&2
    exit 1
fi

if [[ "${1:-}" == "--uninstall-client" ]]; then
    if [[ -x "$SCRIPT_DIR/uninstall.sh" ]]; then
        shift
        exec "$SCRIPT_DIR/uninstall.sh" "$@"
    fi
    echo "error: uninstall.sh not found in $SCRIPT_DIR" >&2
    exit 1
fi

# NixOS without nix-ld fallback: if the ELF interpreter (/lib64/ld-linux-x86-64.so.2)
# does not exist on the host, discover the host NixOS glibc dynamic loader and
# also ensure /run/opengl-driver/lib + required ELF64 store dirs are in LD_LIBRARY_PATH.
# New portable launchers handle NixOS themselves. Retain this fallback for
# older bundles and standalone clients that ship without the portable script.
if [[ ! -e /lib64/ld-linux-x86-64.so.2 && -d /nix/store &&
      ( ! -x "$RUN_SH" || ! -f "$SCRIPT_DIR/bin/nix-runtime.sh" ) ]]; then
    _find_nix_elf64() {
        local pat="$1" f best=""
        for f in $pat; do
            if [[ -r "$f" && "$(od -An -tx1 -j4 -N1 -- "$f" 2>/dev/null | tr -d ' \n')" == "02" ]]; then
                best="$f"
            fi
        done
        [[ -n "$best" ]] && printf '%s\n' "$best"
    }
    _nix_ld=$(_find_nix_elf64 '/nix/store/*-glibc-*/lib/ld-linux-x86-64.so.2' || true)
    if [[ -n "$_nix_ld" ]]; then
        _extra=()
        for _pat in \
            '/nix/store/*-vulkan-loader-*/lib/libvulkan.so.1' \
            '/nix/store/*-libglvnd-*/lib/libEGL.so.1' \
            '/nix/store/*-webkitgtk-*/lib/libwebkit2gtk-4.1.so.0' \
            '/nix/store/*-gtk+3-*/lib/libgtk-3.so.0' \
            '/nix/store/*-libsoup-3*/lib/libsoup-3.0.so.0' \
            '/nix/store/*-alsa-lib-*/lib/libasound.so.2' \
            '/nix/store/*-gcc-*-lib/lib/libgcc_s.so.1'
        do
            _hit=$(_find_nix_elf64 "$_pat" || true)
            [[ -n "$_hit" ]] && _extra+=("$(dirname -- "$_hit")")
        done
        [[ -d /run/opengl-driver/lib ]] && _extra+=("/run/opengl-driver/lib")
        if (( ${#_extra[@]} > 0 )); then
            _joined=$(IFS=:; echo "${_extra[*]}")
            export LD_LIBRARY_PATH="${_joined}${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
        fi
        exec "$_nix_ld" "$BIN" "$@"
    fi
fi

# Normal cross-distro launch via run-dmrun-client.sh (preserving all iGPU / NVIDIA / NixOS logic).
if [[ -x "$RUN_SH" ]]; then
    set +e
    "$RUN_SH" "$@"
    rc=$?
    set -e
else
    set +e
    "$BIN" "$@"
    rc=$?
    set -e
fi

# Exit code 127 from ld.so usually means a required system GUI/audio shared library is missing.
if (( rc == 127 )) && [[ -x "$INTEGRATE_SH" ]]; then
    diag=$("$INTEGRATE_SH" check-deps "$BIN" 2>&1 || true)
    if [[ -n "$diag" ]]; then
        printf '%s\n' "$diag" >&2
        if [[ ! -t 2 && -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]]; then
            _dlg_title="DMRun Client"
            _dlg_loc="${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}"
            if [[ "$_dlg_loc" == zh* || "$_dlg_loc" == ZH* ]]; then
                _dlg_title="DMRun 客户端"
            fi
            if command -v zenity >/dev/null 2>&1; then
                zenity --error --width=540 --title="$_dlg_title" --text="$diag" 2>/dev/null || true
            elif command -v kdialog >/dev/null 2>&1; then
                kdialog --error "$diag" --title "$_dlg_title" 2>/dev/null || true
            elif command -v yad >/dev/null 2>&1; then
                yad --error --width=540 --title="$_dlg_title" --text="$diag" 2>/dev/null || true
            fi
        fi
    fi
fi

exit "$rc"
