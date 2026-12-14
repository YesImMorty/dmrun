#!/usr/bin/env bash
# Offline integration test. Build real packages around a tiny ELF, never install them.
set -euo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
source tools/installers/linux/lib-elf.sh
for tool in python3 cc sha256sum ar tar gzip; do
    command -v "$tool" >/dev/null || { echo "missing Linux test tool: $tool" >&2; exit 1; }
done
find_patchelf >/dev/null || { echo "install patchelf to exercise Linux ELF changes" >&2; exit 1; }
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
export APPIMAGETOOL="$work/disabled" APPIMAGE_RUNTIME_FILE="" DMRUN_PREV_EXE=""
out="$work/out"
src="$work/portable/dmrun-client-linux-$(uname -m)"
cc -x c -Wl,-rpath,/dmrun-fixture -o "$work/fixture" - <<'C'
#include <stdio.h>
int main(void) {
    puts("{\"binary\":\"dmrun-webview-host\"}");
    return 0;
}
C
bash tools/package-client-linux.sh --out "$work/portable" --features none --no-strip \
    --prebuilt "$work/fixture" --prebuilt-webview-host "$work/fixture" \
    --prebuilt-engine "$work/fixture" --no-studio
mkdir "$work/studio" "$work/tar" "$work/deb"
echo hello > "$work/studio/index.html"
echo extra > "$work/studio/test file"
echo '{}' > "$work/presets.json"
formats=tar,run,deb,appimage,arch
rpm2cpio=$(find_tool_or_nix rpm2cpio '/nix/store/*-rpm-*/bin/rpm2cpio' || true)
if find_tool_or_nix rpmbuild '/nix/store/*-rpm-*/bin/rpmbuild' >/dev/null; then
    if [[ -z "$rpm2cpio" ]] || ! command -v cpio >/dev/null; then
        echo "install rpm2cpio and cpio to verify RPM payloads" >&2
        exit 1
    fi
    formats+=,rpm
else
    echo "SKIP RPM checks (rpmbuild unavailable)" >&2
fi
bash tools/build-installer-linux.sh --formats "$formats" --source "$src" --out "$out" \
    --studio-dist "$work/studio" --presets-file "$work/presets.json"
(cd "$out" && sha256sum -c --quiet SHA256SUMS-linux.txt)
tar -xzf "$out"/*.tar.gz -C "$work/tar"
test -r "$work/tar/bin/nix-runtime.sh"
bash -n "$work/tar/bin/nix-runtime.sh"
"$work/tar/dmrun-client-launcher.sh" --version | grep -Fx '{"binary":"dmrun-webview-host"}'
bash "$out"/*.run --extract-only "$work/run"
ar p "$out"/*.deb data.tar.gz | tar -xzf - -C "$work/deb"
(
    srcdir="$out/arch"
    export pkgdir="$work/arch"
    # shellcheck source=/dev/null
    source "$srcdir/PKGBUILD"
    package
)
homes=(
    "$work/tar"
    "$work/run"
    "$work/arch/opt/dmrun-client"
    "$out/DMRunClient.AppDir/usr/lib/dmrun-client"
    "$work/deb/opt/dmrun-client"
)
if [[ "$formats" == *,rpm ]]; then
    mkdir "$work/rpm"
    (cd "$work/rpm" && "$rpm2cpio" "$out"/*.rpm | cpio --no-absolute-filenames -id --quiet)
    homes+=("$work/rpm/opt/dmrun-client")
fi

# Independently reconstruct both inventories from the packaged bytes.
python3 - "$src" "${homes[@]}" <<'PY'
import hashlib
import json
from pathlib import Path
import subprocess
import sys

src, *homes = map(Path, sys.argv[1:])
if not __debug__:
    sys.exit("Linux checksum tests require Python assertions")
original = json.loads((src / "manifest.json").read_bytes())
for root in [src, *homes]:
    subprocess.run(["sha256sum", "-c", "--quiet", "SHA256SUMS"], cwd=root, check=True)
    data = json.loads((root / "manifest.json").read_bytes())
    files = []
    lines = []
    for name in sorted(p.relative_to(root).as_posix() for p in root.rglob("*") if p.is_file()):
        if name == "SHA256SUMS":
            continue
        blob = (root / name).read_bytes()
        digest = hashlib.sha256(blob).hexdigest()
        lines.append(f"{digest}  {name}\n")
        if name != "manifest.json":
            files.append(dict(path=name, size_bytes=len(blob), sha256=digest))
    assert data["files"] == files, root
    assert (root / "SHA256SUMS").read_text() == "".join(lines), root
    for key in ("version", "git_commit", "profile", "features", "built_at_utc"):
        assert data[key] == original[key], key
    for key in ("binary", "engine", "webview_host"):
        path = data[key + "_path"]
        assert data[key + "_size_bytes"] == (root / path).stat().st_size
        if root != src:
            assert (root / path).read_bytes() != (src / path).read_bytes(), path
    assert data["studio_dist_bundled"] == data["presets_bundled"] == (root != src)
    assert (root / "studio/dist/test file").is_file() == (root != src)
    assert (root / "lib/integrate-linux.sh").is_file() == (root != src)
    assert (root / "share").is_dir() == (root.parents[1].name not in ("deb", "rpm"))
    print(f"verified {root} ({len(lines)} checksums)")
PY

# A minimal .run fixture may omit both metadata files. A link must never
# redirect manifest writes or patchelf into the source tree.
mkdir -p "$work/minimal/bin"
cp "$work/fixture" "$work/minimal/bin/dmrun-client"
build_run() {
    bash tools/installers/linux/build-run.sh --source "$work/minimal" --out "$work/minimal.run"
}
build_run
bash "$work/minimal.run" --verify
ln -s "$src/SHA256SUMS" "$work/minimal/SHA256SUMS"
if build_run 2>"$work/rejected"; then
    echo "unsafe symlink accepted" >&2
    exit 1
fi
grep -q 'unexpected symlink' "$work/rejected"
(cd "$src" && sha256sum -c --quiet SHA256SUMS)
