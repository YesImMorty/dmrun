#!/usr/bin/env bash
# Unified Cross-Distro Linux Installer & Package Builder for DMRun Native Client.
#
# Builds all cross-distro Linux packages from a staged portable client directory
# (`dist/client-linux/dmrun-client-linux-<arch>`):
#   - Universal one-click self-extracting installer (.run)
#   - Debian / Ubuntu / Mint / Pop!_OS package (.deb)
#   - Fedora / RHEL / Rocky / Alma / openSUSE package (.rpm)
#   - Universal AppImage / DMRunClient.AppDir (.AppImage / AppDir)
#   - Arch Linux PKGBUILD + dmrun-client.install
#   - Cross-distro portable tarball (.tar.gz)
#
# Usage:
#   tools/build-installer-linux.sh [OPTIONS]
#
# Options:
#   --formats <csv>             all (default) or comma-separated subset of:
#                               run,appimage,deb,rpm,arch,tar
#   --source <dir>              Staged portable client directory
#                               (default: <repo>/dist/client-linux/dmrun-client-linux-<arch>)
#   --build                     Run tools/package-client-linux.sh before packaging installers
#   --out <dir>                 Output directory (default: <repo>/dist/installers)
#   --version <ver>             Override package version (auto-detected from manifest.json / Cargo.toml)
#   --arch <arch>               Target architecture (default: uname -m)
#   --elf-mode auto|universal|fhs|none
#                               ELF normalization mode (default: auto)
#   --with-engine               Bundle bin/dmrun when present (default)
#   --no-engine                 Omit bin/dmrun from installers
#   --build-engine              With --build, compile server/dmrun before packaging
#   --prebuilt-engine <path>    Overlay/bundle an existing Linux dmrun ELF binary
#   --studio-dist <dir>         Overlay/bundle Studio web UI into studio/dist/
#                               (auto-uses <repo>/studio/dist when absent from source)
#   --no-studio                 Omit studio/dist/ from installers
#   --presets-file <path>       Optional launcher-presets.json to bundle
#   --appimage-runtime <path>   Optional AppImage Type 2 runtime binary (used if appimagetool absent)
#   --json                      Emit machine-readable JSON build report to stdout
#   -h, --help                  Show this help message

set -euo pipefail

usage() {
    awk 'NR==1 { next } /^#/ { sub(/^# ?/, ""); print; next } { exit }' "${BASH_SOURCE[0]}"
}

if [[ "$(uname -s)" != "Linux" ]]; then
    echo "error: tools/build-installer-linux.sh must be run on Linux" >&2
    exit 2
fi

ROOT=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
LINUX_INST_DIR="$ROOT/tools/installers/linux"
# shellcheck source=installers/linux/lib-elf.sh
source "$LINUX_INST_DIR/lib-elf.sh"

