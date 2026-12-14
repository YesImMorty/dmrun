#!/usr/bin/env bash
# Build a cross-distro Debian/Ubuntu/Mint/Pop!_OS `.deb` package for DMRun Native Client.
#
# Works with `dpkg-deb` when installed, or falls back to pure POSIX `ar` + `tar` + `gzip`
# so `.deb` packages can be produced on any Linux host (including NixOS/Fedora/Arch) with
# zero Debian-specific tooling required.
#
# Usage:
#   tools/installers/linux/build-deb.sh \
#       --source <portable-dir> \
#       --out <output.deb> \
#       --version <ver> \
#       [--arch x86_64] \
#       [--icons-dir <hicolor-dir>] \
#       [--elf-mode fhs|universal|none]

set -euo pipefail

SCRIPT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=lib-elf.sh
source "$SCRIPT_DIR/lib-elf.sh"

SOURCE_DIR=""
OUT_DEB=""
VERSION="0.1.0"
ARCH=$(uname -m)
ICONS_DIR=""
ELF_MODE="fhs"
FORCE_AR=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --source)    SOURCE_DIR="$2"; shift 2 ;;
        --out)       OUT_DEB="$2"; shift 2 ;;
        --version)   VERSION="$2"; shift 2 ;;
        --arch)      ARCH="$2"; shift 2 ;;
        --icons-dir) ICONS_DIR="$2"; shift 2 ;;
        --elf-mode)  ELF_MODE="$2"; shift 2 ;;
        --force-ar)  FORCE_AR=1; shift ;;
        *) echo "error: unknown build-deb option: $1" >&2; exit 2 ;;
    esac
done

[[ -d "$SOURCE_DIR" ]] || { echo "error: --source directory not found: $SOURCE_DIR" >&2; exit 1; }
[[ -n "$OUT_DEB" ]]    || { echo "error: --out path is required" >&2; exit 1; }

case "$ARCH" in
    x86_64|amd64)  DEB_ARCH="amd64" ;;
    aarch64|arm64) DEB_ARCH="arm64" ;;
    *)             DEB_ARCH="$ARCH" ;;
esac

python3 "$SCRIPT_DIR/refresh-manifest.py" --check-source "$SOURCE_DIR"

WORK=$(mktemp -d)
trap 'rm -rf -- "$WORK"' EXIT

PKG_ROOT="$WORK/pkgroot"
OPT_DIR="$PKG_ROOT/opt/dmrun-client"
mkdir -p \
    "$PKG_ROOT/DEBIAN" \
    "$OPT_DIR/lib" \
    "$PKG_ROOT/usr/bin" \
    "$PKG_ROOT/usr/share/applications" \
    "$PKG_ROOT/usr/share/icons/hicolor" \
    "$PKG_ROOT/usr/share/metainfo" \
    "$PKG_ROOT/etc/profile.d"

# Populate /opt/dmrun-client payload (share/ is installed directly under /usr/share/).
# Preserves bin/dmrun, studio/dist/, and optional launcher-presets.json seamlessly.
cp -a -- "$SOURCE_DIR/." "$OPT_DIR/"
rm -rf -- "$OPT_DIR/share"
patch_elf_cross_distro "$OPT_DIR/bin/dmrun-client" "$ELF_MODE" "$ARCH"
if [[ -f "$OPT_DIR/bin/dmrun-webview-host" ]]; then
    patch_elf_cross_distro "$OPT_DIR/bin/dmrun-webview-host" "$ELF_MODE" "$ARCH"
fi
if [[ -f "$OPT_DIR/bin/dmrun" ]]; then
    patch_elf_cross_distro "$OPT_DIR/bin/dmrun" "$ELF_MODE" "$ARCH"
fi

install -m 0755 -- "$SCRIPT_DIR/launch-wrapper.sh" "$OPT_DIR/dmrun-client-launcher.sh"
install -m 0755 -- "$SCRIPT_DIR/integrate-linux.sh" "$OPT_DIR/lib/integrate-linux.sh"
install -m 0644 -- "$SCRIPT_DIR/io.dmrun.Client.appdata.xml" "$PKG_ROOT/usr/share/metainfo/io.dmrun.Client.appdata.xml"

# /usr/bin/dmrun-client relative symlink
ln -s ../../opt/dmrun-client/dmrun-client-launcher.sh "$PKG_ROOT/usr/bin/dmrun-client"

# /etc/profile.d/dmrun-client.sh
cat > "$PKG_ROOT/etc/profile.d/dmrun-client.sh" <<'EOF'
# DMRun Native Desktop Client environment setup
export DMRUN_CLIENT_HOME="/opt/dmrun-client"
EOF
chmod 0644 -- "$PKG_ROOT/etc/profile.d/dmrun-client.sh"

