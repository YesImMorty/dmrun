#!/usr/bin/env bash
# Build the Universal Cross-Distro Self-Extracting Linux One-Click Installer (.run).
#
# Usage:
#   tools/installers/linux/build-run.sh \
#       --source <portable-dir> \
#       --out <output.run> \
#       --version <ver> \
#       [--arch x86_64] \
#       [--icons-dir <hicolor-dir>] \
#       [--elf-mode universal|fhs|none]

set -euo pipefail

SCRIPT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=lib-elf.sh
source "$SCRIPT_DIR/lib-elf.sh"

SOURCE_DIR=""
OUT_RUN=""
VERSION="0.1.0"
ARCH=$(uname -m)
ICONS_DIR=""
ELF_MODE="universal"

while [[ $# -gt 0 ]]; do
    case "$1" in
        --source)    SOURCE_DIR="$2"; shift 2 ;;
        --out)       OUT_RUN="$2"; shift 2 ;;
        --version)   VERSION="$2"; shift 2 ;;
        --arch)      ARCH="$2"; shift 2 ;;
        --icons-dir) ICONS_DIR="$2"; shift 2 ;;
        --elf-mode)  ELF_MODE="$2"; shift 2 ;;
        *) echo "error: unknown build-run option: $1" >&2; exit 2 ;;
    esac
done

[[ -d "$SOURCE_DIR" ]] || { echo "error: --source directory not found: $SOURCE_DIR" >&2; exit 1; }
[[ -n "$OUT_RUN" ]]    || { echo "error: --out path is required" >&2; exit 1; }

python3 "$SCRIPT_DIR/refresh-manifest.py" --check-source "$SOURCE_DIR"

WORK=$(mktemp -d)
trap 'rm -rf -- "$WORK"' EXIT

STAGE="$WORK/payload"
mkdir -p "$STAGE/lib" "$STAGE/share/icons/hicolor" "$STAGE/share/metainfo"

# Copy portable bundle payload cleanly.
cp -a -- "$SOURCE_DIR/." "$STAGE/"

# Normalize ELF interpreter & RUNPATH for cross-distro + NixOS compatibility.
patch_elf_cross_distro "$STAGE/bin/dmrun-client" "$ELF_MODE" "$ARCH"
if [[ -f "$STAGE/bin/dmrun-webview-host" ]]; then
    patch_elf_cross_distro "$STAGE/bin/dmrun-webview-host" "$ELF_MODE" "$ARCH"
fi
if [[ -f "$STAGE/bin/dmrun" ]]; then
    patch_elf_cross_distro "$STAGE/bin/dmrun" "$ELF_MODE" "$ARCH"
fi

# Bundle cross-distro wrapper, integration library, icon helper, and AppStream metadata.
install -m 0755 -- "$SCRIPT_DIR/launch-wrapper.sh" "$STAGE/dmrun-client-launcher.sh"
install -m 0755 -- "$SCRIPT_DIR/integrate-linux.sh" "$STAGE/lib/integrate-linux.sh"
install -m 0755 -- "$SCRIPT_DIR/make-icons.py" "$STAGE/lib/make-icons.py"
install -m 0644 -- "$SCRIPT_DIR/io.dmrun.Client.appdata.xml" "$STAGE/share/metainfo/io.dmrun.Client.appdata.xml"

# Populate multi-size hicolor icons (32/48/64/128/256 + 1024).
if [[ -n "$ICONS_DIR" && -d "$ICONS_DIR" ]]; then
    cp -a -- "$ICONS_DIR/." "$STAGE/share/icons/hicolor/"
elif [[ -f "$STAGE/bin/assets/app-icon.png" ]]; then
    python3 "$SCRIPT_DIR/make-icons.py" "$STAGE/bin/assets/app-icon.png" \
        "$STAGE/share/icons/hicolor" --name dmrun-client --sizes 32,48,64,128,256 --include-original >/dev/null
fi

python3 "$SCRIPT_DIR/refresh-manifest.py" "$STAGE"

# Pack deterministic gzip payload.
PAYLOAD_TAR="$WORK/payload.tar.gz"
TAR_FLAGS=()
if tar --version 2>/dev/null | grep -qi 'GNU tar'; then
    TAR_FLAGS+=(--sort=name --owner=0 --group=0 --numeric-owner)
fi
tar -C "$STAGE" "${TAR_FLAGS[@]}" -czf "$PAYLOAD_TAR" .

PAYLOAD_BYTES=$(stat -c %s -- "$PAYLOAD_TAR")
PAYLOAD_SHA256=$(sha256sum -- "$PAYLOAD_TAR" | awk '{print $1}')

# Render header stub with exact payload metadata.
HEADER="$WORK/header.sh"
sed \
    -e "s|@DMRUN_VERSION@|${VERSION}|g" \
    -e "s|@DMRUN_ARCH@|${ARCH}|g" \
    -e "s|@DMRUN_PAYLOAD_SHA256@|${PAYLOAD_SHA256}|g" \
    -e "s|@DMRUN_PAYLOAD_BYTES@|${PAYLOAD_BYTES}|g" \
    "$SCRIPT_DIR/installer-stub.sh" > "$HEADER"

# Ensure header ends with a trailing newline right after __DMRUN_ARCHIVE_BELOW__.
if [[ "$(tail -c 1 "$HEADER" | wc -l)" -eq 0 ]]; then
    printf '\n' >> "$HEADER"
fi

mkdir -p -- "$(dirname -- "$OUT_RUN")"
TMP_OUT=$(mktemp -- "$(dirname -- "$OUT_RUN")/.dmrun-run.XXXXXXXX")
cat "$HEADER" "$PAYLOAD_TAR" > "$TMP_OUT"
chmod 0755 -- "$TMP_OUT"
mv -f -- "$TMP_OUT" "$OUT_RUN"

HAS_ENGINE=0
[[ -x "$STAGE/bin/dmrun" ]] && HAS_ENGINE=1
HAS_STUDIO=0
[[ -f "$STAGE/studio/dist/index.html" ]] && HAS_STUDIO=1
HAS_PRESETS=0
[[ -f "$STAGE/launcher-presets.json" ]] && HAS_PRESETS=1

TOTAL_BYTES=$(stat -c %s -- "$OUT_RUN")
echo "[build-run] built $OUT_RUN (${TOTAL_BYTES} bytes, payload=${PAYLOAD_BYTES} bytes, engine=${HAS_ENGINE}, studio=${HAS_STUDIO}, presets=${HAS_PRESETS}, sha256=${PAYLOAD_SHA256})"
