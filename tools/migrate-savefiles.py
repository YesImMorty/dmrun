#!/usr/bin/env python3
"""Production savefile audit, batch BYOND-516 -> DMRun migration, and verified rollback CLI.

Subcommands:
  audit <dir> [--out <manifest.json>] [--against <trusted-audit.json>]
      Recursively scans .sav files, classifies stock BYOND binary vs DMRun
      snapshots and tagged text, hashes savefiles and their companions, and
      optionally checks the inventory against a prior trusted offline audit.

  pack-pair <source.sav> <new.sav> --dmrun <bin> [--dry-run] [--no-bwrap]
      Export one stock binary and its current companion as a new standalone
      snapshot. Verify both forms using DMRun without modifying the pair.

  migrate <src> <dst> --dmrun <bin> [--backup-dir <dir>] [--manifest <path>]
          [--dm <DreamMaker>] [--dd <DreamDaemon>] [--overwrite]
          [--keep-binary-on-unsupported] [--dry-run]
      Creates verified verbatim backups of every source .sav, converts BYOND 516
      binary savefiles into writable DMRun snapshots, validates lossless readback via
      dmrun (and optionally cross-checks against stock DreamDaemon), writes an
      atomic SHA-256 recovery manifest, then replaces each output atomically.
      Only a complete manifest indicates that the entire batch was published.
      Use an offline copy and a fresh destination, backup and manifest.

  rollback <manifest> <dst>
      Verified per-file rollback: verifies EVERY backup file's SHA-256 against
      the manifest before touching <dst>, then restores original binary .sav
      files atomically and verifies post-restore SHA-256 identity.

  self-test [--dmrun <bin>]
      End-to-end automated round-trip test verifying:
        audit -> backup -> migrate -> checksum -> rollback byte-for-byte identity
      plus corrupt-backup fail-closed rejection and stock 516.1689 fixture round trip.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import struct
import subprocess
import sys
import tempfile
import time
from typing import Any

MARKER = b"// dmrun savefile (BYOND ExportText format)"
SNAPSHOT = b"DMRUN-SAVE-516\x00\x01"
SIDECAR_SUFFIX = ".dmrun-sidecar"
SIDECAR_MAGIC = b"DMRUN-SIDE-516\x00\x01"
SAVE_LIMIT = 64 << 20
EXPORTER_DME = """/world/New()
\tvar/savefile/F = new("input.sav")
\tF.ExportText("/", file("tree.txt"))
\tworld.log << "DMRUN_MIGRATE_EXPORT_DONE"
\tshutdown()
"""


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        while True:
            chunk = f.read(1 << 20)
            if not chunk:
                break
            h.update(chunk)
    return h.hexdigest()


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def fsync_dir(directory: Path) -> None:
    if not hasattr(os, "O_DIRECTORY"):
        return
    fd = os.open(str(directory), os.O_DIRECTORY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def atomic_write_bytes(target: Path, data: bytes, *, create_only: bool = False) -> None:
    created = []
    for parent in target.parents:
        if parent.exists():
            break
        created.append(parent)
    target.parent.mkdir(parents=True, exist_ok=True)
    for parent in reversed(created):
        fsync_dir(parent.parent)
    fd, tmp_name = tempfile.mkstemp(prefix=".dmrun-sav-", dir=str(target.parent))
    tmp_path = Path(tmp_name)
    try:
        with os.fdopen(fd, "wb") as f:
            f.write(data)
            f.flush()
            os.fsync(f.fileno())
        if not create_only:
            os.replace(tmp_path, target)
        elif os.name == "nt":
            os.rename(tmp_path, target)  # Windows refuses existing names.
        else:
            # Link the fully synced file only if this name is still unused.
            # Never fall back to replacement if hard links are unsupported.
            os.link(tmp_path, target)
            tmp_path.unlink()
        fsync_dir(target.parent)
    except BaseException:
        try:
            tmp_path.unlink(missing_ok=True)
        except OSError:
            pass
        raise


def classify_savefile(path: Path) -> dict[str, Any]:
    size = path.stat().st_size
    digest = sha256_file(path)
    if size == 0:
        return {
            "format": "empty",
            "size_bytes": 0,
            "sha256": digest,
            "byond_version": None,
            "byond_build": None,
        }
    with path.open("rb") as f:
        head = f.read(max(len(MARKER), 32))
    if head.startswith(SNAPSHOT):
        return {
            "format": "dmrun_snapshot",
            "size_bytes": size,
            "sha256": digest,
            "byond_version": None,
            "byond_build": None,
        }
    if head.startswith(MARKER):
        return {
            "format": "dmrun_export_text",
            "size_bytes": size,
            "sha256": digest,
            "byond_version": None,
            "byond_build": None,
        }
    if len(head) >= 21:
        cap, flag, major, required, _min_build, ver, build = struct.unpack_from("<IBIIIHH", head, 0)
        if cap == 16 and flag == 1 and 500 <= major <= 600 and required <= 600:
            return {
                "format": "byond_binary",
                "size_bytes": size,
                "sha256": digest,
                "header_major": major,
                "required_version": required,
                "byond_version": ver,
                "byond_build": build,
            }
    return {
        "format": "unknown",
        "size_bytes": size,
        "sha256": digest,
        "byond_version": None,
        "byond_build": None,
    }


def _inventory(root: Path) -> tuple[list[Path], list[str]]:
    def fail(error: OSError) -> None:
        raise error

    # Path.rglob can hide inaccessible subtrees. An incomplete input set
    # cannot be labelled a successful migration.
    paths: list[Path] = []
    sidecars: list[str] = []
    for base, dirs, names in os.walk(root, onerror=fail):
        for name in dirs:
            child = Path(base) / name
            if child.is_symlink() or getattr(child, "is_junction", lambda: False)():
                raise ValueError(f"indirect save directory, copy its contents offline first: {child}")
        for name in names:
            path = Path(base) / name
            if name.lower().endswith(SIDECAR_SUFFIX):
                sidecars.append(path.relative_to(root).as_posix())
            elif name.lower().endswith(".sav"):
                if not stat.S_ISREG(path.lstat().st_mode):
                    raise ValueError(f"expected regular source savefile: {path}")
                paths.append(path)
    return paths, sidecars


def _read_member(path: Path) -> bytes:
    meta = path.lstat()
    if not stat.S_ISREG(meta.st_mode):
        raise ValueError(f"expected regular savefile or sidecar: {path}")
    if meta.st_size > SAVE_LIMIT:
        raise ValueError(f"savefile or sidecar exceeds engine size limit: {path}")
    with path.open("rb") as f:
        data = f.read(meta.st_size + 1)
    if len(data) != meta.st_size:
        raise ValueError(f"file changed while reading: {path}")
    return data


def _pair_problem(side: bytes, size: int, digest: str) -> str | None:
    # Version 1 uses the same checksummed body for snapshots and overlays.
    # This inspects only the envelope. The engine still owns tree validation.
    start = len(SIDECAR_MAGIC)
    if not side.startswith(SIDECAR_MAGIC) or len(side) < start + 36:
        return "invalid sidecar header"
    body = memoryview(side)[start + 32:]
    if hashlib.sha256(body).digest() != side[start:start + 32]:
        return "sidecar SHA-256 mismatch"
    length = int.from_bytes(body[:4], "little")
    if (length != size or length == 0 or 4 + length > len(body)
            or hashlib.sha256(body[4:4 + length]).hexdigest() != digest):
        return "sidecar does not match its original savefile"
    return None


def _audit_pairs(root: Path, entries: list[dict[str, Any]], names: list[str]) -> list[dict[str, Any]]:
    originals = {item["relpath"] + SIDECAR_SUFFIX: item for item in entries}
    pairs = []
    for name in sorted(names):
        data = _read_member(root / name)
        item = originals.get(name)
        if item is None:
            problem = "no matching .sav"
        elif item["format"] != "byond_binary":
            problem = "expected stock binary savefile"
        else:
            problem = _pair_problem(data, item["size_bytes"], item["sha256"])
        pairs.append({"relpath": name, "sha256": sha256_bytes(data),
                      "size_bytes": len(data), "problem": problem})
    return pairs


def check_backup(current: dict[str, Any], expected: dict[str, Any]) -> None:
    """Compare with a trusted offline audit, without opening any path from it."""
    if not isinstance(expected, dict) or expected.get("schema") != current["schema"]:
        raise ValueError("expected a savefile audit report")
    for report in (expected, current):
        files = report.get("files")
        pairs = report.get("sidecar_files", [])
        if (not isinstance(files, list) or not files or len(files) != report.get("total_files")
                or not isinstance(pairs, list) or not all(isinstance(row, dict) for row in files + pairs)):
            raise ValueError("empty or incomplete savefile audit")
        for row in files + pairs:
            if (not isinstance(row.get("relpath"), str) or not isinstance(row.get("sha256"), str)
                    or type(row.get("size_bytes")) is not int):
                raise ValueError("missing name, digest or size in audit record")
        sidecars = [row["relpath"] for row in pairs]
        if report.get("sidecars") != sidecars:
            raise ValueError("missing sidecar digests, create a new audit of the original backup")
        for pair in pairs:
            if pair.get("problem") is not None:
                raise ValueError(f"invalid sidecar {pair.get('relpath')}: {pair['problem']}")
        detected = sorted(row["relpath"] + SIDECAR_SUFFIX for row in files if row.get("has_sidecar"))
        if detected != sidecars:
            raise ValueError("inconsistent sidecar inventory")
    for key in ("files", "sidecar_files"):
        # File order can differ across filesystems. Only inspect the records,
        # never trust the root or absolute paths from a report.
        def inventory(report, key):
            items = report.get(key, [])
            index = {row["relpath"]: (row["size_bytes"], row["sha256"]) for row in items}
            if len(index) != len(items):
                raise ValueError(f"duplicate records in {key}")
            return index

        before, after = inventory(expected, key), inventory(current, key)
        if before != after:
            changed = sum(after.get(p) != item for p, item in before.items() if p in after)
            raise ValueError(f"backup {key} mismatch: {len(before.keys() - after.keys())} missing, "
                             f"{len(after.keys() - before.keys())} extra, {changed} changed")


def scan_savefiles(root: Path) -> dict[str, Any]:
    root = root.resolve()
    if not root.is_dir():
        raise ValueError(f"directory not found: {root}")
    entries: list[dict[str, Any]] = []
    counts: dict[str, int] = {
        "byond_binary": 0,
        "dmrun_export_text": 0,
        "dmrun_snapshot": 0,
        "empty": 0,
        "unknown": 0,
    }
    total_bytes = 0
    paths, sidecars = _inventory(root)
    for path in sorted(paths):
        rel = path.relative_to(root).as_posix()
        info = classify_savefile(path)
        info["relpath"] = rel
        info["has_sidecar"] = os.path.lexists(str(path) + SIDECAR_SUFFIX)
        counts[info["format"]] = counts.get(info["format"], 0) + 1
        total_bytes += info["size_bytes"]
        entries.append(info)
    return {
        "schema": "dmrun-savefile-audit/v1",
        "generated_at": int(time.time()),
        "root": str(root),
        "total_files": len(entries),
        "total_bytes": total_bytes,
        "summary": counts,
        "sidecars": sorted(sidecars),
        "sidecar_files": _audit_pairs(root, entries, sidecars),
        "files": entries,
    }


def run_tool(tool: Path, args: list[str], work: Path, use_bwrap: bool, expect_marker: bool) -> bytes:
    if use_bwrap:
        if not shutil.which("bwrap"):
            raise FileNotFoundError("bubblewrap missing, install bwrap or explicitly use --no-bwrap in isolation")
        cmd = [
            "bwrap",
            "--die-with-parent",
            "--unshare-net",
            "--unshare-pid",
            "--ro-bind",
            "/",
            "/",
            "--dev",
            "/dev",
            "--proc",
            "/proc",
            "--tmpfs",
            "/tmp",
            "--bind",
            str(work),
            "/tmp/convert",
            "--ro-bind",
            str(tool),
            "/tmp/tool",
            "--chdir",
            "/tmp/convert",
            "--clearenv",
            "--setenv",
            "HOME",
            "/tmp",
            "--setenv",
            "PATH",
            os.environ.get("PATH", "/usr/bin:/bin"),
            "/tmp/tool",
            *args,
        ]
        cwd = None
    else:
        cmd = [str(tool), *args]
        cwd = str(work)

    result = subprocess.run(
        cmd,
        cwd=cwd,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        timeout=180,
    )
    out_lower = result.stdout.lower()
    if (
        result.returncode != 0
        or b"runtime error" in out_lower
        or b"panicked at" in out_lower
        or (expect_marker and b"DMRUN_MIGRATE_EXPORT_DONE" not in result.stdout)
    ):
        tail = result.stdout[-2000:].decode(errors="replace")
        raise ValueError(f"{tool.name} failed (rc={result.returncode}): {tail}")
    return result.stdout


def find_default_dmrun() -> Path:
    repo = Path(__file__).resolve().parents[1]
    for candidate in [
        repo / "server/target/fast-release/dmrun",
        repo / "server/target/release/dmrun",
        repo / "dmrun",
    ]:
        if candidate.is_file():
            return candidate.resolve()
    which = shutil.which("dmrun")
    if which:
        return Path(which).resolve()
    raise ValueError("dmrun binary not found; pass --dmrun <path>")


def export_via_dmrun(sav_bytes: bytes, dmrun: Path, use_bwrap: bool, *, sidecar: bytes | None = None) -> bytes:
    with tempfile.TemporaryDirectory(prefix="dmrun-sav-export-") as tmp:
        work = Path(tmp)
        (work / "input.sav").write_bytes(sav_bytes)
        if sidecar is not None:
            (work / ("input.sav" + SIDECAR_SUFFIX)).write_bytes(sidecar)
        (work / "export.dme").write_text(EXPORTER_DME, encoding="utf-8")
        run_tool(dmrun, ["run", "export.dme", "--headless", "--fast", "--ticks", "2"], work, use_bwrap, True)
        tree = work / "tree.txt"
        if not tree.is_file():
            raise ValueError("dmrun export produced no tree.txt")
        return tree.read_bytes()


def export_via_byond(sav_bytes: bytes, dm: Path, dd: Path, use_bwrap: bool) -> bytes:
    with tempfile.TemporaryDirectory(prefix="dmrun-byond-export-") as tmp:
        work = Path(tmp)
        (work / "input.sav").write_bytes(sav_bytes)
        (work / "export.dme").write_text(EXPORTER_DME, encoding="utf-8")
        run_tool(dm, ["export.dme"], work, use_bwrap, False)
        run_tool(dd, ["export.dmb", "-safe", "-invisible", "-once", "-close"], work, use_bwrap, True)
        tree = work / "tree.txt"
        if not tree.is_file():
            raise ValueError("DreamDaemon export produced no tree.txt")
        return tree.read_bytes()


def convert_one_savefile(
    raw_bytes: bytes,
    fmt: str,
    dmrun: Path,
    dm: Path | None,
    dd: Path | None,
    use_bwrap: bool,
) -> tuple[bytes, str]:
    """Convert and verify one savefile. Returns `(migrated_bytes, readback_status)`."""
    if fmt in ("dmrun_export_text", "dmrun_snapshot"):
        exported = export_via_dmrun(raw_bytes, dmrun, use_bwrap)
        if not exported:
            raise ValueError("existing DMRun savefile produced no export")
        return raw_bytes, "verified_existing_snapshot" if fmt == "dmrun_snapshot" else "verified_existing_text"

    if fmt != "byond_binary":
        raise ValueError(f"unsupported savefile format: {fmt}")

    exported = export_via_dmrun(raw_bytes, dmrun, use_bwrap)
    if not exported:
        raise ValueError("binary savefile produced no export")
    if dm is not None and dd is not None:
        reference = export_via_byond(raw_bytes, dm, dd, use_bwrap)
        if exported != reference:
            raise ValueError("dmrun binary decode differs from stock DreamDaemon ExportText")

    # ExportText is not a complete serialization. Preserve location IDs, aliasing,
    # embedded resources, binary text macros and even unused bytes verbatim.
    body = struct.pack("<I", len(raw_bytes)) + raw_bytes
    snapshot = SNAPSHOT + hashlib.sha256(body).digest() + body
    readback = export_via_dmrun(snapshot, dmrun, use_bwrap)
    if readback != exported:
        raise ValueError("dmrun snapshot readback differs from binary export")
    return snapshot, "passed"


def _reject_sidecar(path: Path) -> None:
    if os.path.lexists(str(path) + SIDECAR_SUFFIX):
        raise ValueError(f"savefile has a sidecar, preserve both files and use a fresh destination: {path}")


def _plain_output(path: Path) -> Path:
    # Check before resolve() can discard a redirect supplied as the root
    # itself, especially a manifest symlink with --overwrite.
    absolute = path.absolute()
    for item in (absolute, *absolute.parents):
        if item.is_symlink() or getattr(item, "is_junction", lambda: False)():
            raise ValueError(f"redirected output path: {item}")
    return absolute.resolve()


def _generation(path: Path) -> str | None:
    if path.resolve() != path or path.is_symlink():
        raise ValueError(f"redirected output path: {path}")
    if not path.exists():
        return None
    if not path.is_file():
        raise ValueError(f"expected regular output file: {path}")
    return sha256_file(path)


def pack_pair(source: Path, target: Path, dmrun: Path,
              use_bwrap: bool = True, dry_run: bool = False) -> dict[str, Any]:
    """Export one verified binary and sidecar to a new, standalone DMRun file."""
    source, target = _plain_output(source), _plain_output(target)
    if not all(p.name.lower().endswith(".sav") for p in (source, target)):
        raise ValueError("source and output must both be .sav files")
    if target.exists():
        raise FileExistsError(f"snapshot output already exists: {target}")
    _reject_sidecar(target)
    companion = Path(str(source) + SIDECAR_SUFFIX)
    original, side = _read_member(source), _read_member(companion)
    original_hash, side_hash = sha256_bytes(original), sha256_bytes(side)
    problem = _pair_problem(side, len(original), original_hash)
    if problem:
        raise ValueError(problem)

    # Do not serialize through ExportText: keep the original binary, overlay
    # order, object identities and opaque resources byte for byte. Ask DMRun
    # to open both representations in two independent scratch directories.
    snapshot = SNAPSHOT + side[len(SIDECAR_MAGIC):]
    paired = export_via_dmrun(original, dmrun, use_bwrap, sidecar=side)
    if not paired or export_via_dmrun(snapshot, dmrun, use_bwrap) != paired:
        raise ValueError("snapshot readback differs from the paired savefile")
    if _generation(source) != original_hash or _generation(companion) != side_hash:
        raise ValueError("savefile pair changed during verification")
    _reject_sidecar(target)
    if not dry_run:
        atomic_write_bytes(target, snapshot, create_only=True)
        _reject_sidecar(target)
        if _generation(target) != sha256_bytes(snapshot):
            raise ValueError("snapshot changed during publication")
    return {
        "schema": "dmrun-savefile-pair/v1",
        "phase": "dry_run" if dry_run else "complete",
        "original_sha256": original_hash,
        "sidecar_sha256": side_hash,
        "snapshot_sha256": sha256_bytes(snapshot),
        "size_bytes": len(snapshot),
    }


def migrate_directory(
    src: Path,
    dst: Path,
    dmrun: Path,
    backup_dir: Path | None = None,
    manifest_path: Path | None = None,
    dm: Path | None = None,
    dd: Path | None = None,
    use_bwrap: bool = True,
    overwrite: bool = False,
    keep_binary_on_unsupported: bool = False,
    dry_run: bool = False,
) -> dict[str, Any]:
    if (dm is None) != (dd is None):
        raise ValueError("--dm and --dd must be supplied together")
    src = src.resolve()
    dst = _plain_output(dst)
    if not src.is_dir():
        raise ValueError(f"source directory not found: {src}")
    if backup_dir is None:
        backup_dir = dst / ".dmrun-migration-backup"
    else:
        backup_dir = _plain_output(backup_dir)
    if manifest_path is None:
        manifest_path = dst / "migration-manifest.json"
    else:
        manifest_path = _plain_output(manifest_path)
    if manifest_path.name.lower().endswith(SIDECAR_SUFFIX):
        raise ValueError("manifest cannot use a reserved sidecar path")
    if manifest_path.name.lower().endswith(".sav"):
        raise ValueError("manifest cannot replace a savefile")

    # Spool only converted bytes. A failed conversion (even the last one)
    # must leave the destination, previous manifest and backups untouched.
    with tempfile.TemporaryDirectory(prefix="dmrun-sav-plan-") as tmp:
        stage = Path(tmp)
        manifest, before = _prepare_migration(
            src, dst, backup_dir, manifest_path, stage, dmrun, dm, dd, use_bwrap,
            overwrite, keep_binary_on_unsupported, dry_run,
        )
        if not dry_run:
            _publish_migration(manifest, manifest_path, stage, before)
        return manifest


def _check_output_paths(outputs: set[Path], inputs: set[Path]) -> None:
    # Validate the entire layout before replacing the first file. Check shared
    # parents only once, including a regular file obstructing a nested target.
    reserved = inputs | outputs
    companions = {Path(str(p) + SIDECAR_SUFFIX) for p in reserved if p.name.lower().endswith(".sav")}
    if companions & outputs:
        raise ValueError("migration output conflicts with a reserved sidecar path")
    reserved.update(companions)
    checked: set[Path] = set()
    for path in outputs:
        if path.resolve() != path or (path.exists() and not path.is_file()):
            raise ValueError(f"invalid or redirected output path: {path}")
        for parent in path.parents:
            if parent in checked:
                break
            if parent in reserved or (parent.exists() and not parent.is_dir()):
                raise ValueError(f"conflicting migration file and directory: {parent}")
            checked.add(parent)


def _prepare_migration(
    src: Path, dst: Path, backup_dir: Path, manifest_path: Path, stage: Path,
    dmrun: Path, dm: Path | None, dd: Path | None, use_bwrap: bool,
    overwrite: bool, keep_binary_on_unsupported: bool, dry_run: bool,
) -> tuple[dict[str, Any], dict[Path, str | None]]:
    audit = scan_savefiles(src)
    if audit["sidecars"]:
        raise ValueError(f"source includes a sidecar, preserve both files together: {audit['sidecars'][0]}")
    if not audit["total_files"]:
        raise ValueError("no source savefiles found")
    inputs = {src / item["relpath"] for item in audit["files"]}
    outputs = {manifest_path}
    if manifest_path in inputs:
        raise ValueError("manifest overlaps a source savefile")
    if not overwrite and manifest_path.exists():
        raise FileExistsError(f"manifest already exists (use a new path or --overwrite for the same batch): {manifest_path}")
    # --overwrite applies to the versions observed before conversion only.
    # Never let a slow decoder silently supersede a newer destination.
    before = {manifest_path: _generation(manifest_path)}
    for item in audit["files"]:
        target = dst / item["relpath"]
        before[target] = _generation(target)
    records: list[dict[str, Any]] = []
    converted = 0
    copied_text = 0
    copied_snapshots = 0
    kept_binary = 0
    skipped_empty = 0

    for item in audit["files"]:
        rel = item["relpath"]
        src_file = src / rel
        dst_file = dst / rel
        bkp_file = backup_dir / rel
        for path in (src_file, dst_file, bkp_file):
            _reject_sidecar(path)
        fmt = item["format"]
        orig_bytes = src_file.read_bytes()
        orig_sha = sha256_bytes(orig_bytes)

        if orig_sha != item["sha256"]:
            raise ValueError(f"source changed since audit: {rel}")
        for path in (dst_file, bkp_file):
            if path in outputs:
                raise ValueError(f"overlapping output path: {path}")
            outputs.add(path)
        if bkp_file in inputs or (dst_file in inputs and dst_file != src_file):
            raise ValueError(f"output overlaps a source savefile: {rel}")
        if not overwrite and dst_file.exists() and dst_file != src_file:
            raise FileExistsError(f"destination already exists (use --overwrite): {dst_file}")
        if bkp_file.is_file() and sha256_file(bkp_file) != orig_sha:
            raise FileExistsError(f"conflicting backup, choose a fresh backup directory: {bkp_file}")

        if fmt == "empty":
            skipped_empty += 1
            records.append({
                "relpath": rel,
                "source_format": fmt,
                "action": "copied_empty",
                "original_sha256": orig_sha,
                "original_size": len(orig_bytes),
                "migrated_sha256": orig_sha,
                "migrated_size": len(orig_bytes),
                "backup_path": str(bkp_file),
                "readback": "skipped_empty",
            })
            continue

        try:
            migrated_bytes, readback = convert_one_savefile(orig_bytes, fmt, dmrun, dm, dd, use_bwrap)
            if fmt == "byond_binary":
                action = "converted_to_snapshot"
                converted += 1
            elif fmt == "dmrun_snapshot":
                action = "verified_snapshot_copied"
                copied_snapshots += 1
            else:
                action = "verified_text_copied"
                copied_text += 1
        except ValueError as err:
            if fmt == "byond_binary" and keep_binary_on_unsupported:
                migrated_bytes = orig_bytes
                readback = f"preserved_binary: {err}"
                action = "preserved_binary"
                kept_binary += 1
            else:
                raise ValueError(f"{rel}: {err}") from err

        mig_sha = sha256_bytes(migrated_bytes)
        if not dry_run and mig_sha != orig_sha:
            staged = stage / rel
            staged.parent.mkdir(parents=True, exist_ok=True)
            staged.write_bytes(migrated_bytes)

        records.append({
            "relpath": rel,
            "source_format": fmt,
            "byond_version": item.get("byond_version"),
            "byond_build": item.get("byond_build"),
            "action": action,
            "original_sha256": orig_sha,
            "original_size": len(orig_bytes),
            "migrated_sha256": mig_sha,
            "migrated_size": len(migrated_bytes),
            "backup_path": str(bkp_file),
            "readback": readback,
        })

    _check_output_paths(outputs, inputs)
    manifest = {
        "schema": "dmrun-savefile-migration/v1",
        "created_at": int(time.time()),
        "source_dir": str(src),
        "destination_dir": str(dst),
        "backup_dir": str(backup_dir),
        "dmrun_binary": str(dmrun),
        # Merely supplying the SDK paths proves nothing if there were no stock
        # files to compare or any comparison was bypassed by preservation.
        "byond_cross_verified": dm is not None and dd is not None and converted > 0 and kept_binary == 0,
        "dry_run": dry_run,
        "phase": "dry_run" if dry_run else "prepared",
        "summary": {
            "total": len(records),
            "converted": converted,
            "verified_text": copied_text,
            "verified_snapshots": copied_snapshots,
            "preserved_binary": kept_binary,
            "skipped_empty": skipped_empty,
        },
        "files": records,
    }
    if before[manifest_path] is not None:
        _verify_retry_manifest(manifest_path, before[manifest_path], manifest)
        # Reusing a batch must not revert progress written after publication.
        # A partial publish or rollback can leave either known generation, or
        # no destination yet. _publish_migration checks for further changes.
        for entry in records:
            target = dst / entry["relpath"]
            if before[target] not in (None, entry["original_sha256"], entry["migrated_sha256"]):
                raise ValueError(f"destination changed since the previous migration: {target}")
    return manifest, before


def _verify_retry_manifest(path: Path, generation: str, plan: dict[str, Any]) -> None:
    """--overwrite is not permission to replace an unrelated file at --manifest."""
    # Compare the exact bytes we inspected with the pre-conversion generation.
    # _publish_migration will check the generation again before its first write.
    raw = path.read_bytes()
    if sha256_bytes(raw) != generation:
        raise ValueError(f"destination changed during migration: {path}")
    try:
        prior = json.loads(raw)
    except (ValueError, RecursionError):
        prior = None
    # A prepared batch can be resumed after restoring its inputs. Reusing a
    # different batch's name would destroy the only index of its backups.
    identity = ("schema", "source_dir", "destination_dir", "backup_dir", "summary", "files")
    if not (isinstance(prior, dict)
            and prior.get("phase") in ("prepared", "complete")
            and prior.get("dry_run") is False
            and all(prior.get(field) == plan[field] for field in identity)):
        raise FileExistsError(f"not a matching migration manifest, use a fresh --manifest path: {path}")


def _publish_migration(manifest: dict[str, Any], manifest_path: Path, stage: Path,
                       before: dict[Path, str | None]) -> None:
    src = Path(manifest["source_dir"])
    dst = Path(manifest["destination_dir"])
    records = manifest["files"]

    def unchanged(path: Path) -> None:
        if _generation(path) != before[path]:
            raise ValueError(f"destination changed during migration: {path}")

    def write_manifest() -> None:
        unchanged(manifest_path)
        data = (json.dumps(manifest, indent=2) + "\n").encode("utf-8")
        atomic_write_bytes(manifest_path, data, create_only=before[manifest_path] is None)
        before[manifest_path] = sha256_bytes(data)
        unchanged(manifest_path)

    def verify_inventory(*, published: bool) -> None:
        # Recheck the namespace as well as each file's content. In-place
        # migration can create its own backup directory below the source.
        expected = {src / entry["relpath"] for entry in records}
        if published:
            for entry in records:
                for output in (dst / entry["relpath"], Path(entry["backup_path"])):
                    if output.is_relative_to(src):
                        expected.add(output)
        paths, sidecars = _inventory(src)
        if sidecars or set(paths) != expected:
            raise ValueError("source savefile or sidecar inventory changed during migration")

    for path in before:
        unchanged(path)
    verify_inventory(published=False)

    # Finish and verify every backup before replacing even a single save.
    for entry in records:
        rel = entry["relpath"]
        backup = Path(entry["backup_path"])
        _reject_sidecar(src / rel)
        _reject_sidecar(backup)
        original = (src / rel).read_bytes()
        if sha256_bytes(original) != entry["original_sha256"]:
            raise ValueError(f"source changed after conversion: {rel}")
        if _generation(backup) is None:
            atomic_write_bytes(backup, original, create_only=True)
        if sha256_file(backup) != entry["original_sha256"]:
            raise IOError(f"backup checksum verification failed for {backup}")

    # A crash or I/O error during per-file replacement leaves a usable rollback
    # manifest. Consumers must wait for "complete" before activating the batch.
    write_manifest()
    for entry in records:
        rel = entry["relpath"]
        target = dst / rel
        _reject_sidecar(src / rel)
        _reject_sidecar(target)
        changed = entry["migrated_sha256"] != entry["original_sha256"]
        data = (stage / rel if changed else Path(entry["backup_path"])).read_bytes()
        if sha256_bytes(data) != entry["migrated_sha256"]:
            raise IOError(f"staged checksum verification failed for {rel}")
        if sha256_file(src / rel) != entry["original_sha256"]:
            raise ValueError(f"source changed before publication: {rel}")
        unchanged(target)
        atomic_write_bytes(target, data, create_only=before[target] is None)
        if sha256_file(target) != entry["migrated_sha256"]:
            raise IOError(f"destination checksum verification failed for {target}")
    # Catch changes to an early shard while the rest of the batch published.
    # Only the final verified generation may carry the complete marker.
    for entry in records:
        target = dst / entry["relpath"]
        backup = Path(entry["backup_path"])
        source = src / entry["relpath"]
        _reject_sidecar(source)
        _reject_sidecar(target)
        _reject_sidecar(backup)
        if source != target and _generation(source) != entry["original_sha256"]:
            raise ValueError(f"source changed before completion: {source}")
        if _generation(target) != entry["migrated_sha256"] or _generation(backup) != entry["original_sha256"]:
            raise ValueError(f"destination or backup changed before completion: {target}")
    verify_inventory(published=True)
    manifest["phase"] = "complete"
    write_manifest()
    manifest["manifest_path"] = str(manifest_path)


def rollback_from_manifest(manifest_path: Path, dst: Path) -> dict[str, Any]:
    manifest_path = _plain_output(manifest_path)
    dst = _plain_output(dst)
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    if manifest.get("schema") != "dmrun-savefile-migration/v1":
        raise ValueError(f"unsupported manifest schema: {manifest.get('schema')}")

    if manifest.get("dry_run") or manifest.get("phase", "complete") not in ("prepared", "complete"):
        raise ValueError("rollback requires a prepared or completed migration")
    files = manifest.get("files")
    if not isinstance(files, list) or not files or len(files) != manifest.get("summary", {}).get("total"):
        raise ValueError("incomplete migration manifest")
    targets: set[Path] = set()
    inputs = {manifest_path}
    for entry in files:
        rel = Path(entry["relpath"])
        target = dst / rel
        if rel.is_absolute() or ".." in rel.parts or target in targets or not rel.name.lower().endswith(".sav"):
            raise ValueError(f"invalid or duplicate rollback target: {rel}")
        _reject_sidecar(target)
        targets.add(target)
        inputs.add(_plain_output(Path(entry["backup_path"])))
    if targets & inputs:
        raise ValueError("rollback destination overlaps the manifest or a backup")
    _check_output_paths(targets, inputs)
    before = {}
    # Phase 1: Fail-closed pre-flight verification of EVERY backup file before mutating dst.
    for entry in files:
        bkp = Path(entry["backup_path"])
        _reject_sidecar(bkp)
        if not bkp.is_file() or bkp.is_symlink():
            raise FileNotFoundError(f"missing backup file for {entry['relpath']}: {bkp}")
        actual = sha256_file(bkp)
        expected = entry["original_sha256"]
        if actual != expected:
            raise ValueError(
                f"backup SHA-256 mismatch for {entry['relpath']}: expected {expected}, got {actual}"
            )
        if bkp.stat().st_size != entry["original_size"]:
            raise ValueError(
                f"backup size mismatch for {entry['relpath']}"
            )
        target = dst / entry["relpath"]
        before[target] = _generation(target)
        if before[target] not in (None, expected, entry["migrated_sha256"]):
            raise ValueError(f"destination changed since migration, restore to a fresh directory: {target}")

    # Phase 2: Atomic restoration + post-write SHA-256 verification.
    restored: list[dict[str, Any]] = []
    for entry in files:
        rel = entry["relpath"]
        target = dst / rel
        bkp = Path(entry["backup_path"])
        _reject_sidecar(bkp)
        data = bkp.read_bytes()
        if sha256_bytes(data) != entry["original_sha256"]:
            raise ValueError(f"backup changed during rollback: {rel}")
        _reject_sidecar(target)
        if _generation(target) != before[target]:
            raise ValueError(f"destination changed during rollback: {target}")
        atomic_write_bytes(target, data, create_only=before[target] is None)
        post_sha = sha256_file(target)
        if post_sha != entry["original_sha256"]:
            raise IOError(f"post-rollback SHA-256 mismatch at {target}")
        restored.append({
            "relpath": rel,
            "restored_to": str(target),
            "sha256": post_sha,
            "size_bytes": len(data),
            "verified": True,
        })

    for entry in files:
        target = dst / entry["relpath"]
        _reject_sidecar(target)
        if _generation(target) != entry["original_sha256"]:
            raise ValueError(f"destination changed before rollback completed: {target}")
    return {
        "schema": "dmrun-savefile-rollback/v1",
        "rolled_back_at": int(time.time()),
        "manifest": str(manifest_path),
        "destination_dir": str(dst),
        "restored_count": len(restored),
        "verified_sha256_matches": len(restored),
        "errors": 0,
        "files": restored,
    }


def _build_synthetic_byond_516_sav(ckey: str = "alice") -> bytes:
    """Construct a valid BYOND 516.1689 binary savefile for self-test round-trip checks.

    Format mirrors server/src/savefile.rs `binary::decode`:
      - Header block: cap=16 (u32), flag=1 (u8), major=516 (u32), required=516 (u32),
                      min_build=1689 (u32), version=516 (u16), build=1689 (u16).
      - Directory blocks: cap (u32), flag=1 (u8), id (u32), parent (u32),
                          name_len (u8), masked_name (XOR key starting 0x53, +9/byte),
                          value stream (tag 1 string, tag 4 f32, tag 5 list, tag 3 path).
    """

    def mask_bytes(data: bytes, first: int) -> bytes:
        key = first
        out = bytearray()
        for b in data:
            out.append(b ^ key)
            key = (key + 9) & 0xFF
        return bytes(out)

    def encode_string(text: str) -> bytes:
        raw = text.encode("utf-8")
        return b"\x01" + struct.pack("<H", len(raw)) + raw

    def encode_num(val: float) -> bytes:
        return b"\x04" + struct.pack("<f", val)

    def encode_path(path: str) -> bytes:
        raw = path.encode("utf-8")
        return b"\x03" + struct.pack("<H", len(raw)) + raw

    def encode_dir(dir_id: int, parent: int, name: str, payload: bytes) -> bytes:
        raw_name = mask_bytes(name.encode("utf-8"), 0x53)
        masked_payload = mask_bytes(payload, 0x3A)
        body = (
            struct.pack("<IIB", dir_id, parent, len(raw_name))
            + raw_name
            + struct.pack("<I", len(masked_payload))
            + masked_payload
        )
        return struct.pack("<IB", len(body), 1) + body

    header = struct.pack("<IBIIIHH", 16, 1, 516, 516, 1689, 516, 1689)
    # Root directory (id=0, parent=0xFFFFFFFF, name="")
    root = encode_dir(0, 0xFFFFFFFF, "", b"")
    d_ckey = encode_dir(1, 0, "ckey", encode_string(ckey))
    # /credits = 1250
    d_credits = encode_dir(2, 0, "credits", encode_num(1250.0))
    # /character/job = /datum/job/captain
    d_char = encode_dir(3, 0, "character", b"")
    d_job = encode_dir(4, 3, "job", encode_path("/datum/job/captain"))
    # /character/inventory = list("id_card", "pda")
    # tag 13 list format: count(u32), more(u8=0), item1, item2
    inv_list = b"\x0d" + struct.pack("<IB", 2, 0) + encode_string("id_card") + encode_string("pda")
    d_inv = encode_dir(5, 3, "inventory", inv_list)
    return header + root + d_ckey + d_credits + d_char + d_job + d_inv


def run_self_test(dmrun: Path) -> dict[str, Any]:
    repo = Path(__file__).resolve().parents[1]
    stock_fixture = repo / "tests/savefile/stock-516.1689.sav"
    fixture_audit = None
    if stock_fixture.is_file():
        fixture_audit = classify_savefile(stock_fixture)
        if fixture_audit["format"] != "byond_binary" or fixture_audit["header_major"] != 516:
            raise AssertionError(f"failed to classify real 516.1689 fixture: {fixture_audit}")

    with tempfile.TemporaryDirectory(prefix="dmrun-migrate-selftest-") as tmp:
        base = Path(tmp)
        src = base / "src"
        dst = base / "dst"
        bkp = base / "backup"
        manifest_path = base / "manifest.json"
        (src / "players/a").mkdir(parents=True)

        # 1. Seed a synthetic BYOND 516 binary .sav and an existing DMRun text .sav.
        bin_sav = src / "players/a/alice.sav"
        bin_orig = _build_synthetic_byond_516_sav()
        bin_sav.write_bytes(bin_orig)
        bin_sha = sha256_bytes(bin_orig)

        txt_sav = src / "prefs.sav"
        txt_orig = MARKER + b'\n\nckey = "bob"\nvolume = 75\n'
        txt_sav.write_bytes(txt_orig)
        txt_sha = sha256_bytes(txt_orig)

        if fixture_audit is None:
            raise AssertionError("missing stock 516 fixture")
        stock = stock_fixture.read_bytes()
        (src / "stock.sav").write_bytes(stock)
        expected = stock_fixture.with_suffix(".export").read_bytes()

        # 2. Audit source directory.
        pre_audit = scan_savefiles(src)
        assert pre_audit["total_files"] == 3, pre_audit
        assert pre_audit["summary"]["byond_binary"] == 2, pre_audit
        assert pre_audit["summary"]["dmrun_export_text"] == 1, pre_audit

        # 3. Migrate with backup & checksum verification.
        mig = migrate_directory(
            src=src,
            dst=dst,
            dmrun=dmrun,
            backup_dir=bkp,
            manifest_path=manifest_path,
            use_bwrap=False,
        )
        assert mig["summary"]["converted"] == 2, mig
        assert mig["summary"]["verified_text"] == 1, mig
        assert json.loads(manifest_path.read_text(encoding="utf-8"))["phase"] == "complete"
        migrated_alice = (dst / "players/a/alice.sav").read_bytes()
        assert migrated_alice.startswith(SNAPSHOT) and migrated_alice.endswith(bin_orig)
        migrated_stock = (dst / "stock.sav").read_bytes()
        assert migrated_stock.startswith(SNAPSHOT) and migrated_stock.endswith(stock)
        assert export_via_dmrun(migrated_stock, dmrun, False) == expected
        assert (bkp / "stock.sav").read_bytes() == stock

        # 4. A later unsupported input must leave an existing generation intact.
        invalid = src / "z-unsupported.sav"
        invalid.write_bytes(b"unknown format")
        old_manifest = manifest_path.read_bytes()
        (dst / "prefs.sav").write_bytes(b"previous")
        try:
            migrate_directory(src, dst, dmrun, bkp, manifest_path, use_bwrap=False, overwrite=True)
        except ValueError as err:
            assert "unsupported savefile format" in str(err), err
        else:
            raise AssertionError("migration accepted an invalid final file")
        assert manifest_path.read_bytes() == old_manifest
        assert (dst / "prefs.sav").read_bytes() == b"previous"
        assert not (bkp / invalid.name).exists()
        invalid.unlink()
        (dst / "prefs.sav").write_bytes(txt_orig)

        # Audit the mixed snapshot and legacy text batch.
        mid_audit = scan_savefiles(dst)
        assert mid_audit["summary"]["byond_binary"] == 0, mid_audit
        assert mid_audit["summary"]["dmrun_export_text"] == 1, mid_audit
        assert mid_audit["summary"]["dmrun_snapshot"] == 2, mid_audit

        # 5. Rollback to dst and assert byte-for-byte identity with originals!
        rb = rollback_from_manifest(manifest_path, dst)
        assert rb["restored_count"] == 3 and rb["errors"] == 0, rb
        assert (dst / "stock.sav").read_bytes() == stock
        restored_alice = (dst / "players/a/alice.sav").read_bytes()
        restored_prefs = (dst / "prefs.sav").read_bytes()
        assert restored_alice == bin_orig, "binary savefile rollback is not byte-for-byte identical!"
        assert sha256_bytes(restored_alice) == bin_sha
        assert restored_prefs == txt_orig, "text savefile rollback is not byte-for-byte identical!"
        assert sha256_bytes(restored_prefs) == txt_sha

        # 6. Negative fail-closed test: corrupt backup copy -> rollback MUST refuse before touching dst.
        (bkp / "players/a/alice.sav").write_bytes(bin_orig + b"CORRUPT")
        (dst / "players/a/alice.sav").write_bytes(migrated_alice)
        rejected = False
        try:
            rollback_from_manifest(manifest_path, dst)
        except ValueError as err:
            assert "SHA-256 mismatch" in str(err)
            rejected = True
        assert rejected, "rollback failed to reject corrupted backup"
        assert (dst / "players/a/alice.sav").read_bytes() == migrated_alice, "dst was modified despite corrupt backup"

    return {
        "status": "PASS",
        "dmrun": str(dmrun),
        "stock_516_fixture_audit": fixture_audit,
        "checks": {
            "audit_classification": "pass",
            "binary_to_snapshot_migration": "pass",
            "stock_516_export_and_rollback_byte_for_byte": "pass",
            "dmrun_lossless_readback": "pass",
            "atomic_rollback_byte_for_byte": "pass",
            "corrupt_backup_fail_closed": "pass",
            "invalid_batch_unpublished": "pass",
        },
    }


def main() -> None:
    parser = argparse.ArgumentParser(description="DMRun production savefile audit, migration, and rollback tool.")
    sub = parser.add_subparsers(dest="command", required=True)

    p_audit = sub.add_parser("audit", help="Scan .sav files and emit format/SHA-256 manifest")
    p_audit.add_argument("dir", type=Path)
    p_audit.add_argument("--out", type=Path, default=None, help="New audit JSON path (must not exist)")

    p_audit.add_argument("--against", type=Path, help="Require an exact match with a trusted prior audit")

    p_pair = sub.add_parser("pack-pair", help="Export a verified binary + sidecar pair to a new snapshot")
    p_pair.add_argument("source", type=Path)
    p_pair.add_argument("output", type=Path)
    p_pair.add_argument("--dmrun", type=Path, required=True)
    p_pair.add_argument("--dry-run", action="store_true", help="Verify without writing any output")
    p_pair.add_argument("--no-bwrap", action="store_true", help="Use only when already isolated")

    p_mig = sub.add_parser("migrate", help="Batch-convert BYOND 516 .sav files to DMRun snapshots with backups")
    p_mig.add_argument("src", type=Path)
    p_mig.add_argument("dst", type=Path)
    p_mig.add_argument("--dmrun", type=Path, required=True, help="Path to dmrun binary")
    p_mig.add_argument("--backup-dir", type=Path, default=None)
    p_mig.add_argument("--manifest", type=Path, default=None)
    p_mig.add_argument("--dm", type=Path, default=None, help="Optional DreamMaker path for stock cross-verification")
    p_mig.add_argument("--dd", type=Path, default=None, help="Optional DreamDaemon path for stock cross-verification")
    p_mig.add_argument("--no-bwrap", action="store_true", help="Run tools directly without bubblewrap")
    p_mig.add_argument("--overwrite", action="store_true", help="Replace destination saves and retry an identical prepared or completed manifest only")
    p_mig.add_argument(
        "--keep-binary-on-unsupported",
        action="store_true",
        help="Preserve original binary .sav untouched if ExportText readback hits unsupported binary tags",
    )
    p_mig.add_argument("--dry-run", action="store_true")

    p_rb = sub.add_parser("rollback", help="Restore verified original .sav files from a migration manifest")
    p_rb.add_argument("manifest", type=Path)
    p_rb.add_argument("dst", type=Path)

    p_test = sub.add_parser("self-test", help="Run automated audit -> migrate -> checksum -> rollback round-trip test")
    p_test.add_argument("--dmrun", type=Path, default=None, help="Optional path to dmrun binary")

    args = parser.parse_args()
    try:
        if args.command == "audit":
            result = scan_savefiles(args.dir)
            if args.against:
                check_backup(result, json.loads(args.against.read_bytes()))
                result["inventory_matches"] = True
            if args.out:
                if args.out.name.lower().endswith((".sav", SIDECAR_SUFFIX)):
                    raise ValueError("audit report must not replace a savefile or sidecar")
                data = (json.dumps(result, indent=2) + "\n").encode("utf-8")
                atomic_write_bytes(_plain_output(args.out), data, create_only=True)
            print(json.dumps(result, indent=2))
        elif args.command == "pack-pair":
            result = pack_pair(args.source, args.output, args.dmrun.resolve(strict=True),
                               use_bwrap=not args.no_bwrap, dry_run=args.dry_run)
            print(json.dumps(result, indent=2))
        elif args.command == "migrate":
            dmrun = args.dmrun.resolve(strict=True)
            dm = args.dm.resolve(strict=True) if args.dm else None
            dd = args.dd.resolve(strict=True) if args.dd else None
            result = migrate_directory(
                src=args.src,
                dst=args.dst,
                dmrun=dmrun,
                backup_dir=args.backup_dir,
                manifest_path=args.manifest,
                dm=dm,
                dd=dd,
                use_bwrap=not args.no_bwrap,
                overwrite=args.overwrite,
                keep_binary_on_unsupported=args.keep_binary_on_unsupported,
                dry_run=args.dry_run,
            )
            print(json.dumps(result, indent=2))
        elif args.command == "rollback":
            result = rollback_from_manifest(args.manifest, args.dst)
            print(json.dumps(result, indent=2))
        elif args.command == "self-test":
            dmrun = args.dmrun.resolve(strict=True) if args.dmrun else find_default_dmrun()
            result = run_self_test(dmrun)
            print(json.dumps(result, indent=2))
    except (OSError, ValueError, AssertionError, subprocess.TimeoutExpired) as err:
        print(f"error: {err}", file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main()
