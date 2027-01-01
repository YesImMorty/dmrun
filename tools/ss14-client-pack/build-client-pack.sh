#!/usr/bin/env bash
# MIT License — Copyright (c) 2026 DMRun Contributors
#
# Reproducible static MIT OpenDreamClient content packager & deterministic wire
# schema extractor for DMRun's pure-Rust SS14/OpenDream protocol server (Route A).
#
# License boundary:
#   - RobustToolbox is cloned ONLY inside the temporary build workspace to compile
#     OpenDreamClient against Robust.Shared/Robust.Client APIs and extract the
#     deterministic wire schema.
#   - ZERO RobustToolbox binaries (Robust.*.dll, native libs, etc.) are ever
#     bundled into the packaged client zip or ACZ manifest. Official SS14.Launcher
#     downloads the RobustToolbox runtime for `engine_version` from Space Wizards'
#     CDN and loads only our MIT OpenDreamClient content zip.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PIN_FILE="${SCRIPT_DIR}/pin.json"
PATCHES_DIR="${SCRIPT_DIR}/patches"
OUT_DIR=""
SCHEMA_OUT=""
WORKDIR=""
CJK_FONT=""
KEEP_WORKDIR=0
AUTO_WORKDIR=0

usage() {
    cat <<'EOF'
Usage: build-client-pack.sh [options]

Options:
  --out <dir>          Output directory for Content.Client.zip, acz/ manifest dir,
                       and metadata.json (default: /tmp/ss14-client-pack-out)
  --schema-out <path>  Output path for deterministic wire schema JSON
                       (default: <script-dir>/schema/opendream_<engine_version>.json)
  --workdir <dir>      Temporary clone/build directory outside git
                       (default: auto-created under /tmp/ss14-pack-work.XXXXXX)
  --keep-workdir       Preserve --workdir after script finishes
  --cjk-font <path>    Optional .ttf or .otf CJK fallback font bundled as
                       Fonts/CJK-Fallback.<ext> (e.g. SIL OFL-1.1 Fusion Pixel
                       or Noto Sans SC)
  --pin <path>         Path to pin.json (default: <script-dir>/pin.json)
  -h, --help           Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --out)
            [[ $# -ge 2 ]] || { echo "Error: --out requires a value" >&2; exit 2; }
            OUT_DIR="$2"
            shift 2
            ;;
        --schema-out)
            [[ $# -ge 2 ]] || { echo "Error: --schema-out requires a value" >&2; exit 2; }
            SCHEMA_OUT="$2"
            shift 2
            ;;
        --workdir)
            [[ $# -ge 2 ]] || { echo "Error: --workdir requires a value" >&2; exit 2; }
            WORKDIR="$2"
            shift 2
            ;;
        --keep-workdir)
            KEEP_WORKDIR=1
            shift
            ;;
        --cjk-font)
            [[ $# -ge 2 ]] || { echo "Error: --cjk-font requires a value" >&2; exit 2; }
            CJK_FONT="$2"
            shift 2
            ;;
        --pin)
            [[ $# -ge 2 ]] || { echo "Error: --pin requires a value" >&2; exit 2; }
            PIN_FILE="$2"
            shift 2
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "Error: unknown argument: $1" >&2
            usage >&2
            exit 2
            ;;
    esac
done

for tool in git dotnet python3; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "Error: required tool '$tool' not found in PATH." >&2
        exit 1
    fi
done

if [[ ! -f "$PIN_FILE" ]]; then
    echo "Error: pin file not found: $PIN_FILE" >&2
    exit 1
fi

if [[ -n "$CJK_FONT" ]]; then
    if [[ ! -f "$CJK_FONT" ]]; then
        echo "Error: --cjk-font file not found: $CJK_FONT" >&2
        exit 1
    fi
    CJK_FONT_LOWER="${CJK_FONT,,}"
    if [[ "$CJK_FONT_LOWER" != *.ttf && "$CJK_FONT_LOWER" != *.otf ]]; then
        echo "Error: --cjk-font must be a .ttf or .otf file: $CJK_FONT" >&2
        exit 2
    fi
fi

# Read pinned coordinates from pin.json.
eval "$(python3 - "$PIN_FILE" <<'PYEOF'
import json, shlex, sys
with open(sys.argv[1], "r", encoding="utf-8") as f:
    pin = json.load(f)
for k, var in [
    ("fork_id", "FORK_ID"),
    ("engine_version", "ENGINE_VERSION"),
    ("opendream_repo", "OPENDREAM_REPO"),
    ("opendream_commit", "OPENDREAM_COMMIT"),
    ("robust_toolbox_commit", "ROBUST_COMMIT"),
]:
    print(f"{var}={shlex.quote(str(pin[k]))}")
assemblies = ",".join(pin["content_assemblies"])
print(f"CONTENT_ASSEMBLIES={shlex.quote(assemblies)}")
PYEOF
)"

if [[ -z "$OUT_DIR" ]]; then
    OUT_DIR="${TMPDIR:-/tmp}/ss14-client-pack-out"
fi
if [[ -z "$SCHEMA_OUT" ]]; then
    SCHEMA_OUT="${SCRIPT_DIR}/schema/opendream_${ENGINE_VERSION}.json"
fi
if [[ -z "$WORKDIR" ]]; then
    WORKDIR="$(mktemp -d "${TMPDIR:-/tmp}/ss14-pack-work.XXXXXX")"
    AUTO_WORKDIR=1
else
    mkdir -p "$WORKDIR"
fi

cleanup() {
    if [[ "$KEEP_WORKDIR" -eq 0 ]]; then
        if [[ "$AUTO_WORKDIR" -eq 1 ]] || [[ -n "$WORKDIR" && "$WORKDIR" != "/" ]]; then
            rm -rf "$WORKDIR"
        fi
    else
        echo "[ss14-pack] Keeping workdir: $WORKDIR"
    fi
}
trap cleanup EXIT

echo "[ss14-pack] Fork ID            : $FORK_ID"
echo "[ss14-pack] Engine version     : $ENGINE_VERSION"
echo "[ss14-pack] OpenDream commit   : $OPENDREAM_COMMIT"
echo "[ss14-pack] RobustToolbox pin  : $ROBUST_COMMIT"
echo "[ss14-pack] Workdir            : $WORKDIR"
echo "[ss14-pack] Package output dir : $OUT_DIR"
echo "[ss14-pack] Schema output path : $SCHEMA_OUT"
echo "[ss14-pack] CJK fallback font  : ${CJK_FONT:-<none>}"

OPENDREAM_DIR="${WORKDIR}/OpenDream"

# 1. Clone or verify OpenDream at exact pinned commit + RobustToolbox submodules.
if [[ -d "${OPENDREAM_DIR}/.git" ]]; then
    CURRENT_HEAD="$(git -C "$OPENDREAM_DIR" rev-parse HEAD)"
    if [[ "$CURRENT_HEAD" != "$OPENDREAM_COMMIT" ]]; then
        echo "[ss14-pack] Existing checkout HEAD ($CURRENT_HEAD) != pinned ($OPENDREAM_COMMIT); resetting..."
        rm -rf "$OPENDREAM_DIR"
    else
        echo "[ss14-pack] Reusing existing OpenDream checkout at pinned commit $OPENDREAM_COMMIT"
    fi
fi

if [[ ! -d "${OPENDREAM_DIR}/.git" ]]; then
    echo "[ss14-pack] Fetching OpenDream at pinned commit $OPENDREAM_COMMIT..."
    mkdir -p "$OPENDREAM_DIR"
    git -C "$OPENDREAM_DIR" init -q
    git -C "$OPENDREAM_DIR" remote add origin "$OPENDREAM_REPO"
    if git -C "$OPENDREAM_DIR" fetch --depth 1 origin "$OPENDREAM_COMMIT" 2>/dev/null; then
        git -C "$OPENDREAM_DIR" checkout -q --detach FETCH_HEAD
    else
        echo "[ss14-pack] Shallow commit fetch unsupported by remote; falling back to full clone..."
        rm -rf "$OPENDREAM_DIR"
        git clone "$OPENDREAM_REPO" "$OPENDREAM_DIR"
        git -C "$OPENDREAM_DIR" checkout -q --detach "$OPENDREAM_COMMIT"
    fi
fi

ACTUAL_OD_HEAD="$(git -C "$OPENDREAM_DIR" rev-parse HEAD)"
if [[ "$ACTUAL_OD_HEAD" != "$OPENDREAM_COMMIT" ]]; then
    echo "Error: OpenDream HEAD mismatch: got $ACTUAL_OD_HEAD, expected $OPENDREAM_COMMIT" >&2
    exit 1
fi

echo "[ss14-pack] Updating RobustToolbox submodules (build-time reference only)..."
git -C "$OPENDREAM_DIR" submodule update --init --recursive --depth 1

ACTUAL_RT_HEAD="$(git -C "${OPENDREAM_DIR}/RobustToolbox" rev-parse HEAD)"
if [[ "$ACTUAL_RT_HEAD" != "$ROBUST_COMMIT" ]]; then
    echo "Error: RobustToolbox submodule HEAD mismatch: got $ACTUAL_RT_HEAD, expected $ROBUST_COMMIT" >&2
    exit 1
fi

VERSION_PROPS="${OPENDREAM_DIR}/RobustToolbox/MSBuild/Robust.Engine.Version.props"
if [[ -f "$VERSION_PROPS" ]]; then
    ACTUAL_ENGINE_VER="$(python3 - "$VERSION_PROPS" <<'PYEOF'
import re, sys
text = open(sys.argv[1], "r", encoding="utf-8").read()
m = re.search(r"<Version>\s*([^<\s]+)\s*</Version>", text)
print(m.group(1) if m else "")
PYEOF
)"
    if [[ "$ACTUAL_ENGINE_VER" != "$ENGINE_VERSION" ]]; then
        echo "Error: Robust.Engine.Version.props ($ACTUAL_ENGINE_VER) != pin.json ($ENGINE_VERSION)" >&2
        exit 1
    fi
fi

# 1b. Reset OpenDream working tree cleanly (for deterministic --workdir reuse)
#     and apply all MIT patches under patches/*.patch in sorted order.
echo "[ss14-pack] Resetting OpenDream working tree to pinned commit $OPENDREAM_COMMIT..."
git -C "$OPENDREAM_DIR" reset --hard -q "$OPENDREAM_COMMIT"
git -C "$OPENDREAM_DIR" clean -fdq -e RobustToolbox/

if [[ -d "$PATCHES_DIR" ]]; then
    mapfile -t PATCH_FILES < <(LC_ALL=C find "$PATCHES_DIR" -maxdepth 1 -type f -name '*.patch' | LC_ALL=C sort)
    if [[ ${#PATCH_FILES[@]} -gt 0 ]]; then
        echo "[ss14-pack] Applying ${#PATCH_FILES[@]} MIT OpenDreamClient patch(es)..."
        for patch_file in "${PATCH_FILES[@]}"; do
            patch_name="$(basename "$patch_file")"
            echo "[ss14-pack]   -> ${patch_name}"
            git -C "$OPENDREAM_DIR" apply --check "$patch_file"
            git -C "$OPENDREAM_DIR" apply "$patch_file"
        done
    fi
fi

# 2. Build OpenDreamClient + OpenDreamShared in Release (/p:FullRelease=True).
echo "[ss14-pack] Building OpenDreamClient (Release, FullRelease=True)..."
dotnet build "${OPENDREAM_DIR}/OpenDreamClient/OpenDreamClient.csproj" \
    -c Release \
    --nologo \
    /v:m \
    /p:FullRelease=True \
    /m

CONTENT_BIN_DIR="${OPENDREAM_DIR}/bin/Content.Client"
if [[ ! -f "${CONTENT_BIN_DIR}/OpenDreamClient.dll" || ! -f "${CONTENT_BIN_DIR}/OpenDreamShared.dll" ]]; then
    echo "Error: expected OpenDreamClient.dll and OpenDreamShared.dll in $CONTENT_BIN_DIR" >&2
    exit 1
fi

# 3. Package ONLY MIT client content payload into reproducible Content.Client.zip + ACZ manifest dir.
echo "[ss14-pack] Packaging MIT-only OpenDreamClient content zip & ACZ manifest..."
mkdir -p "$OUT_DIR"

python3 - "$OPENDREAM_DIR" "$OUT_DIR" "$PIN_FILE" "$CJK_FONT" "$PATCHES_DIR" <<'PYEOF'
import hashlib
import json
import os
import pathlib
import shutil
import sys
import zipfile

opendream_dir = pathlib.Path(sys.argv[1]).resolve()
out_dir = pathlib.Path(sys.argv[2]).resolve()
pin = json.loads(pathlib.Path(sys.argv[3]).read_text(encoding="utf-8"))
cjk_font_arg = sys.argv[4]
patches_dir = pathlib.Path(sys.argv[5]).resolve() if sys.argv[5] else None

allowed_assemblies = list(pin["content_assemblies"])
allowed_assembly_files = set()
for asm in allowed_assemblies:
    allowed_assembly_files.add(f"Assemblies/{asm}.dll")
    allowed_assembly_files.add(f"Assemblies/{asm}.pdb")

# Union of RobustSharedPackaging.SharedIgnoredResources,
# RobustClientPackaging.ClientIgnoredResources, and
# OpenDreamPackageTool.ClientPackaging.ClientIgnoredResources.
ignored_names = {
    "Maps",
    "ConfigPresets",
    "emotes.xml",
    "Groups",
    "engineCommandPerms.yml",
    "clientCommandPerms.yml",
    "ss13model.7z",
    "ResourcePack.zip",
    "buildResourcePack.py",
    "CONTENT_GOES_HERE",
    ".gitignore",
    ".directory",
    ".DS_Store",
}

# Match Robust.Packaging AssetPassNormalizeText extensions (plus .dmf).
text_extensions = {
    ".txt", ".json", ".yml", ".yaml", ".html", ".css", ".js",
    ".ftl", ".swsl", ".toml", ".svg", ".xml", ".dmf",
}

# Forbidden prefixes/extensions to enforce strict MIT-only content boundary.
forbidden_prefixes = (
    "robust.",
    "spacewizards.",
    "lidgren.",
    "avalonia.",
    "cef",
    "libcef",
    "opentk",
    "opentoolkit",
    "terrafx",
)
forbidden_extensions = (".so", ".dylib", ".exe")


def assert_mit_clean_path(rel_posix: str) -> None:
    lower = rel_posix.lower()
    basename = os.path.basename(lower)
    for pref in forbidden_prefixes:
        if basename.startswith(pref):
            raise RuntimeError(f"LICENSE BOUNDARY VIOLATION: forbidden engine file '{rel_posix}'")
    for ext in forbidden_extensions:
        if basename.endswith(ext) or ".so." in basename:
            raise RuntimeError(f"LICENSE BOUNDARY VIOLATION: forbidden native/executable file '{rel_posix}'")
    if basename.endswith((".dll", ".pdb")) and rel_posix not in allowed_assembly_files:
        raise RuntimeError(f"LICENSE BOUNDARY VIOLATION: unapproved assembly file '{rel_posix}'")


def read_normalized_bytes(src_path: pathlib.Path) -> bytes:
    raw = src_path.read_bytes()
    if src_path.suffix.lower() in text_extensions:
        text = raw.decode("utf-8-sig")
        text = text.replace("\r\n", "\n").replace("\r", "\n")
        return text.encode("utf-8")
    return raw


# Collect payload entries: rel_posix -> bytes.
payload: dict[str, bytes] = {}

bin_dir = opendream_dir / "bin" / "Content.Client"
for asm in allowed_assemblies:
    dll = bin_dir / f"{asm}.dll"
    if not dll.is_file():
        raise RuntimeError(f"Missing required content assembly: {dll}")
    rel_dll = f"Assemblies/{asm}.dll"
    assert_mit_clean_path(rel_dll)
    payload[rel_dll] = dll.read_bytes()

    pdb = bin_dir / f"{asm}.pdb"
    if pdb.is_file():
        rel_pdb = f"Assemblies/{asm}.pdb"
        assert_mit_clean_path(rel_pdb)
        payload[rel_pdb] = pdb.read_bytes()

res_dir = opendream_dir / "Resources"
if not res_dir.is_dir():
    raise RuntimeError(f"Missing Resources directory: {res_dir}")

for root, dirs, files in os.walk(res_dir):
    # Prune ignored directories in deterministic order.
    dirs[:] = sorted(d for d in dirs if d not in ignored_names)
    for fname in sorted(files):
        if fname in ignored_names:
            continue
        src = pathlib.Path(root) / fname
        rel = src.relative_to(res_dir).as_posix()
        assert_mit_clean_path(rel)
        payload[rel] = read_normalized_bytes(src)

cjk_font_meta = None
cjk_rel_path = None
if cjk_font_arg:
    cjk_src = pathlib.Path(cjk_font_arg).resolve()
    ext = cjk_src.suffix.lower()
    if ext not in (".ttf", ".otf"):
        raise RuntimeError(f"Unsupported CJK font extension: {cjk_src}")
    cjk_rel_path = f"Fonts/CJK-Fallback{ext}"
    assert_mit_clean_path(cjk_rel_path)
    cjk_bytes = cjk_src.read_bytes()
    payload[cjk_rel_path] = cjk_bytes
    cjk_font_meta = {
        "resource_path": cjk_rel_path,
        "source_filename": cjk_src.name,
        "bytes": len(cjk_bytes),
        "sha256": hashlib.sha256(cjk_bytes).hexdigest().upper(),
        "blake2b_256": hashlib.blake2b(cjk_bytes, digest_size=32).hexdigest().upper(),
    }

applied_patches = []
if patches_dir is not None and patches_dir.is_dir():
    for patch_path in sorted(patches_dir.glob("*.patch"), key=lambda p: p.name):
        pdata = patch_path.read_bytes()
        applied_patches.append({
            "name": patch_path.name,
            "sha256": hashlib.sha256(pdata).hexdigest().upper(),
        })

# Ordinal sort matching StatusHost.Acz.Sources.OnDemandFilePathComparer.
sorted_paths = sorted(payload.keys())

acz_dir = out_dir / "acz"
content_dir = acz_dir / "content"
if acz_dir.exists():
    shutil.rmtree(acz_dir)
content_dir.mkdir(parents=True, exist_ok=True)

manifest_lines = ["Robust Content Manifest 1\n"]
total_uncompressed = 0

zip_path = out_dir / "Content.Client.zip"
fixed_dt = (1980, 1, 1, 0, 0, 0)

with zipfile.ZipFile(zip_path, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
    for rel in sorted_paths:
        data = payload[rel]
        total_uncompressed += len(data)

        # Write to ACZ content directory.
        dest = content_dir / rel
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_bytes(data)

        # BLAKE2b-256 uppercase hex (exact match to CryptoGenericHashBlake2B.Hash(32, data, empty)).
        digest = hashlib.blake2b(data, digest_size=32).hexdigest().upper()
        manifest_lines.append(f"{digest} {rel}\n")

        # Write reproducible zip entry.
        zi = zipfile.ZipInfo(filename=rel, date_time=fixed_dt)
        zi.compress_type = zipfile.ZIP_DEFLATED
        zi.external_attr = 0o100644 << 16
        zf.writestr(zi, data)

manifest_bytes = "".join(manifest_lines).encode("utf-8")
manifest_txt_path = acz_dir / "manifest.txt"
manifest_txt_path.write_bytes(manifest_bytes)

manifest_hash = hashlib.blake2b(manifest_bytes, digest_size=32).hexdigest().upper()
(acz_dir / "manifest.hash").write_text(manifest_hash + "\n", encoding="utf-8")

# Independent verification pass: re-read Content.Client.zip and cross-check every entry.
with zipfile.ZipFile(zip_path, "r") as zf:
    zip_names = zf.namelist()
    if zip_names != sorted_paths:
        raise RuntimeError("Zip entry list mismatch after write")
    for name in zip_names:
        assert_mit_clean_path(name)
        zdata = zf.read(name)
        zhash = hashlib.blake2b(zdata, digest_size=32).hexdigest().upper()
        expected_hash = hashlib.blake2b(payload[name], digest_size=32).hexdigest().upper()
        if zhash != expected_hash:
            raise RuntimeError(f"Zip integrity check failed for {name}")
    required_entries = ["Assemblies/OpenDreamClient.dll", "Assemblies/OpenDreamShared.dll", "manifest.yml"]
    if cjk_rel_path is not None:
        required_entries.append(cjk_rel_path)
    for required in required_entries:
        if required not in zip_names:
            raise RuntimeError(f"Required payload entry missing from zip: {required}")

zip_bytes = zip_path.stat().st_size
zip_sha256 = hashlib.sha256(zip_path.read_bytes()).hexdigest().upper()

metadata = {
    "schema_version": 1,
    "fork_id": pin["fork_id"],
    "engine_version": pin["engine_version"],
    "opendream_commit": pin["opendream_commit"],
    "robust_toolbox_commit": pin["robust_toolbox_commit"],
    "applied_patches": applied_patches,
    "cjk_font": cjk_font_meta,
    "zip_file": zip_path.name,
    "zip_bytes": zip_bytes,
    "zip_sha256": zip_sha256,
    "manifest_format": "Robust Content Manifest 1",
    "manifest_hash_algorithm": "blake2b-256",
    "manifest_hash": manifest_hash,
    "file_count": len(sorted_paths),
    "uncompressed_bytes": total_uncompressed,
    "assemblies": [p for p in sorted_paths if p.startswith("Assemblies/")],
    "licenses": pin.get("licenses", {}),
}
(out_dir / "metadata.json").write_text(json.dumps(metadata, indent=2) + "\n", encoding="utf-8")

print(f"[ss14-pack] Packaged {len(sorted_paths)} MIT-clean files -> {zip_path} ({zip_bytes} bytes)")
if cjk_font_meta is not None:
    print(f"[ss14-pack] CJK fallback font: {cjk_font_meta['resource_path']} ({cjk_font_meta['bytes']} bytes, from {cjk_font_meta['source_filename']})")
print(f"[ss14-pack] Zip SHA-256      : {zip_sha256}")
print(f"[ss14-pack] ACZ manifest.txt : {manifest_txt_path}")
print(f"[ss14-pack] ACZ manifest hash: {manifest_hash}")
PYEOF

# 4. Build SchemaExtractor outside the git tree and emit deterministic wire schema JSON.
echo "[ss14-pack] Building SchemaExtractor (isolated obj/bin under $WORKDIR)..."
EXTRACTOR_BIN="${WORKDIR}/schema-extractor-bin"
EXTRACTOR_OBJ="${WORKDIR}/schema-extractor-obj/"

dotnet build "${SCRIPT_DIR}/SchemaExtractor/SchemaExtractor.csproj" \
    -c Release \
    -o "$EXTRACTOR_BIN" \
    "/p:BaseIntermediateOutputPath=${EXTRACTOR_OBJ}" \
    --nologo \
    /v:m

echo "[ss14-pack] Extracting deterministic wire schema -> $SCHEMA_OUT"
mkdir -p "$(dirname "$SCHEMA_OUT")"
dotnet "${EXTRACTOR_BIN}/SchemaExtractor.dll" \
    --bin-dir "$CONTENT_BIN_DIR" \
    --out "$SCHEMA_OUT" \
    --engine-version "$ENGINE_VERSION" \
    --opendream-commit "$OPENDREAM_COMMIT" \
    --robust-commit "$ROBUST_COMMIT" \
    --fork-id "$FORK_ID"

python3 -m json.tool "$SCHEMA_OUT" >/dev/null
echo "[ss14-pack] Verified JSON validity: $SCHEMA_OUT"
echo "[ss14-pack] Done."
