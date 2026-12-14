"""Finalize a staged Linux client home after all overlays and ELF edits."""

import argparse
import hashlib
import json
from pathlib import Path
import subprocess


def regular_files(directory):
    # System launcher links live outside the client home. Never follow a
    # payload link during staging, hashing or verification.
    for path in directory.iterdir():
        # Release metadata requires one unescaped, relative path per line.
        if any(c in path.name for c in "\\\r\n") or path.name == "-":
            raise SystemExit(f"unsupported Linux payload filename: {path!r}")
        if path.is_symlink():
            raise SystemExit(f"unexpected symlink in Linux payload: {path}")
        if path.is_dir():
            yield from regular_files(path)
        elif path.is_file():
            if path.stat().st_nlink > 1:
                raise SystemExit(f"unexpected hard link in Linux payload: {path}")
            yield path
        else:
            raise SystemExit(f"unexpected special file in Linux payload: {path}")


def digest(path):
    h = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def refresh(root, paths):
    manifest = root / "manifest.json"
    sums = root / "SHA256SUMS"
    if not manifest.exists() and not sums.exists():
        return  # Minimal standalone installer inputs need no build metadata.

    sizes = {name: (root / name).stat().st_size for name in paths
             if name not in ("manifest.json", "SHA256SUMS")}
    hashes = {name: digest(root / name) for name in sizes}
    if manifest.exists():
        data = json.loads(manifest.read_text(encoding="utf-8"))
        data.update(
            binary_path="bin/dmrun-client",
            binary_size_bytes=sizes["bin/dmrun-client"],
            webview_host_path="bin/dmrun-webview-host" if "bin/dmrun-webview-host" in sizes else None,
            webview_host_size_bytes=sizes.get("bin/dmrun-webview-host", 0),
            engine_bundled="bin/dmrun" in sizes,
            engine_path="bin/dmrun" if "bin/dmrun" in sizes else None,
            engine_size_bytes=sizes.get("bin/dmrun", 0),
            studio_dist_bundled="studio/dist/index.html" in sizes,
            presets_bundled="launcher-presets.json" in sizes,
            files=[{"path": name, "size_bytes": sizes[name], "sha256": hashes[name]}
                   for name in sizes],
        )
        manifest.unlink()
        manifest.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
        manifest.chmod(0o644)
        hashes["manifest.json"] = digest(manifest)

    if sums.exists():
        sums.unlink()
    with sums.open("x", encoding="utf-8") as stream:
        for name in sorted(hashes):
            stream.write(f"{hashes[name]}  {name}\n")
    sums.chmod(0o644)
    subprocess.run(["sha256sum", "-c", "--quiet", "SHA256SUMS"], cwd=root, check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--check-source", action="store_true",
                        help="check the input before patching any staged paths")
    args = parser.parse_args()
    names = sorted(p.relative_to(args.root).as_posix() for p in regular_files(args.root))
    if not args.check_source:
        refresh(args.root, names)