# Multi-size hicolor icons
if [[ -n "$ICONS_DIR" && -d "$ICONS_DIR" ]]; then
    cp -a -- "$ICONS_DIR/." "$PKG_ROOT/usr/share/icons/hicolor/"
elif [[ -f "$OPT_DIR/bin/assets/app-icon.png" ]]; then
    python3 "$SCRIPT_DIR/make-icons.py" "$OPT_DIR/bin/assets/app-icon.png" \
        "$PKG_ROOT/usr/share/icons/hicolor" --name dmrun-client --sizes 32,48,64,128,256 --include-original >/dev/null
fi

# System desktop entry supporting dmrun:// and dmruns://
cat > "$PKG_ROOT/usr/share/applications/dmrun-client.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Version=1.0
Name=DMRun Client
Name[zh_CN]=DMRun 客户端
GenericName=Space Station 13 Client
GenericName[zh_CN]=13 号空间站客户端
Comment=Cross-platform Vulkan / wgpu desktop client for DMRun & SS13
Comment[zh_CN]=DMRun / SS13 跨平台桌面客户端（支持 dmrun:// 与 dmruns:// 协议）
Exec=/usr/bin/dmrun-client %u
TryExec=/usr/bin/dmrun-client
Icon=dmrun-client
Terminal=false
Categories=Game;
Keywords=SS13;Space Station 13;BYOND;DMRun;
MimeType=x-scheme-handler/dmrun;x-scheme-handler/dmruns;
StartupNotify=true
StartupWMClass=dmrun-client
Actions=LaunchGI;

[Desktop Action LaunchGI]
Name=Launch with 2D Radiance Cascades GI
Name[zh_CN]=开启 2D 全局光照 (GI) 启动
Exec=/usr/bin/dmrun-client --gi
EOF
chmod 0644 -- "$PKG_ROOT/usr/share/applications/dmrun-client.desktop"

python3 "$SCRIPT_DIR/refresh-manifest.py" "$OPT_DIR"

# Compute Installed-Size in KiB.
INSTALLED_KB=$(du -sk --exclude=DEBIAN "$PKG_ROOT" | awk '{print $1}')

# DEBIAN/control
cat > "$PKG_ROOT/DEBIAN/control" <<EOF
Package: dmrun-client
Version: ${VERSION}
Section: games
Priority: optional
Architecture: ${DEB_ARCH}
Installed-Size: ${INSTALLED_KB}
Maintainer: DMRun Project <maintainers@dmrun.org>
Homepage: https://github.com/sernseek/dmrun
Depends: libgtk-3-0 | libgtk-3-0t64, libwebkit2gtk-4.1-0, libasound2 | libasound2t64, xdg-utils
Recommends: mesa-vulkan-drivers | vulkan-icd, hicolor-icon-theme
Description: Cross-platform desktop client for DMRun & Space Station 13
 DMRun Client provides hardware-accelerated 2D Vulkan/OpenGL rendering,
 optional 2D Radiance Cascades global illumination, unified WebView TGUI
 integration, spatial audio, local DMRun engine & Studio support, and
 OS-level dmrun:// & dmruns:// URI handlers.
EOF
chmod 0644 -- "$PKG_ROOT/DEBIAN/control"

# DEBIAN/conffiles
cat > "$PKG_ROOT/DEBIAN/conffiles" <<'EOF'
/etc/profile.d/dmrun-client.sh
EOF
chmod 0644 -- "$PKG_ROOT/DEBIAN/conffiles"

# DEBIAN/postinst
cat > "$PKG_ROOT/DEBIAN/postinst" <<'EOF'
#!/bin/sh
set -e

case "$1" in
    configure)
        if command -v update-desktop-database >/dev/null 2>&1; then
            update-desktop-database -q /usr/share/applications || true
        fi
        if command -v gtk-update-icon-cache >/dev/null 2>&1 && [ -d /usr/share/icons/hicolor ]; then
            gtk-update-icon-cache -q -f -t /usr/share/icons/hicolor || true
        fi
        # Register dmrun:// and dmruns:// system-wide defaults in /etc/xdg/mimeapps.list.
        if [ -x /opt/dmrun-client/lib/integrate-linux.sh ]; then
            mkdir -p /etc/xdg
            MIME_FILE="/etc/xdg/mimeapps.list"
            if [ ! -f "$MIME_FILE" ]; then
                printf '[Default Applications]\nx-scheme-handler/dmrun=dmrun-client.desktop\nx-scheme-handler/dmruns=dmrun-client.desktop\n' > "$MIME_FILE"
            elif ! grep -q '^x-scheme-handler/dmrun=' "$MIME_FILE" 2>/dev/null; then
                if grep -q '^\[Default Applications\]' "$MIME_FILE" 2>/dev/null; then
                    awk '/^\[Default Applications\]/{print; print "x-scheme-handler/dmrun=dmrun-client.desktop"; print "x-scheme-handler/dmruns=dmrun-client.desktop"; next}1' "$MIME_FILE" > "${MIME_FILE}.tmp" && mv -f "${MIME_FILE}.tmp" "$MIME_FILE"
                else
                    printf '\n[Default Applications]\nx-scheme-handler/dmrun=dmrun-client.desktop\nx-scheme-handler/dmruns=dmrun-client.desktop\n' >> "$MIME_FILE"
                fi
            fi
        fi
        ;;
