#!/usr/bin/env bash
# Build and package a self-contained portable Linux distribution of dmrun-client.
#
# Usage:
#   tools/package-client-linux.sh [OPTIONS]
#
# Options:
#   --out <dir>                    Output directory for portable dir + .tar.gz
#                                  (default: <repo>/dist/client-linux)
#   --profile release|fast-release Cargo build profile (default: release)
#   --features <csv>               auto (default), none, or comma-separated features
#                                  (e.g. webview, audio, audio,webview)
#   --target-dir <dir>             Isolated CARGO_TARGET_DIR (default: $CARGO_TARGET_DIR
#                                  or <repo>/native-client/target)
#   --prebuilt <path>              Package an existing Linux dmrun-client ELF binary
#                                  instead of invoking cargo build
#   --prebuilt-webview-host <path> Optional existing Linux dmrun-webview-host ELF binary
#                                  (defaults to sibling of --prebuilt, or builds it)
#   --with-engine                  Bundle local dmrun engine into bin/dmrun (default: auto
#                                  when dmrun binary exists, graceful skip if omitted)
#   --no-engine                    Skip bundling bin/dmrun
#   --build-engine                 Build server/dmrun via cargo and bundle stripped bin/dmrun
#   --prebuilt-engine <path>       Package an existing Linux dmrun ELF binary into bin/dmrun
#   --no-strip                     Keep debug symbols when bundling bin/dmrun
#   --studio-dist <dir>            Studio web UI dir to bundle into studio/dist/
#                                  (default: <repo>/studio/dist when present)
#   --no-studio                    Skip bundling studio/dist/
#   --presets-file <path>          Optional launcher-presets.json to bundle at package root
#   --prev-exe <path>              Optional previous dmrun-client ELF binary for incremental
#                                  `.dmrpatch` generation (or env DMRUN_PREV_EXE)
#   --prev-version <ver>           Previous release version for delta filename/metadata
#                                  (or env DMRUN_PREV_VERSION; auto-reads sibling manifest.json)
#   --delta-tool <path>            Optional prebuilt dmrun-delta binary (auto-built if omitted)
#   --delta-out <dir>              Output directory for `.dmrpatch` + `.dmrpatch.json`
#                                  (default: --out directory)
#   -h, --help                     Show this help message

set -euo pipefail

usage() {
    awk 'NR==1 { next } /^#/ { sub(/^# ?/, ""); print; next } { exit }' "${BASH_SOURCE[0]}"
}

if [[ "$(uname -s)" != "Linux" ]]; then
    echo "error: tools/package-client-linux.sh must be run on Linux" >&2
    exit 2
fi

ROOT=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
CLIENT_DIR="$ROOT/native-client"
MANIFEST_TOML="$CLIENT_DIR/Cargo.toml"

OUT_DIR="$ROOT/dist/client-linux"
PROFILE="release"
FEATURES_ARG="auto"
TARGET_DIR="${CARGO_TARGET_DIR:-$CLIENT_DIR/target}"
EXPLICIT_TARGET_DIR=0
PREBUILT=""
PREBUILT_WEBVIEW_HOST=""
WITH_ENGINE=1
BUILD_ENGINE=0
PREBUILT_ENGINE=""
NO_STRIP=0
STUDIO_DIST_ARG=""
NO_STUDIO=0
PRESETS_FILE=""
PREV_EXE="${DMRUN_PREV_EXE:-}"
PREV_VERSION="${DMRUN_PREV_VERSION:-}"
DELTA_TOOL=""
DELTA_OUT_DIR=""