FORMATS_ARG="all"
ARCH=$(uname -m)
SOURCE_DIR=""
RUN_BUILD=0
OUT_DIR="$ROOT/dist/installers"
VERSION=""
ELF_MODE="auto"
WITH_ENGINE=1
NO_ENGINE=0
BUILD_ENGINE=0
PREBUILT_ENGINE=""
STUDIO_DIST_ARG=""
NO_STUDIO=0
PRESETS_FILE=""
APPIMAGE_RUNTIME="${APPIMAGE_RUNTIME_FILE:-}"
EMIT_JSON=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --formats)
            [[ $# -ge 2 ]] || { echo "error: --formats requires a value" >&2; exit 2; }
            FORMATS_ARG="$2"
            shift 2
            ;;
        --source)
            [[ $# -ge 2 ]] || { echo "error: --source requires a directory path" >&2; exit 2; }
            SOURCE_DIR="$2"
            shift 2
            ;;
        --build)
            RUN_BUILD=1
            shift
            ;;
        --out)
            [[ $# -ge 2 ]] || { echo "error: --out requires a directory path" >&2; exit 2; }
            OUT_DIR="$2"
            shift 2
            ;;
        --version)
            [[ $# -ge 2 ]] || { echo "error: --version requires a version string" >&2; exit 2; }
            VERSION="$2"
            shift 2
            ;;
        --arch)
            [[ $# -ge 2 ]] || { echo "error: --arch requires an architecture name" >&2; exit 2; }
            ARCH="$2"
            shift 2
            ;;
        --elf-mode)
            [[ $# -ge 2 ]] || { echo "error: --elf-mode requires auto|universal|fhs|none" >&2; exit 2; }
            ELF_MODE="$2"
            shift 2
            ;;
        --with-engine)
            WITH_ENGINE=1
            NO_ENGINE=0
            shift
            ;;
        --no-engine)
            WITH_ENGINE=0
            NO_ENGINE=1
            BUILD_ENGINE=0
            PREBUILT_ENGINE=""
            shift
            ;;
        --build-engine)
            WITH_ENGINE=1
            NO_ENGINE=0
            BUILD_ENGINE=1
            shift
            ;;
        --prebuilt-engine)
            [[ $# -ge 2 ]] || { echo "error: --prebuilt-engine requires a binary path" >&2; exit 2; }
            WITH_ENGINE=1
            NO_ENGINE=0
            PREBUILT_ENGINE="$2"
            shift 2
            ;;
        --studio-dist)
            [[ $# -ge 2 ]] || { echo "error: --studio-dist requires a directory path" >&2; exit 2; }
            STUDIO_DIST_ARG="$2"
            NO_STUDIO=0
            shift 2
            ;;
        --no-studio)
            NO_STUDIO=1
            STUDIO_DIST_ARG=""
            shift
            ;;
        --presets-file)
            [[ $# -ge 2 ]] || { echo "error: --presets-file requires a JSON file path" >&2; exit 2; }
            PRESETS_FILE="$2"
            shift 2
            ;;
        --appimage-runtime)
            [[ $# -ge 2 ]] || { echo "error: --appimage-runtime requires a file path" >&2; exit 2; }
            APPIMAGE_RUNTIME="$2"
            shift 2
            ;;
        --json)
            EMIT_JSON=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "error: unknown option: $1" >&2
            usage >&2
            exit 2
            ;;
    esac
done

case "$ELF_MODE" in
    auto|universal|fhs|none) ;;
    *) echo "error: invalid --elf-mode '$ELF_MODE' (expected auto|universal|fhs|none)" >&2; exit 2 ;;
esac

if [[ -z "$SOURCE_DIR" ]]; then
    SOURCE_DIR="$ROOT/dist/client-linux/dmrun-client-linux-${ARCH}"
fi

if (( RUN_BUILD )); then
    echo "[build-installer-linux] running tools/package-client-linux.sh ..." >&2
    pkg_args=(--out "$(dirname -- "$SOURCE_DIR")")
    if (( NO_ENGINE )); then
        pkg_args+=(--no-engine)
    elif (( BUILD_ENGINE )); then
        pkg_args+=(--build-engine)
    elif [[ -n "$PREBUILT_ENGINE" ]]; then
        pkg_args+=(--prebuilt-engine "$PREBUILT_ENGINE")
    fi
    if (( NO_STUDIO )); then
        pkg_args+=(--no-studio)
    elif [[ -n "$STUDIO_DIST_ARG" ]]; then
        pkg_args+=(--studio-dist "$STUDIO_DIST_ARG")
    fi
    if [[ -n "$PRESETS_FILE" ]]; then
        pkg_args+=(--presets-file "$PRESETS_FILE")
    fi
    bash "$ROOT/tools/package-client-linux.sh" "${pkg_args[@]}"
fi

SOURCE_DIR=$(realpath -m -- "$SOURCE_DIR")
OUT_DIR=$(realpath -m -- "$OUT_DIR")

if [[ ! -d "$SOURCE_DIR" || ! -x "$SOURCE_DIR/bin/dmrun-client" ]]; then
    echo "error: staged portable client not found at $SOURCE_DIR (missing bin/dmrun-client)" >&2
    echo "hint: run tools/package-client-linux.sh first, or pass --build / --source <dir>" >&2
    exit 1
fi

python3 "$LINUX_INST_DIR/refresh-manifest.py" --check-source "$SOURCE_DIR"

# Resolve version from manifest.json or native-client/Cargo.toml
if [[ -z "$VERSION" ]]; then
    VERSION=$(
        python3 - "$SOURCE_DIR/manifest.json" "$ROOT/native-client/Cargo.toml" <<'PY'
import json, os, re, sys
manifest_p, cargo_p = sys.argv[1], sys.argv[2]
if os.path.isfile(manifest_p):
    data = json.load(open(manifest_p, encoding="utf-8"))
    v = data.get("version")
    if v:
        print(v)
        sys.exit(0)
if os.path.isfile(cargo_p):
    in_pkg = False
    for line in open(cargo_p, encoding="utf-8"):
        s = line.strip()
        if s.startswith("["):
            in_pkg = (s == "[package]")
            continue
        if in_pkg:
            m = re.match(r'^version\s*=\s*"([^"]+)"', s)
            if m:
                print(m.group(1))
                sys.exit(0)
print("0.1.0")
PY
    )
fi

# Parse requested formats.
WANT_RUN=0
WANT_DEB=0
WANT_RPM=0
WANT_APPIMAGE=0
WANT_ARCH=0
WANT_TAR=0
EXPLICIT_ALL=0

if [[ "$FORMATS_ARG" == "all" ]]; then
    EXPLICIT_ALL=1
    WANT_RUN=1
    WANT_DEB=1
    WANT_RPM=1
    WANT_APPIMAGE=1
    WANT_ARCH=1
    WANT_TAR=1
else
    IFS=',' read -r -a fmt_list <<< "$FORMATS_ARG"
    for f in "${fmt_list[@]}"; do
        ft=$(echo "$f" | tr -d '[:space:]' | tr '[:upper:]' '[:lower:]')
        case "$ft" in
            run)      WANT_RUN=1 ;;
            deb)      WANT_DEB=1 ;;
            rpm)      WANT_RPM=1 ;;
            appimage) WANT_APPIMAGE=1 ;;
            arch)     WANT_ARCH=1 ;;
            tar)      WANT_TAR=1 ;;
            all)
                EXPLICIT_ALL=1
                WANT_RUN=1; WANT_DEB=1; WANT_RPM=1; WANT_APPIMAGE=1; WANT_ARCH=1; WANT_TAR=1
                ;;
            "") ;;
            *)
                echo "error: unknown format '$ft' (supported: all,run,appimage,deb,rpm,arch,tar)" >&2
                exit 2
                ;;
        esac
    done
