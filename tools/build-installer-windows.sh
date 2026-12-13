#!/usr/bin/env bash
# Compile the Windows x86_64 One-Click NSIS Installer (DMRun-Client-Setup-x86_64.exe)
# directly on Linux (including NixOS via `nix-shell -p nsis`) from a staged Windows payload.
#
# Usage:
#   tools/build-installer-windows.sh [--stage-dir <dir> | --zip <file.zip>] \
#       [--out-dir dist/installers] [--out-name DMRun-Client-Setup-x86_64.exe] \
#       [--engine-exe <dmrun.exe>] [--studio-dist <dir>] [--presets-file <json>] \
#       [--version <semver>] [--makensis <path>]
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd -- "$SCRIPT_DIR/.." && pwd)"
NSI_DIR="$SCRIPT_DIR/installers/windows"
NSI_SCRIPT="$NSI_DIR/dmrun-client.nsi"
MAKE_ICO_PY="$NSI_DIR/make_ico.py"
DEFAULT_ICO="$NSI_DIR/dmrun-client.ico"
APP_ICON_PNG="$ROOT_DIR/native-client/assets/app-icon.png"
CARGO_TOML="$ROOT_DIR/native-client/Cargo.toml"

STAGE_DIR=""
ZIP_PATH=""
OUT_DIR="$ROOT_DIR/dist/installers"
OUT_NAME="DMRun-Client-Setup-x86_64.exe"
APP_VERSION=""
MAKENSIS_BIN=""
ENGINE_EXE=""
STUDIO_DIST_DIR=""
NO_STUDIO=0
PRESETS_FILE=""

usage() {
  cat <<'EOF'
Build Windows x86_64 One-Click NSIS Installer on Linux/NixOS

Usage:
  tools/build-installer-windows.sh [OPTIONS]

Options:
  --stage-dir <dir>      Staged Windows payload directory
                         (default: dist/client-windows/dmrun-client-windows-x86_64)
  --zip <path>           Extract staged Windows payload from a portable .zip archive
  --out-dir <dir>        Output directory (default: dist/installers)
  --out-name <name>      Output filename (default: DMRun-Client-Setup-x86_64.exe)
  --engine-exe <path>    Optional Windows dmrun.exe override to bundle into SecEngine
  --studio-dist <dir>    Optional studio/dist directory override to bundle into SecEngine
                         (auto-uses <repo>/studio/dist when absent from stage dir)
  --no-studio            Do not auto-bundle <repo>/studio/dist when absent from stage dir
  --presets-file <path>  Optional launcher-presets.json file to bundle into $INSTDIR
  --version <semver>     Override package version (default: manifest.json or Cargo.toml)
  --makensis <path>      Explicit makensis binary (auto-uses PATH or nix-shell -p nsis)
  -h, --help             Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --stage-dir) STAGE_DIR="$2"; shift 2 ;;
    --zip) ZIP_PATH="$2"; shift 2 ;;
    --out-dir) OUT_DIR="$2"; shift 2 ;;
    --out-name) OUT_NAME="$2"; shift 2 ;;
    --engine-exe) ENGINE_EXE="$2"; shift 2 ;;
    --studio-dist) STUDIO_DIST_DIR="$2"; shift 2 ;;
    --no-studio) NO_STUDIO=1; shift ;;
    --presets-file) PRESETS_FILE="$2"; shift 2 ;;
    --version) APP_VERSION="$2"; shift 2 ;;
    --makensis) MAKENSIS_BIN="$2"; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    *) echo "[build-installer-windows] Unknown option: $1" >&2; usage >&2; exit 2 ;;
  esac
done

TMP_WORK=""
cleanup() {
  if [[ -n "$TMP_WORK" && -d "$TMP_WORK" ]]; then
    rm -rf "$TMP_WORK"
  fi
}
trap cleanup EXIT

if [[ -n "$ZIP_PATH" && -n "$STAGE_DIR" ]]; then
  echo "[build-installer-windows] ERROR: pass either --stage-dir or --zip, not both." >&2
  exit 2
fi

if [[ -n "$ZIP_PATH" ]]; then
  if [[ ! -f "$ZIP_PATH" ]]; then
    echo "[build-installer-windows] ERROR: zip archive not found: $ZIP_PATH" >&2
    exit 1
  fi
  TMP_WORK="$(mktemp -d)"
  python3 - "$ZIP_PATH" "$TMP_WORK/stage" <<'PY'