while [[ $# -gt 0 ]]; do
    case "$1" in
        --out)
            [[ $# -ge 2 ]] || { echo "error: --out requires a directory path" >&2; exit 2; }
            OUT_DIR="$2"
            shift 2
            ;;
        --profile)
            [[ $# -ge 2 ]] || { echo "error: --profile requires release or fast-release" >&2; exit 2; }
            PROFILE="$2"
            shift 2
            ;;
        --features)
            [[ $# -ge 2 ]] || { echo "error: --features requires a value (auto|none|<csv>)" >&2; exit 2; }
            FEATURES_ARG="$2"
            shift 2
            ;;
        --target-dir)
            [[ $# -ge 2 ]] || { echo "error: --target-dir requires a directory path" >&2; exit 2; }
            TARGET_DIR="$2"
            EXPLICIT_TARGET_DIR=1
            shift 2
            ;;
        --prebuilt)
            [[ $# -ge 2 ]] || { echo "error: --prebuilt requires a binary path" >&2; exit 2; }
            PREBUILT="$2"
            shift 2
            ;;
        --prebuilt-webview-host)
            [[ $# -ge 2 ]] || { echo "error: --prebuilt-webview-host requires a binary path" >&2; exit 2; }
            PREBUILT_WEBVIEW_HOST="$2"
            shift 2
            ;;
        --with-engine)
            WITH_ENGINE=1
            shift
            ;;
        --no-engine)
            WITH_ENGINE=0
            BUILD_ENGINE=0
            PREBUILT_ENGINE=""
            shift
            ;;
        --build-engine)
            WITH_ENGINE=1
            BUILD_ENGINE=1
            shift
            ;;
        --prebuilt-engine)
            [[ $# -ge 2 ]] || { echo "error: --prebuilt-engine requires a binary path" >&2; exit 2; }
            WITH_ENGINE=1
            PREBUILT_ENGINE="$2"
            shift 2
            ;;
        --no-strip)
            NO_STRIP=1
            shift
            ;;
        --studio-dist)
            [[ $# -ge 2 ]] || { echo "error: --studio-dist requires a directory path" >&2; exit 2; }
            STUDIO_DIST_ARG="$2"
            NO_STUDIO=0
            shift 2
            ;;
        --no-studio)
            NO_STUDIO=1
            shift
            ;;
        --presets-file)
            [[ $# -ge 2 ]] || { echo "error: --presets-file requires a JSON file path" >&2; exit 2; }
            PRESETS_FILE="$2"
            shift 2
            ;;
        --prev-exe)
            [[ $# -ge 2 ]] || { echo "error: --prev-exe requires a binary path" >&2; exit 2; }
            PREV_EXE="$2"
            shift 2
            ;;
        --prev-version)
            [[ $# -ge 2 ]] || { echo "error: --prev-version requires a version string" >&2; exit 2; }
            PREV_VERSION="$2"
            shift 2
            ;;
        --delta-tool)
            [[ $# -ge 2 ]] || { echo "error: --delta-tool requires a binary path" >&2; exit 2; }
            DELTA_TOOL="$2"
            shift 2
            ;;
        --delta-out)
            [[ $# -ge 2 ]] || { echo "error: --delta-out requires a directory path" >&2; exit 2; }
            DELTA_OUT_DIR="$2"
            shift 2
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

case "$PROFILE" in
    release|fast-release) ;;
    *)
        echo "error: unsupported --profile '$PROFILE' (expected 'release' or 'fast-release')" >&2
        exit 2
        ;;
esac

ARCH=$(uname -m)
PKG_VERSION=$(
    python3 - "$MANIFEST_TOML" <<'PY'
import re, sys
text = open(sys.argv[1], encoding="utf-8").read()
in_pkg = False
for line in text.splitlines():
    s = line.strip()
    if s.startswith("["):
        in_pkg = (s == "[package]")
        continue
    if in_pkg:
        m = re.match(r'^version\s*=\s*"([^"]+)"', s)
        if m:
            print(m.group(1))
            sys.exit(0)
sys.exit("failed to parse package version from Cargo.toml")
PY
)

# Resolve optional Cargo features cleanly.
RESOLVED_FEATURES=""
check_pkg_config() {
    command -v pkg-config >/dev/null 2>&1 && pkg-config --exists "$@" 2>/dev/null
}

case "$FEATURES_ARG" in
    ""|none|NONE|off)
        RESOLVED_FEATURES=""
        ;;
    auto|AUTO)
        auto_list=()
        if check_pkg_config webkit2gtk-4.1 gtk+-3.0 libsoup-3.0; then
            auto_list+=("webview")
        else
            echo "[package-client-linux] warning: webkit2gtk-4.1/gtk+-3.0/libsoup-3.0 pkg-config not found; building without unified 'webview' feature" >&2
        fi
        if check_pkg_config alsa; then
            auto_list+=("audio")
        else
            echo "[package-client-linux] warning: alsa pkg-config not found; building without 'audio' feature" >&2
        fi
        if (( ${#auto_list[@]} > 0 )); then
            RESOLVED_FEATURES=$(IFS=,; echo "${auto_list[*]}")
        else
            RESOLVED_FEATURES=""
        fi
        ;;
    *)
        RESOLVED_FEATURES="$FEATURES_ARG"
        IFS=',' read -r -a requested_feats <<< "$RESOLVED_FEATURES"
        for feat in "${requested_feats[@]}"; do
            feat_trimmed=$(echo "$feat" | tr -d '[:space:]')
            case "$feat_trimmed" in
                webview)
                    if ! check_pkg_config webkit2gtk-4.1 gtk+-3.0 libsoup-3.0; then
                        cat >&2 <<'EOF'
error: --features webview requires pkg-config metadata for webkit2gtk-4.1, gtk+-3.0, and libsoup-3.0.
  Debian/Ubuntu: sudo apt install pkg-config libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev
  Fedora:        sudo dnf install pkgconf-pkg-config webkit2gtk4.1-devel gtk3-devel libsoup3-devel
  Arch Linux:    sudo pacman -S pkgconf webkit2gtk-4.1 gtk3 libsoup3
  NixOS:         expose nixpkgs#webkitgtk_4_1.dev, nixpkgs#gtk3.dev, nixpkgs#libsoup_3.dev in PKG_CONFIG_PATH
EOF
                        exit 1
                    fi
                    ;;
                audio)
                    if ! check_pkg_config alsa; then
                        cat >&2 <<'EOF'
error: --features audio requires pkg-config metadata for alsa (libasound).
  Debian/Ubuntu: sudo apt install pkg-config libasound2-dev
  Fedora:        sudo dnf install pkgconf-pkg-config alsa-lib-devel
  Arch Linux:    sudo pacman -S pkgconf alsa-lib
  NixOS:         expose nixpkgs#alsa-lib.dev in PKG_CONFIG_PATH
EOF
                        exit 1
                    fi
                    ;;
                "")
                    ;;
                *)
                    echo "error: unknown dmrun-client feature '$feat_trimmed' (supported: webview, audio)" >&2
                    exit 2
                    ;;
            esac
        done
        ;;
esac

OUT_DIR=$(realpath -m -- "$OUT_DIR")
TARGET_DIR=$(realpath -m -- "$TARGET_DIR")
PKG_NAME="dmrun-client-linux-${ARCH}"
PORTABLE_DIR="$OUT_DIR/$PKG_NAME"
TARBALL="$OUT_DIR/${PKG_NAME}.tar.gz"

echo "[package-client-linux] version=$PKG_VERSION arch=$ARCH profile=$PROFILE features=${RESOLVED_FEATURES:-<default>} target_dir=$TARGET_DIR"

build_bins() {
    local bin_args=()
    for b in "$@"; do
        bin_args+=(--bin "$b")
    done
    local cargo_args=(build)
    if [[ -f "$CLIENT_DIR/Cargo.lock" ]]; then
        cargo_args+=(--locked)
    fi
    cargo_args+=(
        --manifest-path "$MANIFEST_TOML"
        --profile "$PROFILE"
        "${bin_args[@]}"
        --no-default-features
        --message-format=json-render-diagnostics
    )
    if [[ -n "$RESOLVED_FEATURES" ]]; then
        cargo_args+=(--features "$RESOLVED_FEATURES")
    fi

    CARGO_TARGET_DIR="$TARGET_DIR" cargo "${cargo_args[@]}" |
        python3 -c '
import json, sys
bins = {}
for line in sys.stdin:
    line = line.strip()
    if not line or not line.startswith("{"):
        continue
    msg = json.loads(line)
    if msg.get("reason") == "compiler-message":
        rendered = (msg.get("message") or {}).get("rendered") or ""
        if rendered:
            print(rendered, file=sys.stderr, end="")
    elif msg.get("reason") == "compiler-artifact":
        target = msg.get("target") or {}
        name = target.get("name")
        exe = msg.get("executable")
        if name and exe:
            bins[name] = exe
for k, v in sorted(bins.items()):
    print(f"{k}={v}")
'
}

BINARY=""
WEBVIEW_HOST_BINARY=""
HAS_WEBVIEW_HOST_BIN=0
if grep -q 'name = "dmrun-webview-host"' "$MANIFEST_TOML" 2>/dev/null; then
    HAS_WEBVIEW_HOST_BIN=1
fi

if [[ -n "$PREBUILT" ]]; then
    BINARY=$(realpath -e -- "$PREBUILT")
    if [[ -n "$PREBUILT_WEBVIEW_HOST" ]]; then
        WEBVIEW_HOST_BINARY=$(realpath -e -- "$PREBUILT_WEBVIEW_HOST")
    elif (( HAS_WEBVIEW_HOST_BIN )) && [[ -x "$(dirname -- "$BINARY")/dmrun-webview-host" ]]; then
        WEBVIEW_HOST_BINARY=$(realpath -e -- "$(dirname -- "$BINARY")/dmrun-webview-host")
    elif (( HAS_WEBVIEW_HOST_BIN )); then
        while IFS='=' read -r k v; do
            [[ "$k" == "dmrun-webview-host" ]] && WEBVIEW_HOST_BINARY="$v"
        done < <(build_bins dmrun-webview-host)
    fi
else
    if (( HAS_WEBVIEW_HOST_BIN )); then
        while IFS='=' read -r k v; do
            case "$k" in
                dmrun-client) BINARY="$v" ;;
                dmrun-webview-host) WEBVIEW_HOST_BINARY="$v" ;;
            esac
        done < <(build_bins dmrun-client dmrun-webview-host)
    else
        while IFS='=' read -r k v; do
            [[ "$k" == "dmrun-client" ]] && BINARY="$v"
        done < <(build_bins dmrun-client)
    fi
fi

if [[ -z "$BINARY" || ! -f "$BINARY" || ! -x "$BINARY" || "$(head -c 4 -- "$BINARY")" != $'\x7fELF' ]]; then
    echo "error: expected a valid Linux dmrun-client ELF executable, got: ${BINARY:-<empty>}" >&2
    exit 1
fi
if [[ -n "$WEBVIEW_HOST_BINARY" ]]; then
    if [[ ! -f "$WEBVIEW_HOST_BINARY" || ! -x "$WEBVIEW_HOST_BINARY" || "$(head -c 4 -- "$WEBVIEW_HOST_BINARY")" != $'\x7fELF' ]]; then
        echo "error: expected a valid Linux dmrun-webview-host ELF executable, got: ${WEBVIEW_HOST_BINARY}" >&2
        exit 1
    fi
fi

# Resolve optional local DMRun engine (bin/dmrun): enabled by default when present or --build-engine.
ENGINE_BINARY=""
if (( WITH_ENGINE )); then
    if [[ -n "$PREBUILT_ENGINE" ]]; then
        ENGINE_BINARY=$(realpath -e -- "$PREBUILT_ENGINE")
        if [[ ! -f "$ENGINE_BINARY" || ! -x "$ENGINE_BINARY" || "$(head -c 4 -- "$ENGINE_BINARY")" != $'\x7fELF' ]]; then
            echo "error: --prebuilt-engine must be a valid Linux ELF executable, got: $ENGINE_BINARY" >&2
            exit 1
        fi
    elif (( BUILD_ENGINE )); then
        SERVER_MANIFEST="$ROOT/server/Cargo.toml"
        if [[ ! -f "$SERVER_MANIFEST" ]]; then
            echo "error: missing server manifest for --build-engine: $SERVER_MANIFEST" >&2
            exit 1
        fi
        engine_cargo_args=(build)
        if [[ -f "$ROOT/Cargo.lock" ]]; then
            engine_cargo_args+=(--locked)
        fi
        engine_cargo_args+=(
            --manifest-path "$SERVER_MANIFEST"
            --profile "$PROFILE"
            --bin dmrun
            --message-format=json-render-diagnostics
        )
        engine_build_env=()
        if (( EXPLICIT_TARGET_DIR )); then
            engine_build_env+=(CARGO_TARGET_DIR="$TARGET_DIR")
        fi
        ENGINE_BINARY=$(
            env "${engine_build_env[@]}" cargo "${engine_cargo_args[@]}" |
            python3 -c '
import json, sys
exe_out = ""
for line in sys.stdin:
    line = line.strip()
    if not line or not line.startswith("{"):
        continue
    msg = json.loads(line)
    if msg.get("reason") == "compiler-message":
        rendered = (msg.get("message") or {}).get("rendered") or ""
        if rendered:
            print(rendered, file=sys.stderr, end="")
    elif msg.get("reason") == "compiler-artifact":
        target = msg.get("target") or {}
        if target.get("name") == "dmrun" and msg.get("executable"):
            exe_out = msg["executable"]
if exe_out:
    print(exe_out)
'
        )
        if [[ -z "$ENGINE_BINARY" || ! -f "$ENGINE_BINARY" || ! -x "$ENGINE_BINARY" || "$(head -c 4 -- "$ENGINE_BINARY")" != $'\x7fELF' ]]; then
            echo "error: cargo build dmrun did not produce a valid Linux ELF executable" >&2
            exit 1
        fi
    else
        for cand in \
            "$(dirname -- "$BINARY")/dmrun" \
            "$ROOT/target/$PROFILE/dmrun" \
            "$ROOT/server/target/$PROFILE/dmrun" \
            "$ROOT/target/release/dmrun" \
            "$ROOT/server/target/release/dmrun" \
            "$ROOT/target/fast-release/dmrun" \
            "$ROOT/server/target/fast-release/dmrun"
        do
            if [[ -f "$cand" && -x "$cand" && "$(head -c 4 -- "$cand")" == $'\x7fELF' ]]; then
                ENGINE_BINARY=$(realpath -e -- "$cand")
                break
            fi
        done
        if [[ -z "$ENGINE_BINARY" ]]; then
            echo "[package-client-linux] note: dmrun engine binary not found; skipping bin/dmrun (pass --prebuilt-engine <path> or --build-engine to bundle)" >&2
        fi
    fi
fi

# Resolve optional Studio web UI bundle (studio/dist/).
STUDIO_SRC=""
if (( ! NO_STUDIO )); then
    cand_studio="${STUDIO_DIST_ARG:-$ROOT/studio/dist}"
    if [[ -f "$cand_studio/index.html" ]]; then
        STUDIO_SRC=$(realpath -e -- "$cand_studio")
    elif [[ -n "$STUDIO_DIST_ARG" ]]; then
        echo "error: --studio-dist is missing index.html: $STUDIO_DIST_ARG" >&2
        exit 1
    fi
fi

# Validate optional launcher-presets.json before staging.
RESOLVED_PRESETS=""
if [[ -n "$PRESETS_FILE" ]]; then
    if [[ ! -f "$PRESETS_FILE" ]]; then
        echo "error: --presets-file not found: $PRESETS_FILE" >&2
        exit 1
    fi
    RESOLVED_PRESETS=$(realpath -e -- "$PRESETS_FILE")
    python3 -c 'import json, sys; json.load(open(sys.argv[1], encoding="utf-8"))' "$RESOLVED_PRESETS"
fi

HERO_PNG="$CLIENT_DIR/assets/hero-station.png"
ICON_PNG="$CLIENT_DIR/assets/app-icon.png"
for asset in "$HERO_PNG" "$ICON_PNG"; do
    if [[ ! -f "$asset" ]]; then
        echo "error: required client asset missing: $asset" >&2
        exit 1
    fi
done

WORK=$(mktemp -d)
PENDING_TAR=""
cleanup() {
    [[ -n "$PENDING_TAR" ]] && rm -f -- "$PENDING_TAR"
    rm -rf -- "$WORK"
}
trap cleanup EXIT

STAGE="$WORK/$PKG_NAME"
mkdir -p \
    "$STAGE/bin/assets" \
    "$STAGE/share/applications" \
    "$STAGE/share/icons/hicolor/1024x1024/apps"

install -m 0755 -- "$BINARY" "$STAGE/bin/dmrun-client"
if [[ -n "$WEBVIEW_HOST_BINARY" ]]; then
    install -m 0755 -- "$WEBVIEW_HOST_BINARY" "$STAGE/bin/dmrun-webview-host"
fi
if [[ -n "$ENGINE_BINARY" ]]; then
    install -m 0755 -- "$ENGINE_BINARY" "$STAGE/bin/dmrun"
    if (( ! NO_STRIP )); then
        STRIP_BIN=$(command -v strip 2>/dev/null || command -v llvm-strip 2>/dev/null || true)
        if [[ -z "$STRIP_BIN" ]]; then
            for cand in /nix/store/*-binutils-*/bin/strip /nix/store/*-llvm-*/bin/llvm-strip; do
                if [[ -x "$cand" ]]; then
                    STRIP_BIN="$cand"
                    break
                fi
            done
        fi
        if [[ -n "$STRIP_BIN" ]]; then
            "$STRIP_BIN" "$STAGE/bin/dmrun" 2>/dev/null || true
        fi
    fi
    ENGINE_STAGED_BYTES=$(stat -c %s -- "$STAGE/bin/dmrun")
    echo "[package-client-linux] bundled dmrun engine into bin/dmrun (${ENGINE_STAGED_BYTES} bytes)"
fi
install -m 0644 -- "$HERO_PNG" "$STAGE/bin/assets/hero-station.png"
install -m 0644 -- "$ICON_PNG" "$STAGE/bin/assets/app-icon.png"
install -m 0644 -- "$ICON_PNG" "$STAGE/share/icons/hicolor/1024x1024/apps/dmrun-client.png"

# Bundle built Native Shell web UI (client/dist/native-shell) when present so portable packs work offline.
NATIVE_SHELL_DIST="$ROOT/client/dist/native-shell"
if [[ -f "$NATIVE_SHELL_DIST/index.html" && -f "$NATIVE_SHELL_DIST/app.js" && -f "$NATIVE_SHELL_DIST/style.css" ]]; then
    mkdir -p "$STAGE/bin/assets/native-shell"
    cp -a -- "$NATIVE_SHELL_DIST/." "$STAGE/bin/assets/native-shell/"
    echo "[package-client-linux] bundled client/dist/native-shell into bin/assets/native-shell/"
fi

# Bundle Studio web UI (studio/dist/) when present so Studio works out of the box.
if [[ -n "$STUDIO_SRC" ]]; then
    mkdir -p "$STAGE/studio/dist"
    cp -a -- "$STUDIO_SRC/." "$STAGE/studio/dist/"
    echo "[package-client-linux] bundled studio/dist into studio/dist/"
fi

# Bundle optional community/test launcher presets when provided via --presets-file.
if [[ -n "$RESOLVED_PRESETS" ]]; then
    install -m 0644 -- "$RESOLVED_PRESETS" "$STAGE/launcher-presets.json"
    echo "[package-client-linux] bundled launcher presets into launcher-presets.json"
fi

# Smoke-check legacy companion binary only when bundled.
if [[ -x "$STAGE/bin/dmrun-webview-host" ]]; then
    WEBVIEW_CHECK_JSON=$("$STAGE/bin/dmrun-webview-host" --check)
    python3 - "$WEBVIEW_CHECK_JSON" <<'PY'
import json, sys
caps = json.loads(sys.argv[1])
if caps.get("binary") != "dmrun-webview-host":
    sys.exit(f"unexpected dmrun-webview-host --check output: {caps}")
print(f"[package-client-linux] webview_host_check backend={caps.get('backend')!r} compiled={caps.get('webview_compiled')}")
PY
fi

cat > "$STAGE/run-dmrun-client.sh" <<'EOF'
#!/usr/bin/env bash
# Portable launcher for DMRun Native Desktop Client (Linux).
#
# Automatically uses the active GPU:
# - Enables NVIDIA Vulkan Prime offload ONLY when an NVIDIA ICD AND an active
#   host NVIDIA GPU bound to the `nvidia` kernel driver (/dev/nvidiactl +
#   /dev/nvidia[0-9]* + non-empty /proc/driver/nvidia/gpus/) are detected,
#   and never overrides an explicit VK_DRIVER_FILES / VK_ICD_FILENAMES.
# - Otherwise uses integrated / default Vulkan & OpenGL GPUs (Intel / AMD Mesa)
#   seamlessly (including VFIO passthrough hosts where dGPU is bound to vfio-pci).
#
# Usage:
#   ./run-dmrun-client.sh [LAUNCHER_FLAGS] [ADDRESS] [CLIENT_OPTIONS...]
#
# Launcher flags:
#   --nvidia        Force NVIDIA Prime Vulkan offload environment variables
#   --no-nvidia     Disable NVIDIA Prime offload (prefer integrated/default GPU)
#   --igpu          Alias for --no-nvidia (use integrated Intel/AMD GPU)
#   --gi            Shortcut for --radiance-cascades (2D Radiance Cascades GI)
#   --bin-view      Enable DMRB v1 binary view wire protocol (DMRUN_VIEW_BIN=1)
#
# Examples:
#   ./run-dmrun-client.sh
#   ./run-dmrun-client.sh --igpu
#   ./run-dmrun-client.sh https://ss13.example.com/
#   ./run-dmrun-client.sh --nvidia --radiance-cascades http://127.0.0.1:8380/

set -euo pipefail

SCRIPT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
BIN="$SCRIPT_DIR/bin/dmrun-client"
WEBVIEW_HOST_BIN="$SCRIPT_DIR/bin/dmrun-webview-host"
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

if [[ ! -x "$BIN" ]]; then
    echo "error: dmrun-client binary not found at $BIN" >&2
    exit 1
fi

NVIDIA_MODE="auto"
LEGACY_WINIT=0
CLIENT_ARGS=()

for arg in "$@"; do
    case "$arg" in
        --nvidia)
            NVIDIA_MODE="on"
            ;;
        --no-nvidia|--igpu)
            NVIDIA_MODE="off"
            ;;
        --gi)
            CLIENT_ARGS+=(--radiance-cascades)
            ;;
        --bin-view)
            export DMRUN_VIEW_BIN=1
            ;;
        --legacy-winit)
            LEGACY_WINIT=1
            CLIENT_ARGS+=("$arg")
            ;;
        *)
            CLIENT_ARGS+=("$arg")
            ;;
    esac