fi

case "$ARCH" in
    x86_64|amd64)  DEB_ARCH="amd64" ;;
    aarch64|arm64) DEB_ARCH="arm64" ;;
    *)             DEB_ARCH="$ARCH" ;;
esac
RPM_VER="${VERSION//-/_}"

if [[ "$ELF_MODE" == "auto" ]]; then
    RUN_ELF_MODE="universal"
    FHS_ELF_MODE="fhs"
else
    RUN_ELF_MODE="$ELF_MODE"
    FHS_ELF_MODE="$ELF_MODE"
fi

mkdir -p -- "$OUT_DIR"
WORK=$(mktemp -d)
trap 'rm -rf -- "$WORK"' EXIT

# Optionally overlay bin/dmrun, studio/dist/, or launcher-presets.json into a clean working copy
# so the caller's --source directory is never mutated.
EFFECTIVE_SOURCE="$SOURCE_DIR"
NEED_OVERLAY=0
if (( ! RUN_BUILD )); then
    if (( NO_ENGINE )) && [[ -e "$SOURCE_DIR/bin/dmrun" ]]; then NEED_OVERLAY=1; fi
    if [[ -n "$PREBUILT_ENGINE" ]]; then NEED_OVERLAY=1; fi
    if (( NO_STUDIO )) && [[ -e "$SOURCE_DIR/studio" ]]; then NEED_OVERLAY=1; fi
    if [[ -n "$STUDIO_DIST_ARG" ]]; then NEED_OVERLAY=1; fi
    if (( ! NO_STUDIO )) && [[ ! -f "$SOURCE_DIR/studio/dist/index.html" && -f "$ROOT/studio/dist/index.html" ]]; then
        NEED_OVERLAY=1
    fi
    if [[ -n "$PRESETS_FILE" ]]; then NEED_OVERLAY=1; fi