esac
exit 0
EOF
chmod 0755 -- "$PKG_ROOT/DEBIAN/postinst"

# DEBIAN/postrm
cat > "$PKG_ROOT/DEBIAN/postrm" <<'EOF'
#!/bin/sh
set -e

case "$1" in
    remove|purge)
        MIME_FILE="/etc/xdg/mimeapps.list"
        if [ -f "$MIME_FILE" ]; then
            grep -v -E '^x-scheme-handler/dmruns?=dmrun-client\.desktop$' "$MIME_FILE" > "${MIME_FILE}.tmp" || true
            mv -f "${MIME_FILE}.tmp" "$MIME_FILE"
        fi
        if command -v update-desktop-database >/dev/null 2>&1; then
            update-desktop-database -q /usr/share/applications || true
        fi
        if command -v gtk-update-icon-cache >/dev/null 2>&1 && [ -d /usr/share/icons/hicolor ]; then
            gtk-update-icon-cache -q -f -t /usr/share/icons/hicolor || true
        fi
        ;;
esac
exit 0
EOF
chmod 0755 -- "$PKG_ROOT/DEBIAN/postrm"

# DEBIAN/md5sums
if command -v md5sum >/dev/null 2>&1; then
    (
        cd -- "$PKG_ROOT"
        LC_ALL=C find . -path './DEBIAN' -prune -o -type f -printf '%P\0' \
            | LC_ALL=C sort -z \
            | xargs -0 -r md5sum -- \
            > "$PKG_ROOT/DEBIAN/md5sums"
    )
    chmod 0644 -- "$PKG_ROOT/DEBIAN/md5sums"
fi

mkdir -p -- "$(dirname -- "$OUT_DEB")"
TMP_DEB=$(mktemp -- "$(dirname -- "$OUT_DEB")/.dmrun-deb.XXXXXXXX")

DPKG_DEB=""
if (( ! FORCE_AR )); then
    DPKG_DEB=$(find_tool_or_nix dpkg-deb '/nix/store/*-dpkg-*/bin/dpkg-deb' || true)
fi
if [[ -n "$DPKG_DEB" ]]; then
    "$DPKG_DEB" --build --root-owner-group -Zgzip "$PKG_ROOT" "$TMP_DEB" >/dev/null
    BUILDER="dpkg-deb"
else
    # Pure POSIX ar + tar + gzip fallback (zero Debian dependencies).
    AR_DIR="$WORK/ar"
    mkdir -p "$AR_DIR"
    printf '2.0\n' > "$AR_DIR/debian-binary"
    TAR_FLAGS=()
    if tar --version 2>/dev/null | grep -qi 'GNU tar'; then
        TAR_FLAGS+=(--sort=name --owner=0 --group=0 --numeric-owner)
    fi
    (cd -- "$PKG_ROOT/DEBIAN" && tar "${TAR_FLAGS[@]}" -czf "$AR_DIR/control.tar.gz" .)
    (
        cd -- "$PKG_ROOT"
        tar "${TAR_FLAGS[@]}" --exclude='./DEBIAN' -czf "$AR_DIR/data.tar.gz" .
    )
    rm -f -- "$TMP_DEB"
    (cd -- "$AR_DIR" && ar rcs "$TMP_DEB" debian-binary control.tar.gz data.tar.gz)
    BUILDER="ar+tar"
fi

chmod 0644 -- "$TMP_DEB"
mv -f -- "$TMP_DEB" "$OUT_DEB"

HAS_ENGINE=0
[[ -x "$OPT_DIR/bin/dmrun" ]] && HAS_ENGINE=1
HAS_STUDIO=0
[[ -f "$OPT_DIR/studio/dist/index.html" ]] && HAS_STUDIO=1
HAS_PRESETS=0
[[ -f "$OPT_DIR/launcher-presets.json" ]] && HAS_PRESETS=1

DEB_BYTES=$(stat -c %s -- "$OUT_DEB")
echo "[build-deb] built $OUT_DEB (${DEB_BYTES} bytes, arch=${DEB_ARCH}, engine=${HAS_ENGINE}, studio=${HAS_STUDIO}, presets=${HAS_PRESETS}, builder=${BUILDER})"
