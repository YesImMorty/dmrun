#!/usr/bin/env python3
"""Convert a BYOND binary savefile to dmrun using an isolated DreamDaemon export."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

MARKER = b"// dmrun savefile (BYOND ExportText format)"
EXPORTER = '''/world/New()
    var/savefile/F = new("input.sav")
    F.ExportText("/", file("tree.txt"))
    world.log << "DMRUN_EXPORT_DONE"
    shutdown()
'''


def run(tool, args, work):
    ns = ["bwrap", "--die-with-parent", "--unshare-net", "--unshare-pid",
          "--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc", "--tmpfs", "/tmp",
          "--bind", work, "/tmp/convert", "--ro-bind", tool, "/tmp/tool", "--chdir", "/tmp/convert",
          "--clearenv", "--setenv", "HOME", "/tmp", "--setenv", "PATH", os.environ["PATH"]]
    result = subprocess.run([*ns, "/tmp/tool", *args], stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT, timeout=180)
    diagnostics = result.stdout.lower()
    if (result.returncode or b"runtime error" in diagnostics or b"panicked at" in diagnostics or
            (args[0] != "export.dme" and b"DMRUN_EXPORT_DONE" not in result.stdout)):
        raise ValueError(f"conversion failed ({tool.name}): {result.stdout[-2000:].decode(errors='replace')}")


def resolve(command):
    path = shutil.which(command)
    if not path:
        raise ValueError(f"executable unavailable: {command}")
    return Path(path).resolve(strict=True)


def convert(source, target, dm, dd, dmrun):
    if target.exists() or target.is_symlink():
        raise FileExistsError(target)
    with tempfile.TemporaryDirectory(prefix="dmrun-save-") as temp:
        work = Path(temp)
        copy = work / "input.sav"
        shutil.copyfile(source, copy)
        with copy.open("rb") as f:
            if not copy.stat().st_size or f.read(len(MARKER)) == MARKER:
                raise ValueError("expected a non-empty BYOND binary savefile")
            f.seek(0)
            original_hash = hashlib.file_digest(f, "sha256").hexdigest()
        (work / "export.dme").write_text(EXPORTER)
        run(dm, ["export.dme"], work)
        run(dd, ["export.dmb", "-safe", "-invisible", "-once", "-close"], work)
        tree = work / "tree.txt"
        exported = tree.read_bytes().replace(b"\r\n", b"\n")
        if not exported.strip():
            raise ValueError("original export is empty; review the backup before migrating it")
        # Preserve the reference export verbatim. Refuse to publish a snapshot
        # until the dmrun reader can reproduce its complete tree, including refs.
        snapshot = MARKER + b"\n" + exported
        copy.write_bytes(snapshot)
        tree.unlink()
        run(dmrun, ["run", "export.dme", "--headless", "--fast", "--ticks", "2"], work)
        if tree.read_bytes().replace(b"\r\n", b"\n").strip(b"\n") != exported.strip(b"\n"):
            raise ValueError("dmrun readback differs from BYOND ExportText")
        with tempfile.NamedTemporaryFile(dir=target.parent) as staged:
            staged.write(snapshot)
            staged.flush()
            os.fsync(staged.fileno())
            os.link(staged.name, target)
        fd = os.open(target.parent, os.O_DIRECTORY)
        try:
            os.fsync(fd)
        finally:
            os.close(fd)
        return {"source_sha256": original_hash, "output_sha256": hashlib.sha256(snapshot).hexdigest(),
                "output": str(target), "readback": "passed"}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("destination", type=Path)
    parser.add_argument("--dm", default="DreamMaker")
    parser.add_argument("--dd", default="DreamDaemon")
    parser.add_argument("--dmrun", default=str(Path(__file__).resolve().parents[1] / "server/target/release/dmrun"))
    args = parser.parse_args()
    try:
        result = convert(args.source, args.destination, resolve(args.dm), resolve(args.dd), resolve(args.dmrun))
    except (OSError, ValueError, subprocess.TimeoutExpired) as error:
        parser.exit(1, f"import failed: {error}\n")
    print(json.dumps(result))


if __name__ == "__main__":
    main()