fi

if (( NEED_OVERLAY )); then
    EFFECTIVE_SOURCE="$WORK/merged-source"
    mkdir -p -- "$EFFECTIVE_SOURCE"
    cp -a -- "$SOURCE_DIR/." "$EFFECTIVE_SOURCE/"

    if (( NO_ENGINE )); then
        rm -f -- "$EFFECTIVE_SOURCE/bin/dmrun"
    elif [[ -n "$PREBUILT_ENGINE" ]]; then
        ENGINE_SRC=$(realpath -e -- "$PREBUILT_ENGINE")
        if [[ ! -f "$ENGINE_SRC" || ! -x "$ENGINE_SRC" || "$(head -c 4 -- "$ENGINE_SRC")" != $'\x7fELF' ]]; then
            echo "error: --prebuilt-engine must be a valid Linux ELF executable: $PREBUILT_ENGINE" >&2
            exit 1
        fi
        install -m 0755 -- "$ENGINE_SRC" "$EFFECTIVE_SOURCE/bin/dmrun"
        STRIP_BIN=$(command -v strip 2>/dev/null || command -v llvm-strip 2>/dev/null || true)
        [[ -n "$STRIP_BIN" ]] && "$STRIP_BIN" "$EFFECTIVE_SOURCE/bin/dmrun" 2>/dev/null || true
    fi

    if (( NO_STUDIO )); then
        rm -rf -- "$EFFECTIVE_SOURCE/studio"
    elif [[ -n "$STUDIO_DIST_ARG" ]]; then
        if [[ ! -f "$STUDIO_DIST_ARG/index.html" ]]; then
            echo "error: --studio-dist is missing index.html: $STUDIO_DIST_ARG" >&2
            exit 1
        fi
        rm -rf -- "$EFFECTIVE_SOURCE/studio/dist"
        mkdir -p -- "$EFFECTIVE_SOURCE/studio/dist"
        cp -a -- "$STUDIO_DIST_ARG/." "$EFFECTIVE_SOURCE/studio/dist/"
    elif [[ ! -f "$EFFECTIVE_SOURCE/studio/dist/index.html" && -f "$ROOT/studio/dist/index.html" ]]; then
        mkdir -p -- "$EFFECTIVE_SOURCE/studio/dist"
        cp -a -- "$ROOT/studio/dist/." "$EFFECTIVE_SOURCE/studio/dist/"
    fi

    if [[ -n "$PRESETS_FILE" ]]; then
        if [[ ! -f "$PRESETS_FILE" ]]; then
            echo "error: --presets-file not found: $PRESETS_FILE" >&2
            exit 1
        fi
        python3 -c 'import json, sys; json.load(open(sys.argv[1], encoding="utf-8"))' "$PRESETS_FILE"
        install -m 0644 -- "$PRESETS_FILE" "$EFFECTIVE_SOURCE/launcher-presets.json"
    fi
fi

BUNDLED_ENGINE=0
[[ -x "$EFFECTIVE_SOURCE/bin/dmrun" ]] && BUNDLED_ENGINE=1
BUNDLED_STUDIO=0
[[ -f "$EFFECTIVE_SOURCE/studio/dist/index.html" ]] && BUNDLED_STUDIO=1
BUNDLED_PRESETS=0
[[ -f "$EFFECTIVE_SOURCE/launcher-presets.json" ]] && BUNDLED_PRESETS=1