import sys, zipfile, pathlib
zpath, out_dir = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
out_dir.mkdir(parents=True, exist_ok=True)
with zipfile.ZipFile(zpath, "r") as zf:
    zf.extractall(out_dir)
PY
  if [[ -f "$TMP_WORK/stage/dmrun-client.exe" ]]; then
    STAGE_DIR="$TMP_WORK/stage"
  elif [[ -f "$TMP_WORK/stage/dmrun-client-windows-x86_64/dmrun-client.exe" ]]; then
    STAGE_DIR="$TMP_WORK/stage/dmrun-client-windows-x86_64"
  else
    echo "[build-installer-windows] ERROR: dmrun-client.exe not found inside $ZIP_PATH" >&2
    exit 1
  fi
elif [[ -z "$STAGE_DIR" ]]; then
  STAGE_DIR="$ROOT_DIR/dist/client-windows/dmrun-client-windows-x86_64"
fi

STAGE_DIR="$(cd -- "$STAGE_DIR" && pwd)"

# Verify required files exist in staged payload
for rel in \
  "dmrun-client.exe" \
  "assets/app-icon.png" \
  "assets/native-shell/index.html" \
  "assets/native-shell/app.js" \
  "assets/native-shell/style.css"; do
  if [[ ! -f "$STAGE_DIR/$rel" ]]; then
    echo "[build-installer-windows] ERROR: missing required payload file: $STAGE_DIR/$rel" >&2
    exit 1
  fi
done

# Resolve package version from staged manifest.json or native-client/Cargo.toml
if [[ -z "$APP_VERSION" ]]; then
  APP_VERSION="$(python3 - "$STAGE_DIR/manifest.json" "$CARGO_TOML" <<'PY'
import json, pathlib, re, sys
mjson, toml = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
if mjson.is_file():
    try:
        v = json.loads(mjson.read_text(encoding="utf-8")).get("version")
        if v:
            print(v)
            raise SystemExit(0)
    except Exception:
        pass
if toml.is_file():
    in_pkg = False
    for line in toml.read_text(encoding="utf-8").splitlines():
        s = line.strip()
        if s.startswith("["):
            in_pkg = (s == "[package]")
            continue
        if in_pkg:
            m = re.match(r'^version\s*=\s*"([^"]+)"', s)
            if m:
                print(m.group(1))
                raise SystemExit(0)
print("0.1.0")
PY
)"
fi

APP_VERSION_VI="$(python3 - "$APP_VERSION" <<'PY'
import sys
core = sys.argv[1].split("-", 1)[0].split("+", 1)[0]
parts = []
for tok in core.split("."):
    try:
        parts.append(str(int(tok)))
    except ValueError:
        parts.append("0")
while len(parts) < 4:
    parts.append("0")
print(".".join(parts[:4]))
PY
)"

# Ensure fresh multi-size dmrun-client.ico
ICON_FILE="$STAGE_DIR/dmrun-client.ico"
if [[ ! -f "$ICON_FILE" ]]; then
  SRC_PNG="$STAGE_DIR/assets/app-icon.png"
  [[ -f "$SRC_PNG" ]] || SRC_PNG="$APP_ICON_PNG"
  if [[ -f "$MAKE_ICO_PY" && -f "$SRC_PNG" ]]; then
    python3 "$MAKE_ICO_PY" "$SRC_PNG" "$ICON_FILE"
  elif [[ -f "$DEFAULT_ICO" ]]; then
    ICON_FILE="$DEFAULT_ICO"
  else
    echo "[build-installer-windows] ERROR: unable to generate or find dmrun-client.ico" >&2
    exit 1
  fi
fi

mkdir -p "$OUT_DIR"
OUT_DIR="$(cd -- "$OUT_DIR" && pwd)"
OUT_FILE="$OUT_DIR/$OUT_NAME"
TMP_OUT="$OUT_DIR/.${OUT_NAME}.tmp.$$"
trap 'rm -f "$TMP_OUT"; cleanup' EXIT

