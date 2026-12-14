#!/usr/bin/env bash
# Build a cross-distro Fedora/RHEL/openSUSE `.rpm` package for DMRun Native Client.
#
# Usage:
#   tools/installers/linux/build-rpm.sh \
#       --source <portable-dir> \
#       --out <output.rpm> \
#       --version <ver> \
#       [--arch x86_64] \
#       [--icons-dir <hicolor-dir>] \
#       [--elf-mode fhs|universal|none]

set -euo pipefail

SCRIPT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=lib-elf.sh
source "$SCRIPT_DIR/lib-elf.sh"

SOURCE_DIR=""
OUT_RPM=""
VERSION="0.1.0"
ARCH=$(uname -m)
ICONS_DIR=""
ELF_MODE="fhs"

while [[ $# -gt 0 ]]; do
    case "$1" in
        --source)    SOURCE_DIR="$2"; shift 2 ;;
        --out)       OUT_RPM="$2"; shift 2 ;;
        --version)   VERSION="$2"; shift 2 ;;
        --arch)      ARCH="$2"; shift 2 ;;
        --icons-dir) ICONS_DIR="$2"; shift 2 ;;
        --elf-mode)  ELF_MODE="$2"; shift 2 ;;
        *) echo "error: unknown build-rpm option: $1" >&2; exit 2 ;;
    esac
done

[[ -d "$SOURCE_DIR" ]] || { echo "error: --source directory not found: $SOURCE_DIR" >&2; exit 1; }
[[ -n "$OUT_RPM" ]]    || { echo "error: --out path is required" >&2; exit 1; }

RPMBUILD=$(find_tool_or_nix rpmbuild '/nix/store/*-rpm-*/bin/rpmbuild' || true)
if [[ -z "$RPMBUILD" ]]; then
    echo "[build-rpm] skip: rpmbuild not found (install 'rpm-build' or run inside 'nix-shell -p rpm')" >&2
    exit 3
fi

python3 "$SCRIPT_DIR/refresh-manifest.py" --check-source "$SOURCE_DIR"

WORK=$(mktemp -d)
trap 'rm -rf -- "$WORK"' EXIT

STAGE="$WORK/stage"
OPT_DIR="$STAGE/opt/dmrun-client"
mkdir -p \
    "$OPT_DIR/lib" \
    "$STAGE/usr/bin" \
    "$STAGE/usr/share/applications" \
    "$STAGE/usr/share/icons/hicolor" \
    "$STAGE/usr/share/metainfo" \
    "$STAGE/etc/profile.d"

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
install -m 0644 -- "$SCRIPT_DIR/io.dmrun.Client.appdata.xml" "$STAGE/usr/share/metainfo/io.dmrun.Client.appdata.xml"

ln -s ../../opt/dmrun-client/dmrun-client-launcher.sh "$STAGE/usr/bin/dmrun-client"

cat > "$STAGE/etc/profile.d/dmrun-client.sh" <<'EOF'
# DMRun Native Desktop Client environment setup
export DMRUN_CLIENT_HOME="/opt/dmrun-client"
EOF
chmod 0644 -- "$STAGE/etc/profile.d/dmrun-client.sh"

if [[ -n "$ICONS_DIR" && -d "$ICONS_DIR" ]]; then
    cp -a -- "$ICONS_DIR/." "$STAGE/usr/share/icons/hicolor/"
elif [[ -f "$OPT_DIR/bin/assets/app-icon.png" ]]; then
    python3 "$SCRIPT_DIR/make-icons.py" "$OPT_DIR/bin/assets/app-icon.png" \
        "$STAGE/usr/share/icons/hicolor" --name dmrun-client --sizes 32,48,64,128,256 --include-original >/dev/null
fi

cat > "$STAGE/usr/share/applications/dmrun-client.desktop" <<'EOF'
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
chmod 0644 -- "$STAGE/usr/share/applications/dmrun-client.desktop"

python3 "$SCRIPT_DIR/refresh-manifest.py" "$OPT_DIR"

TOPDIR="$WORK/rpmbuild"
mkdir -p "$TOPDIR"/{BUILD,BUILDROOT,RPMS,SOURCES,SPECS,SRPMS}

# Sanitize version string for RPM (no hyphens).
RPM_VER="${VERSION//-/_}"

RPM_LOG="$WORK/rpmbuild.log"
if ! "$RPMBUILD" -bb \
    --target "$ARCH" \
    --define "_topdir $TOPDIR" \
    --define "_dbpath $WORK/rpmdb" \
    --define "_dmrun_version $RPM_VER" \
    --define "_dmrun_release 1" \
    --define "_dmrun_stage $STAGE" \
    --define "_binary_payload w6.gzdio" \
    "$SCRIPT_DIR/dmrun-client.spec" >"$RPM_LOG" 2>&1
then
    cat "$RPM_LOG" >&2
    exit 1
fi

BUILT_RPM=$(find "$TOPDIR/RPMS" -type f -name '*.rpm' | head -n 1)
if [[ -z "$BUILT_RPM" || ! -f "$BUILT_RPM" ]]; then
    echo "error: rpmbuild succeeded but produced no .rpm file under $TOPDIR/RPMS" >&2
    exit 1
fi

mkdir -p -- "$(dirname -- "$OUT_RPM")"
TMP_RPM=$(mktemp -- "$(dirname -- "$OUT_RPM")/.dmrun-rpm.XXXXXXXX")
cp -f -- "$BUILT_RPM" "$TMP_RPM"
chmod 0644 -- "$TMP_RPM"
mv -f -- "$TMP_RPM" "$OUT_RPM"

HAS_ENGINE=0
[[ -x "$OPT_DIR/bin/dmrun" ]] && HAS_ENGINE=1
HAS_STUDIO=0
[[ -f "$OPT_DIR/studio/dist/index.html" ]] && HAS_STUDIO=1
HAS_PRESETS=0
[[ -f "$OPT_DIR/launcher-presets.json" ]] && HAS_PRESETS=1

RPM_BYTES=$(stat -c %s -- "$OUT_RPM")
echo "[build-rpm] built $OUT_RPM (${RPM_BYTES} bytes, arch=${ARCH}, engine=${HAS_ENGINE}, studio=${HAS_STUDIO}, presets=${HAS_PRESETS}, tool=$(basename -- "$RPMBUILD"))"