# Generate multi-size hicolor icons ONCE and reuse across every format.
ICONS_DIR="$WORK/hicolor"
ICON_SRC=""
for cand in \
    "$EFFECTIVE_SOURCE/bin/assets/app-icon.png" \
    "$EFFECTIVE_SOURCE/share/icons/hicolor/1024x1024/apps/dmrun-client.png" \
    "$ROOT/native-client/assets/app-icon.png"
do
    if [[ -f "$cand" ]]; then
        ICON_SRC="$cand"
        break
    fi
done
if [[ -z "$ICON_SRC" ]]; then
    echo "error: app-icon.png not found in $EFFECTIVE_SOURCE or native-client/assets/" >&2
    exit 1
fi
python3 "$LINUX_INST_DIR/make-icons.py" "$ICON_SRC" "$ICONS_DIR" \
    --name dmrun-client --sizes 32,48,64,128,256 --include-original >&2

BUILT_FILES=()
SKIPPED_NOTES=()

# 1. Cross-distro portable tarball (.tar.gz) — also feeds Arch PKGBUILD sha256sums.
OUT_TAR="$OUT_DIR/dmrun-client-linux-${ARCH}.tar.gz"
if (( WANT_TAR || WANT_ARCH )); then
    TAR_STAGE="$WORK/tar-stage"
    mkdir -p "$TAR_STAGE/lib" "$TAR_STAGE/share/icons/hicolor" "$TAR_STAGE/share/metainfo"
    cp -a -- "$EFFECTIVE_SOURCE/." "$TAR_STAGE/"
    patch_elf_cross_distro "$TAR_STAGE/bin/dmrun-client" "$RUN_ELF_MODE" "$ARCH"
    if [[ -f "$TAR_STAGE/bin/dmrun-webview-host" ]]; then
        patch_elf_cross_distro "$TAR_STAGE/bin/dmrun-webview-host" "$RUN_ELF_MODE" "$ARCH"
    fi
    if [[ -f "$TAR_STAGE/bin/dmrun" ]]; then
        patch_elf_cross_distro "$TAR_STAGE/bin/dmrun" "$RUN_ELF_MODE" "$ARCH"
    fi
    install -m 0755 -- "$LINUX_INST_DIR/launch-wrapper.sh" "$TAR_STAGE/dmrun-client-launcher.sh"
    install -m 0755 -- "$LINUX_INST_DIR/integrate-linux.sh" "$TAR_STAGE/lib/integrate-linux.sh"
    install -m 0755 -- "$LINUX_INST_DIR/make-icons.py" "$TAR_STAGE/lib/make-icons.py"
    install -m 0644 -- "$LINUX_INST_DIR/io.dmrun.Client.appdata.xml" "$TAR_STAGE/share/metainfo/io.dmrun.Client.appdata.xml"
    cp -a -- "$ICONS_DIR/." "$TAR_STAGE/share/icons/hicolor/"

    python3 "$LINUX_INST_DIR/refresh-manifest.py" "$TAR_STAGE"
    TMP_TAR=$(mktemp -- "$OUT_DIR/.dmrun-tar.XXXXXXXX")
    TAR_FLAGS=()
    if tar --version 2>/dev/null | grep -qi 'GNU tar'; then
        TAR_FLAGS+=(--sort=name --owner=0 --group=0 --numeric-owner)
    fi
    tar -C "$TAR_STAGE" "${TAR_FLAGS[@]}" -czf "$TMP_TAR" .
    chmod 0644 -- "$TMP_TAR"
    mv -f -- "$TMP_TAR" "$OUT_TAR"
    TAR_BYTES=$(stat -c %s -- "$OUT_TAR")
    echo "[build-installer-linux] built $OUT_TAR (${TAR_BYTES} bytes, engine=${BUNDLED_ENGINE}, studio=${BUNDLED_STUDIO}, presets=${BUNDLED_PRESETS})" >&2
    BUILT_FILES+=("$OUT_TAR")
