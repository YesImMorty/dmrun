#!/usr/bin/env bash
# Generate ready-to-use Arch Linux PKGBUILD + dmrun-client.install + matching source tarball.
#
# Usage:
#   tools/installers/linux/build-arch.sh \
#       --tarball <dmrun-client-linux-x86_64.tar.gz> \
#       --out-dir <dist/installers/arch> \
#       --version <ver> \
#       [--arch x86_64]

set -euo pipefail

SCRIPT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)

TARBALL=""
OUT_DIR=""
VERSION="0.1.0"
ARCH=$(uname -m)

while [[ $# -gt 0 ]]; do
    case "$1" in
        --tarball) TARBALL="$2"; shift 2 ;;
        --out-dir) OUT_DIR="$2"; shift 2 ;;
        --version) VERSION="$2"; shift 2 ;;
        --arch)    ARCH="$2"; shift 2 ;;
        *) echo "error: unknown build-arch option: $1" >&2; exit 2 ;;
    esac
done

[[ -n "$OUT_DIR" ]] || { echo "error: --out-dir is required" >&2; exit 1; }

PKGVER="${VERSION//-/_}"
TARBALL_SHA256="SKIP"
if [[ -n "$TARBALL" && -f "$TARBALL" ]]; then
    TARBALL_SHA256=$(sha256sum -- "$TARBALL" | awk '{print $1}')
fi

mkdir -p -- "$OUT_DIR"
sed \
    -e "s|@PKGVER@|${PKGVER}|g" \
    -e "s|@ARCH@|${ARCH}|g" \
    -e "s|@TARBALL_SHA256@|${TARBALL_SHA256}|g" \
    "$SCRIPT_DIR/arch/PKGBUILD.in" > "$OUT_DIR/PKGBUILD"
chmod 0644 -- "$OUT_DIR/PKGBUILD"

install -m 0644 -- "$SCRIPT_DIR/arch/dmrun-client.install" "$OUT_DIR/dmrun-client.install"

# Symlink (or copy) the source tarball next to PKGBUILD when present in parent dir so `makepkg -si` works directly.
if [[ -n "$TARBALL" && -f "$TARBALL" ]]; then
    TAR_BASE="dmrun-client-linux-${ARCH}.tar.gz"
    if [[ "$(dirname -- "$(realpath -- "$TARBALL")")" == "$(dirname -- "$(realpath -- "$OUT_DIR")")" ]]; then
        ln -sfn "../${TAR_BASE}" "$OUT_DIR/${TAR_BASE}"
    fi
fi

echo "[build-arch] generated $OUT_DIR/PKGBUILD + $OUT_DIR/dmrun-client.install (pkgver=${PKGVER}, sha256=${TARBALL_SHA256})"
