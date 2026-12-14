#!/usr/bin/env bash
# Build DMRunClient.AppDir and (when appimagetool or mksquashfs+runtime is available)
# pack DMRun-Client-<arch>.AppImage.
#
# Usage:
#   tools/installers/linux/build-appimage.sh \
#       --source <portable-dir> \
#       --out-dir <dist/installers> \
#       --version <ver> \
#       [--arch x86_64] \
#       [--icons-dir <hicolor-dir>] \
#       [--elf-mode fhs|universal|none] \
#       [--runtime <type2-runtime-file>]

set -euo pipefail

SCRIPT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=lib-elf.sh
source "$SCRIPT_DIR/lib-elf.sh"

SOURCE_DIR=""
OUT_DIR=""
VERSION="0.1.0"
ARCH=$(uname -m)
ICONS_DIR=""
ELF_MODE="fhs"
RUNTIME_FILE="${APPIMAGE_RUNTIME_FILE:-}"

while [[ $# -gt 0 ]]; do
    case "$1" in
        --source)    SOURCE_DIR="$2"; shift 2 ;;
        --out-dir)   OUT_DIR="$2"; shift 2 ;;
        --version)   VERSION="$2"; shift 2 ;;
        --arch)      ARCH="$2"; shift 2 ;;
        --icons-dir) ICONS_DIR="$2"; shift 2 ;;
        --elf-mode)  ELF_MODE="$2"; shift 2 ;;
        --runtime)   RUNTIME_FILE="$2"; shift 2 ;;
        *) echo "error: unknown build-appimage option: $1" >&2; exit 2 ;;
    esac
done

[[ -d "$SOURCE_DIR" ]] || { echo "error: --source directory not found: $SOURCE_DIR" >&2; exit 1; }
[[ -n "$OUT_DIR" ]]    || { echo "error: --out-dir is required" >&2; exit 1; }

mkdir -p -- "$OUT_DIR"
python3 "$SCRIPT_DIR/refresh-manifest.py" --check-source "$SOURCE_DIR"

WORK=$(mktemp -d)
trap 'rm -rf -- "$WORK"' EXIT

APPDIR="$WORK/DMRunClient.AppDir"
CLIENT_HOME="$APPDIR/usr/lib/dmrun-client"
mkdir -p \
    "$CLIENT_HOME/lib" \
    "$APPDIR/usr/bin" \
    "$APPDIR/usr/share/applications" \
    "$APPDIR/usr/share/icons/hicolor" \
    "$APPDIR/usr/share/metainfo"

cp -a -- "$SOURCE_DIR/." "$CLIENT_HOME/"
patch_elf_cross_distro "$CLIENT_HOME/bin/dmrun-client" "$ELF_MODE" "$ARCH"
if [[ -f "$CLIENT_HOME/bin/dmrun-webview-host" ]]; then
    patch_elf_cross_distro "$CLIENT_HOME/bin/dmrun-webview-host" "$ELF_MODE" "$ARCH"
fi

install -m 0755 -- "$SCRIPT_DIR/launch-wrapper.sh" "$CLIENT_HOME/dmrun-client-launcher.sh"
install -m 0755 -- "$SCRIPT_DIR/integrate-linux.sh" "$CLIENT_HOME/lib/integrate-linux.sh"
install -m 0755 -- "$SCRIPT_DIR/make-icons.py" "$CLIENT_HOME/lib/make-icons.py"
install -m 0755 -- "$SCRIPT_DIR/AppRun" "$APPDIR/AppRun"
install -m 0644 -- "$SCRIPT_DIR/io.dmrun.Client.appdata.xml" "$APPDIR/usr/share/metainfo/io.dmrun.Client.appdata.xml"

ln -s ../lib/dmrun-client/dmrun-client-launcher.sh "$APPDIR/usr/bin/dmrun-client"

# Multi-size hicolor icons + AppDir root icon (.DirIcon & dmrun-client.png)
if [[ -n "$ICONS_DIR" && -d "$ICONS_DIR" ]]; then
    cp -a -- "$ICONS_DIR/." "$APPDIR/usr/share/icons/hicolor/"
elif [[ -f "$CLIENT_HOME/bin/assets/app-icon.png" ]]; then
    python3 "$SCRIPT_DIR/make-icons.py" "$CLIENT_HOME/bin/assets/app-icon.png" \
        "$APPDIR/usr/share/icons/hicolor" --name dmrun-client --sizes 32,48,64,128,256 --include-original >/dev/null
fi

if [[ -f "$APPDIR/usr/share/icons/hicolor/256x256/apps/dmrun-client.png" ]]; then
    install -m 0644 -- "$APPDIR/usr/share/icons/hicolor/256x256/apps/dmrun-client.png" "$APPDIR/dmrun-client.png"