fi

# 2. Universal One-Click Self-Extracting Installer (.run)
OUT_RUN="$OUT_DIR/dmrun-client-linux-${ARCH}-installer.run"
if (( WANT_RUN )); then
    bash "$LINUX_INST_DIR/build-run.sh" \
        --source "$EFFECTIVE_SOURCE" \
        --out "$OUT_RUN" \
        --version "$VERSION" \
        --arch "$ARCH" \
        --icons-dir "$ICONS_DIR" \
        --elf-mode "$RUN_ELF_MODE" >&2
    BUILT_FILES+=("$OUT_RUN")
fi

# 3. Debian / Ubuntu / Mint / Pop!_OS (.deb)
OUT_DEB="$OUT_DIR/dmrun-client_${VERSION}_${DEB_ARCH}.deb"
if (( WANT_DEB )); then
    bash "$LINUX_INST_DIR/build-deb.sh" \
        --source "$EFFECTIVE_SOURCE" \
        --out "$OUT_DEB" \
        --version "$VERSION" \
        --arch "$ARCH" \
        --icons-dir "$ICONS_DIR" \
        --elf-mode "$FHS_ELF_MODE" >&2
    BUILT_FILES+=("$OUT_DEB")
fi

# 4. Fedora / RHEL / openSUSE (.rpm)
OUT_RPM="$OUT_DIR/dmrun-client-${RPM_VER}-1.${ARCH}.rpm"
if (( WANT_RPM )); then
    set +e
    bash "$LINUX_INST_DIR/build-rpm.sh" \
        --source "$EFFECTIVE_SOURCE" \
        --out "$OUT_RPM" \
        --version "$VERSION" \
        --arch "$ARCH" \
        --icons-dir "$ICONS_DIR" \
        --elf-mode "$FHS_ELF_MODE" >&2
    rpm_rc=$?
    set -e
    if (( rpm_rc == 0 )); then
        BUILT_FILES+=("$OUT_RPM")
    elif (( rpm_rc == 3 && EXPLICIT_ALL )); then
        SKIPPED_NOTES+=("rpm: skipped (rpmbuild not found; run with nix-shell -p rpm or install rpm-build)")
    else
        exit "$rpm_rc"
    fi
fi

# 5. Universal AppImage + DMRunClient.AppDir
OUT_APPIMAGE="$OUT_DIR/DMRun-Client-${ARCH}.AppImage"
OUT_APPDIR="$OUT_DIR/DMRunClient.AppDir"
if (( WANT_APPIMAGE )); then
    APPIMAGE_SRC="$EFFECTIVE_SOURCE"
    if [[ -f "$EFFECTIVE_SOURCE/bin/dmrun" && "$RUN_ELF_MODE" != "none" ]]; then
        APPIMAGE_SRC="$WORK/appimage-source"
        mkdir -p -- "$APPIMAGE_SRC"
        cp -a -- "$EFFECTIVE_SOURCE/." "$APPIMAGE_SRC/"
        patch_elf_cross_distro "$APPIMAGE_SRC/bin/dmrun" "$RUN_ELF_MODE" "$ARCH"
    fi
    appimg_args=(
        --source "$APPIMAGE_SRC"
        --out-dir "$OUT_DIR"
        --version "$VERSION"
        --arch "$ARCH"
        --icons-dir "$ICONS_DIR"
        --elf-mode "$RUN_ELF_MODE"
    )
    [[ -n "$APPIMAGE_RUNTIME" ]] && appimg_args+=(--runtime "$APPIMAGE_RUNTIME")
    bash "$LINUX_INST_DIR/build-appimage.sh" "${appimg_args[@]}" >&2
    if [[ -f "$OUT_APPIMAGE" ]]; then
        BUILT_FILES+=("$OUT_APPIMAGE")
    else
        SKIPPED_NOTES+=("appimage: staged DMRunClient.AppDir (appimagetool not installed on host)")
    fi