# Validate optional overrides and auto-supply repo studio/dist when missing from stage dir
EXTRA_NSIS_DEFS=()
if [[ -n "$ENGINE_EXE" ]]; then
  if [[ ! -f "$ENGINE_EXE" ]]; then
    echo "[build-installer-windows] ERROR: --engine-exe not found: $ENGINE_EXE" >&2
    exit 1
  fi
  ENGINE_EXE="$(realpath -e -- "$ENGINE_EXE")"
  EXTRA_NSIS_DEFS+=("-DENGINE_EXE=$ENGINE_EXE")
fi

if [[ -n "$STUDIO_DIST_DIR" ]]; then
  if [[ ! -f "$STUDIO_DIST_DIR/index.html" ]]; then
    echo "[build-installer-windows] ERROR: --studio-dist missing index.html: $STUDIO_DIST_DIR" >&2
    exit 1
  fi
  STUDIO_DIST_DIR="$(cd -- "$STUDIO_DIST_DIR" && pwd)"
  EXTRA_NSIS_DEFS+=("-DSTUDIO_DIST_DIR=$STUDIO_DIST_DIR")
elif (( ! NO_STUDIO )) && [[ ! -f "$STAGE_DIR/studio/dist/index.html" && -f "$ROOT_DIR/studio/dist/index.html" ]]; then
  STUDIO_DIST_DIR="$ROOT_DIR/studio/dist"
  EXTRA_NSIS_DEFS+=("-DSTUDIO_DIST_DIR=$STUDIO_DIST_DIR")
fi

if [[ -n "$PRESETS_FILE" ]]; then
  if [[ ! -f "$PRESETS_FILE" ]]; then
    echo "[build-installer-windows] ERROR: --presets-file not found: $PRESETS_FILE" >&2
    exit 1
  fi
  PRESETS_FILE="$(realpath -e -- "$PRESETS_FILE")"
  python3 -c 'import json, sys; json.load(open(sys.argv[1], encoding="utf-8"))' "$PRESETS_FILE"
  EXTRA_NSIS_DEFS+=("-DPRESETS_FILE=$PRESETS_FILE")
fi

HAS_ENGINE=0
[[ -n "$ENGINE_EXE" || -f "$STAGE_DIR/dmrun.exe" ]] && HAS_ENGINE=1
HAS_STUDIO=0
[[ -n "$STUDIO_DIST_DIR" || -f "$STAGE_DIR/studio/dist/index.html" ]] && HAS_STUDIO=1
HAS_PRESETS=0
[[ -n "$PRESETS_FILE" || -f "$STAGE_DIR/launcher-presets.json" ]] && HAS_PRESETS=1

run_makensis() {
  local args=(
    -INPUTCHARSET UTF8
    -V3
    -WX
    "-DHOST_SEP=/"
    "-DAPP_VERSION=$APP_VERSION"
    "-DAPP_VERSION_VI=$APP_VERSION_VI"
    "-DSTAGE_DIR=$STAGE_DIR"
    "-DICON_FILE=$ICON_FILE"
    "-DOUT_FILE=$TMP_OUT"
    "${EXTRA_NSIS_DEFS[@]+"${EXTRA_NSIS_DEFS[@]}"}"
    "$NSI_SCRIPT"
  )
  if [[ -n "$MAKENSIS_BIN" ]]; then
    "$MAKENSIS_BIN" "${args[@]}"
  elif command -v makensis >/dev/null 2>&1; then
    makensis "${args[@]}"
  elif command -v nix-shell >/dev/null 2>&1; then
    local quoted=""
    local a
    for a in "${args[@]}"; do
      quoted+=" $(printf '%q' "$a")"
    done
    nix-shell -p nsis --run "makensis$quoted"
  else
    echo "[build-installer-windows] ERROR: makensis not found and nix-shell unavailable." >&2
    exit 1
  fi
}

echo "[build-installer-windows] Compiling NSIS installer (v$APP_VERSION, engine=$HAS_ENGINE, studio=$HAS_STUDIO, presets=$HAS_PRESETS) from $STAGE_DIR..."
run_makensis

mv -f "$TMP_OUT" "$OUT_FILE"
SHA256="$(sha256sum "$OUT_FILE" | awk '{print $1}')"
SIZE_BYTES="$(stat -c%s "$OUT_FILE")"
printf '%s  %s\n' "$SHA256" "$OUT_NAME" > "${OUT_FILE}.sha256"

echo "[build-installer-windows] installer=$OUT_FILE (${SIZE_BYTES} bytes, sha256=${SHA256})"