done

# Only expose the legacy companion binary when explicitly opting into legacy mode.
if (( LEGACY_WINIT )) || [[ "${DMRUN_LEGACY_WEBVIEW_HOST:-0}" == "1" ]]; then
    if [[ -z "${DMRUN_WEBVIEW_HOST:-}" && -x "$WEBVIEW_HOST_BIN" ]]; then
        export DMRUN_WEBVIEW_HOST="$WEBVIEW_HOST_BIN"
    fi
fi

# On NixOS, dynamically dlopen'd graphics libraries (libvulkan.so.1, libEGL.so.1,
# libGL.so.1, Wayland/X11/xkbcommon) live under /run/opengl-driver/lib and /nix/store
# rather than /usr/lib. Auto-append 64-bit directories so wgpu/winit launch cleanly
# on both Vulkan and OpenGL/GLES fallback without manual LD_LIBRARY_PATH.
if [[ -d /run/opengl-driver/lib ]]; then
    _nix_extra=()
    _add_nix_lib_dir() {
        local d="$1"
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
        export LD_LIBRARY_PATH="${_joined}${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
    fi
fi

detect_nvidia_icd() {
    local cand
    for cand in \
        "/run/opengl-driver/share/vulkan/icd.d/nvidia_icd.json" \
        "/usr/share/vulkan/icd.d/nvidia_icd.json" \
        "/etc/vulkan/icd.d/nvidia_icd.json"
    do
        if [[ -r "$cand" ]]; then
            printf '%s\n' "$cand"
            return 0
        fi
    done
    return 1
}

detect_mesa_igpu_icds() {
    local dir pat cand found=()
    for dir in \
        "/run/opengl-driver/share/vulkan/icd.d" \
        "/usr/share/vulkan/icd.d" \
        "/etc/vulkan/icd.d"
    do
        [[ -d "$dir" ]] || continue
        for pat in \
            intel_icd*.json \
            intel_hasvk_icd*.json \
            radeon_icd*.json \
            panfrost_icd*.json \
            asahi_icd*.json \
            freedreno_icd*.json \
            broadcom_icd*.json \
            nouveau_icd*.json
        do
            for cand in "$dir"/$pat; do
                if [[ -r "$cand" ]]; then
                    found+=("$cand")
                fi
            done
        done
    done
    if (( ${#found[@]} > 0 )); then
        (IFS=:; printf '%s\n' "${found[*]}")
        return 0
    fi
    return 1
}

has_active_nvidia_gpu() {
    # Require an actual GPU bound to the host `nvidia` kernel driver.
    # On VFIO passthrough hosts, /dev/nvidiactl and /dev/nvidia0 may still exist
    # while /proc/driver/nvidia/gpus/ is empty because the dGPU is bound to vfio-pci.
    [[ -e /dev/nvidiactl && -d /proc/driver/nvidia/gpus ]] || return 1
    compgen -G '/dev/nvidia[0-9]*' >/dev/null || return 1
    compgen -G '/proc/driver/nvidia/gpus/*' >/dev/null || return 1
    return 0
}

enable_nvidia_prime() {
    local icd="$1"
    export __NV_PRIME_RENDER_OFFLOAD=1
    export __GLX_VENDOR_LIBRARY_NAME=nvidia
    export __VK_LAYER_NV_optimus=NVIDIA_only
    if [[ -n "$icd" ]]; then
        export VK_DRIVER_FILES="$icd"
        export VK_ICD_FILENAMES="$icd"
    fi
}

disable_nvidia_prime() {
    unset __NV_PRIME_RENDER_OFFLOAD
    if [[ "${__GLX_VENDOR_LIBRARY_NAME:-}" == "nvidia" ]]; then
        unset __GLX_VENDOR_LIBRARY_NAME
    fi
    if [[ "${__VK_LAYER_NV_optimus:-}" == "NVIDIA_only" ]]; then
        unset __VK_LAYER_NV_optimus
    fi
    if [[ "${VK_DRIVER_FILES:-}" == *nvidia_icd* ]]; then
        unset VK_DRIVER_FILES
    fi
    if [[ "${VK_ICD_FILENAMES:-}" == *nvidia_icd* ]]; then
        unset VK_ICD_FILENAMES
    fi
    if [[ -z "${VK_DRIVER_FILES:-}" && -z "${VK_ICD_FILENAMES:-}" ]]; then
        local mesa_icds=""
        if mesa_icds=$(detect_mesa_igpu_icds); then
            export VK_DRIVER_FILES="$mesa_icds"
        fi
    fi
}

if [[ "$NVIDIA_MODE" == "on" ]]; then
    NVIDIA_ICD=$(detect_nvidia_icd || true)
    enable_nvidia_prime "$NVIDIA_ICD"
elif [[ "$NVIDIA_MODE" == "off" ]]; then
    disable_nvidia_prime
elif [[ "$NVIDIA_MODE" == "auto" ]]; then
    if [[ "${DMRUN_FORCE_NVIDIA:-0}" == "1" ]]; then
        NVIDIA_ICD=$(detect_nvidia_icd || true)
        enable_nvidia_prime "$NVIDIA_ICD"
    elif [[ -z "${VK_DRIVER_FILES:-}" && -z "${VK_ICD_FILENAMES:-}" ]]; then
        if has_active_nvidia_gpu && NVIDIA_ICD=$(detect_nvidia_icd); then
            enable_nvidia_prime "$NVIDIA_ICD"
        elif [[ "${__VK_LAYER_NV_optimus:-}" == "NVIDIA_only" ]]; then
            # Do not let a stale NVIDIA_only layer variable hide Mesa iGPU ICDs.
            unset __VK_LAYER_NV_optimus
        fi
    fi
fi

exec "$BIN" "${CLIENT_ARGS[@]}"
EOF
chmod 0755 "$STAGE/run-dmrun-client.sh"

cat > "$STAGE/share/applications/dmrun-client.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Version=1.0
Name=DMRun Client
Name[zh_CN]=DMRun 客户端
GenericName=Space Station 13 Client
GenericName[zh_CN]=13 号空间站客户端
Comment=Cross-platform Vulkan / wgpu desktop client for DMRun & SS13
Comment[zh_CN]=DMRun / SS13 跨平台桌面客户端（支持 dmrun:// 与 dmruns:// 协议）
# For portable installs, copy this file to ~/.local/share/applications/ and set
# Exec=/path/to/dmrun-client-linux-x86_64/run-dmrun-client.sh %u
Exec=dmrun-client %u
Icon=dmrun-client
Terminal=false
Categories=Game;
Keywords=SS13;Space Station 13;BYOND;DMRun;
MimeType=x-scheme-handler/dmrun;x-scheme-handler/dmruns;
StartupNotify=true
StartupWMClass=dmrun-client
EOF
chmod 0644 "$STAGE/share/applications/dmrun-client.desktop"

cat > "$STAGE/README.txt" <<EOF
DMRun Client v${PKG_VERSION} (Linux ${ARCH})
===========================================================

[中文快速上手]
1. 校验完整性:
   sha256sum -c SHA256SUMS

2. 启动客户端 (推荐使用便携启动脚本，自动识别可用独显或 Intel/AMD 核显):
   ./run-dmrun-client.sh
   ./run-dmrun-client.sh https://your-dmrun-server.example.com/
   ./run-dmrun-client.sh --radiance-cascades http://127.0.0.1:8380/

3. 本地引擎与工坊（如随包提供）:
   bin/dmrun 与 studio/dist/ 位于安装目录内，客户端启动后自动识别。

4. 显式控制 GPU / 2D 全局光照:
   --nvidia             强制启用 NVIDIA Vulkan Prime 独显卸载
   --no-nvidia / --igpu 禁用 NVIDIA 独显卸载，优先使用核显 (Intel/AMD Mesa Vulkan/OpenGL)
   --radiance-cascades  启动时开启 2D Radiance Cascades GI (运行中按 F8 切换)

5. 安装到用户桌面菜单 (可选):
   mkdir -p ~/.local/share/applications ~/.local/share/icons/hicolor/1024x1024/apps
   cp share/icons/hicolor/1024x1024/apps/dmrun-client.png ~/.local/share/icons/hicolor/1024x1024/apps/
   sed "s|Exec=dmrun-client %u|Exec=\$(pwd)/run-dmrun-client.sh %u|" \\
       share/applications/dmrun-client.desktop > ~/.local/share/applications/dmrun-client.desktop

[English Quick Start]
1. Verify checksums:
   sha256sum -c SHA256SUMS

2. Launch (auto-detects active host NVIDIA dGPU or Intel/AMD iGPU):
   ./run-dmrun-client.sh [ADDRESS] [--nvidia|--no-nvidia|--igpu] [--radiance-cascades]

3. Local Engine & Studio (when bundled):
   bin/dmrun and studio/dist/ are auto-discovered by the launcher.

4. Direct binary invocation:
   ./bin/dmrun-client --version
   ./bin/dmrun-client --help

Build metadata: see manifest.json
EOF
chmod 0644 "$STAGE/README.txt"

GIT_COMMIT=$(git -C "$ROOT" rev-parse HEAD 2>/dev/null || echo "unknown")
GIT_SHORT=$(git -C "$ROOT" rev-parse --short HEAD 2>/dev/null || echo "unknown")
GIT_DIRTY=0
if git -C "$ROOT" status --porcelain --untracked-files=no 2>/dev/null | grep -q .; then
    GIT_DIRTY=1
fi
RUSTC_VERSION=$(rustc --version 2>/dev/null || echo "unknown")

python3 - "$STAGE" "$PKG_VERSION" "$ARCH" "$PROFILE" "$RESOLVED_FEATURES" "$GIT_COMMIT" "$GIT_SHORT" "$GIT_DIRTY" "$RUSTC_VERSION" <<'PY'
import datetime, hashlib, json, os, sys

stage, version, arch, profile, features_csv, git_commit, git_short, git_dirty, rustc_ver = sys.argv[1:]
features = [f.strip() for f in features_csv.split(",") if f.strip()]

files = []
binary_size = 0
webview_host_size = 0
engine_size = 0
has_studio_dist = os.path.isfile(os.path.join(stage, "studio", "dist", "index.html"))
has_presets = os.path.isfile(os.path.join(stage, "launcher-presets.json"))
for dirpath, dirnames, filenames in os.walk(stage):
    dirnames.sort()
    for name in sorted(filenames):
        full = os.path.join(dirpath, name)
        rel = os.path.relpath(full, stage).replace(os.sep, "/")
        if rel in ("manifest.json", "SHA256SUMS"):
            continue
        h = hashlib.sha256()
        with open(full, "rb") as fh:
            for chunk in iter(lambda: fh.read(65536), b""):
                h.update(chunk)
        size = os.path.getsize(full)
        if rel == "bin/dmrun-client":
            binary_size = size
        elif rel == "bin/dmrun-webview-host":
            webview_host_size = size
        elif rel == "bin/dmrun":
            engine_size = size
        files.append({
            "path": rel,
            "size_bytes": size,
            "sha256": h.hexdigest(),
        })

files.sort(key=lambda item: item["path"])

manifest = {
    "schema_version": 2,
    "package": "dmrun-client",
    "version": version,
    "platform": "linux",
    "arch": arch,
    "git_commit": git_commit,
    "git_short": git_short,
    "git_dirty": bool(int(git_dirty)),
    "built_at_utc": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    "profile": profile,
    "features": features,
    "rustc_version": rustc_ver,
    "binary_path": "bin/dmrun-client",
    "binary_size_bytes": binary_size,
    "webview_host_path": "bin/dmrun-webview-host" if webview_host_size else None,
    "webview_host_size_bytes": webview_host_size,
    "engine_bundled": engine_size > 0,
    "engine_path": "bin/dmrun" if engine_size else None,
    "engine_size_bytes": engine_size,
    "studio_dist_bundled": has_studio_dist,
    "presets_bundled": has_presets,
    "files": files,
}

manifest_path = os.path.join(stage, "manifest.json")
with open(manifest_path, "w", encoding="utf-8", newline="\n") as fh:
    json.dump(manifest, fh, indent=2)
    fh.write("\n")
PY
chmod 0644 "$STAGE/manifest.json"

(
    cd -- "$STAGE"
    LC_ALL=C find . -type f ! -name 'SHA256SUMS' -printf '%P\n' \
        | LC_ALL=C sort \
        | xargs -r sha256sum -- \
        > "$STAGE/SHA256SUMS"
)
chmod 0644 "$STAGE/SHA256SUMS"

# Verify staged SHA256SUMS before publishing outputs.
(cd -- "$STAGE" && sha256sum -c --quiet SHA256SUMS)

mkdir -p -- "$OUT_DIR"

# Atomically refresh portable directory.
PORTABLE_TMP=$(mktemp -d -- "$OUT_DIR/.${PKG_NAME}.stage.XXXXXXXX")
cp -a -- "$STAGE/." "$PORTABLE_TMP/"
rm -rf -- "$PORTABLE_DIR"
mv -- "$PORTABLE_TMP" "$PORTABLE_DIR"

# Atomically create portable .tar.gz with archive root containing bin/, run-dmrun-client.sh, etc.
PENDING_TAR=$(mktemp -- "$OUT_DIR/.${PKG_NAME}.tar.gz.XXXXXXXX")
TAR_FLAGS=()
if tar --version 2>/dev/null | grep -qi 'GNU tar'; then
    TAR_FLAGS+=(--sort=name --owner=0 --group=0 --numeric-owner)
fi
TAR_ITEMS=(
    bin
    run-dmrun-client.sh
    share
    README.txt
    manifest.json
    SHA256SUMS
)
[[ -d "$STAGE/studio" ]] && TAR_ITEMS+=(studio)
[[ -f "$STAGE/launcher-presets.json" ]] && TAR_ITEMS+=(launcher-presets.json)

tar -C "$STAGE" "${TAR_FLAGS[@]}" -czf "$PENDING_TAR" -- "${TAR_ITEMS[@]}"
chmod 0644 -- "$PENDING_TAR"
mv -f -- "$PENDING_TAR" "$TARBALL"
PENDING_TAR=""

TARBALL_BYTES=$(stat -c %s -- "$TARBALL")
TARBALL_SHA256=$(sha256sum -- "$TARBALL" | awk '{print $1}')

echo "[package-client-linux] portable_dir=$PORTABLE_DIR"
echo "[package-client-linux] tarball=$TARBALL (${TARBALL_BYTES} bytes, sha256=${TARBALL_SHA256})"

if [[ -n "$PREV_EXE" ]]; then
    PREV_EXE_REAL=$(realpath -e -- "$PREV_EXE")
    if [[ ! -f "$PREV_EXE_REAL" ]]; then
        echo "error: --prev-exe / DMRUN_PREV_EXE not found: $PREV_EXE" >&2
        exit 1
    fi
    if [[ -z "$PREV_VERSION" ]]; then
        for cand_manifest in \
            "$(dirname -- "$PREV_EXE_REAL")/manifest.json" \
            "$(dirname -- "$PREV_EXE_REAL")/../manifest.json"
        do
            if [[ -f "$cand_manifest" ]]; then
                PREV_VERSION=$(python3 -c 'import json,sys; print((json.load(open(sys.argv[1], encoding="utf-8")).get("version") or "").strip())' "$cand_manifest" 2>/dev/null || true)
                [[ -n "$PREV_VERSION" ]] && break
            fi
        done
    fi
    PREV_VERSION="${PREV_VERSION#v}"
    PREV_VERSION="${PREV_VERSION#V}"
    if [[ -z "$PREV_VERSION" ]]; then
        echo "error: delta generation requires --prev-version (or DMRUN_PREV_VERSION, or manifest.json alongside --prev-exe)" >&2
        exit 2
    fi

    RESOLVED_DELTA_TOOL="$DELTA_TOOL"
    if [[ -z "$RESOLVED_DELTA_TOOL" ]]; then
        delta_cargo_args=(build)
        if [[ -f "$CLIENT_DIR/Cargo.lock" ]]; then
            delta_cargo_args+=(--locked)
        fi
        delta_cargo_args+=(
            --manifest-path "$MANIFEST_TOML"
            --no-default-features
            --profile fast-release
            --bin dmrun-delta
            --message-format=json-render-diagnostics
        )
        RESOLVED_DELTA_TOOL=$(
            CARGO_TARGET_DIR="$TARGET_DIR" cargo "${delta_cargo_args[@]}" |
            python3 -c '
import json, sys
exe = ""
for line in sys.stdin:
    line = line.strip()
    if not line or not line.startswith("{"):
        continue
    msg = json.loads(line)
    if msg.get("reason") == "compiler-message":
        rendered = (msg.get("message") or {}).get("rendered") or ""
        if rendered:
            print(rendered, file=sys.stderr, end="")
    elif msg.get("reason") == "compiler-artifact":
        target = msg.get("target") or {}
        if target.get("name") == "dmrun-delta" and msg.get("executable"):
            exe = msg["executable"]
if exe:
    print(exe)
'
        )
    fi
    if [[ -z "$RESOLVED_DELTA_TOOL" || ! -x "$RESOLVED_DELTA_TOOL" ]]; then
        echo "error: failed to locate or build dmrun-delta binary" >&2
        exit 1
    fi

    DELTA_TARGET_DIR=$(realpath -m -- "${DELTA_OUT_DIR:-$OUT_DIR}")
    mkdir -p -- "$DELTA_TARGET_DIR"
    PATCH_NAME="dmrun-client-linux-${ARCH}-${PREV_VERSION}-to-${PKG_VERSION}.dmrpatch"
    PATCH_PATH="$DELTA_TARGET_DIR/$PATCH_NAME"
    PATCH_META_PATH="${PATCH_PATH}.json"

    DELTA_JSON=$("$RESOLVED_DELTA_TOOL" create "$PREV_EXE_REAL" "$PORTABLE_DIR/bin/dmrun-client" "$PATCH_PATH")
    python3 - "$DELTA_JSON" "$PATCH_META_PATH" "$ARCH" "$PREV_VERSION" "$PKG_VERSION" "$PATCH_NAME" <<'PY'
import json, sys
meta = json.loads(sys.argv[1])
out_path, arch, from_ver, to_ver, fname = sys.argv[2:7]
sidecar = {
    "platform": "linux",
    "arch": arch,
    "from_version": from_ver,
    "to_version": to_ver,
    "from_sha256": meta["from_sha256"],
    "to_sha256": meta["to_sha256"],
    "patch_sha256": meta["patch_sha256"],
    "size": int(meta["size"]),
    "filename": fname,
    "format": meta["format"],
    "codec": meta["codec"],
    "savings_pct": meta["savings_pct"],
}
with open(out_path, "w", encoding="utf-8", newline="\n") as fh:
    json.dump(sidecar, fh, indent=2)
    fh.write("\n")
print(f"[package-client-linux] delta={out_path[:-5]} ({sidecar['size']} bytes, -{sidecar['savings_pct']}%, sha256={sidecar['patch_sha256']})")
print(f"[package-client-linux] delta_meta={out_path}")
PY
fi