else
    install -m 0644 -- "$CLIENT_HOME/bin/assets/app-icon.png" "$APPDIR/dmrun-client.png"
fi
ln -s dmrun-client.png "$APPDIR/.DirIcon"

# AppImage desktop entry (AppImage spec requires .desktop at AppDir root as well as usr/share/applications/)
cat > "$APPDIR/dmrun-client.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Version=1.0
Name=DMRun Native Client
Name[zh_CN]=DMRun 原生客户端
GenericName=Space Station 13 Client
GenericName[zh_CN]=13 号空间站原生客户端
Comment=Cross-platform Vulkan / wgpu native desktop client for DMRun & SS13
Comment[zh_CN]=DMRun / SS13 跨平台原生桌面客户端（支持 dmrun:// 协议）
Exec=dmrun-client %u
Icon=dmrun-client
Terminal=false
Categories=Game;
Keywords=SS13;Space Station 13;BYOND;DMRun;
MimeType=x-scheme-handler/dmrun;x-scheme-handler/dmruns;
StartupNotify=true
StartupWMClass=dmrun-client
X-AppImage-Version=@VERSION@
EOF
sed -i "s|@VERSION@|${VERSION}|g" "$APPDIR/dmrun-client.desktop"
chmod 0644 -- "$APPDIR/dmrun-client.desktop"
cp -f -- "$APPDIR/dmrun-client.desktop" "$APPDIR/usr/share/applications/dmrun-client.desktop"

python3 "$SCRIPT_DIR/refresh-manifest.py" "$CLIENT_HOME"

# Publish atomic DMRunClient.AppDir in OUT_DIR so users/CI can always run or pack it.
FINAL_APPDIR="$OUT_DIR/DMRunClient.AppDir"
TMP_APPDIR=$(mktemp -d -- "$OUT_DIR/.DMRunClient.AppDir.XXXXXXXX")
cp -a -- "$APPDIR/." "$TMP_APPDIR/"
rm -rf -- "$FINAL_APPDIR"
mv -- "$TMP_APPDIR" "$FINAL_APPDIR"

OUT_APPIMAGE="$OUT_DIR/DMRun-Client-${ARCH}.AppImage"
APPIMAGETOOL="${APPIMAGETOOL:-$(command -v appimagetool 2>/dev/null || true)}"

if [[ -n "$APPIMAGETOOL" && -x "$APPIMAGETOOL" ]]; then
    TMP_IMG=$(mktemp -- "$OUT_DIR/.dmrun-appimage.XXXXXXXX")
    rm -f -- "$TMP_IMG"
    ARCH="$ARCH" "$APPIMAGETOOL" --no-appstream "$FINAL_APPDIR" "$TMP_IMG" >/dev/null
    chmod 0755 -- "$TMP_IMG"
    mv -f -- "$TMP_IMG" "$OUT_APPIMAGE"
    IMG_BYTES=$(stat -c %s -- "$OUT_APPIMAGE")
    echo "[build-appimage] built $OUT_APPIMAGE (${IMG_BYTES} bytes, tool=appimagetool) + $FINAL_APPDIR"
elif [[ -n "$RUNTIME_FILE" && -f "$RUNTIME_FILE" ]]; then
    MKSQUASHFS=$(find_tool_or_nix mksquashfs '/nix/store/*-squashfs-tools-*/bin/mksquashfs' || true)
    if [[ -z "$MKSQUASHFS" ]]; then
        echo "[build-appimage] staged $FINAL_APPDIR (mksquashfs not found to combine with runtime)"
        exit 0
    fi
    SQFS="$WORK/app.squashfs"
    "$MKSQUASHFS" "$FINAL_APPDIR" "$SQFS" -root-owned -noappend -comp gzip >/dev/null
    TMP_IMG=$(mktemp -- "$OUT_DIR/.dmrun-appimage.XXXXXXXX")
    cat "$RUNTIME_FILE" "$SQFS" > "$TMP_IMG"
    chmod 0755 -- "$TMP_IMG"
    mv -f -- "$TMP_IMG" "$OUT_APPIMAGE"
    IMG_BYTES=$(stat -c %s -- "$OUT_APPIMAGE")
    echo "[build-appimage] built $OUT_APPIMAGE (${IMG_BYTES} bytes, tool=mksquashfs+runtime) + $FINAL_APPDIR"
else
    echo "[build-appimage] staged complete $FINAL_APPDIR (appimagetool not installed on host; pack with: ARCH=${ARCH} appimagetool '${FINAL_APPDIR}' '${OUT_APPIMAGE}')"
fi