fi

# 6. Arch Linux PKGBUILD + dmrun-client.install
OUT_ARCH_DIR="$OUT_DIR/arch"
if (( WANT_ARCH )); then
    bash "$LINUX_INST_DIR/build-arch.sh" \
        --tarball "$OUT_TAR" \
        --out-dir "$OUT_ARCH_DIR" \
        --version "$VERSION" \
        --arch "$ARCH" >&2
    BUILT_FILES+=("$OUT_ARCH_DIR/PKGBUILD" "$OUT_ARCH_DIR/dmrun-client.install")
fi

# Generate SHA256SUMS-linux.txt atomically (never clobbering sibling Windows installer files).
SUMS_FILE="$OUT_DIR/SHA256SUMS-linux.txt"
TMP_SUMS=$(mktemp -- "$OUT_DIR/.SHA256SUMS-linux.XXXXXXXX")
(
    cd -- "$OUT_DIR"
    for f in "${BUILT_FILES[@]}"; do
        if [[ -f "$f" ]]; then
            rel=$(realpath --relative-to="$OUT_DIR" -- "$f")
            sha256sum -- "$rel"
        fi
    done | LC_ALL=C sort -k2 > "$TMP_SUMS"
)
chmod 0644 -- "$TMP_SUMS"
mv -f -- "$TMP_SUMS" "$SUMS_FILE"

if (( EMIT_JSON )); then
    python3 - "$VERSION" "$ARCH" "$OUT_DIR" "$SUMS_FILE" "$BUNDLED_ENGINE" "$BUNDLED_STUDIO" "$BUNDLED_PRESETS" "${BUILT_FILES[@]}" -- "${SKIPPED_NOTES[@]+"${SKIPPED_NOTES[@]}"}" <<'PY'
import hashlib, json, os, sys
ver, arch, out_dir, sums_file, b_engine, b_studio, b_presets = sys.argv[1:8]
rest = sys.argv[8:]
sep = rest.index("--")
built_paths = rest[:sep]
skipped = rest[sep + 1:]

artifacts = []
for p in built_paths:
    if os.path.isfile(p):
        h = hashlib.sha256()
        with open(p, "rb") as fh:
            for chunk in iter(lambda: fh.read(65536), b""):
                h.update(chunk)
        artifacts.append({
            "path": p,
            "name": os.path.relpath(p, out_dir),
            "size_bytes": os.path.getsize(p),
            "sha256": h.hexdigest(),
        })

appdir = os.path.join(out_dir, "DMRunClient.AppDir")
report = {
    "version": ver,
    "arch": arch,
    "out_dir": out_dir,
    "checksums_file": sums_file,
    "bundled": {
        "engine": bool(int(b_engine)),
        "studio_dist": bool(int(b_studio)),
        "presets": bool(int(b_presets)),
    },
    "appdir": appdir if os.path.isdir(appdir) else None,
    "artifacts": artifacts,
    "notes": skipped,
}
print(json.dumps(report, indent=2))
PY
else
    echo ""
    echo "[build-installer-linux] summary (version=${VERSION}, arch=${ARCH}, engine=${BUNDLED_ENGINE}, studio=${BUNDLED_STUDIO}, presets=${BUNDLED_PRESETS}, out=${OUT_DIR}):"
    for f in "${BUILT_FILES[@]}"; do
        if [[ -f "$f" ]]; then
            sz=$(stat -c %s -- "$f")
            printf '  %-52s %10s bytes\n' "$(realpath --relative-to="$OUT_DIR" -- "$f")" "$sz"
        fi
    done
    if [[ -d "$OUT_APPDIR" ]]; then
        printf '  %-52s %s\n' "DMRunClient.AppDir/" "(ready for AppRun or appimagetool)"
    fi
    for note in "${SKIPPED_NOTES[@]+"${SKIPPED_NOTES[@]}"}"; do
        echo "  note: $note"
    done
    echo "  checksums: $SUMS_FILE"
fi
