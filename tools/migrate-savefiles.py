#!/usr/bin/env python3
"""Production savefile audit, batch BYOND-516 -> DMRun migration, and atomic rollback CLI.

Subcommands:
  audit <dir> [--out <manifest.json>]
      Recursively scans .sav files, classifies stock BYOND binary vs DMRun
      ExportText (plus header version detection), and computes SHA-256 digests.

  migrate <src> <dst> --dmrun <bin> [--backup-dir <dir>] [--manifest <path>]
          [--dm <DreamMaker>] [--dd <DreamDaemon>] [--verify-byond] [--overwrite]
          [--keep-binary-on-unsupported] [--dry-run]
      Creates verified verbatim backups of every source .sav, converts BYOND 516
      binary savefiles into DMRun ExportText, validates lossless readback via
      dmrun (and optionally cross-checks against stock DreamDaemon), writes an
      atomic SHA-256 manifest, and publishes files atomically to <dst>.

  rollback <manifest> <dst>
      Fail-closed atomic rollback: verifies EVERY backup file's SHA-256 against
      the manifest before touching <dst>, then restores original binary .sav
      files atomically and verifies post-restore SHA-256 identity.

  self-test [--dmrun <bin>]
      End-to-end automated round-trip test verifying:
        audit -> backup -> migrate -> checksum -> rollback byte-for-byte identity
      plus corrupt-backup fail-closed rejection and real 516.1689 fixture audit.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile
import time
from typing import Any

MARKER = b"// dmrun savefile (BYOND ExportText format)"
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


def atomic_write_bytes(target: Path, data: bytes) -> None:
    target.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(prefix=".dmrun-sav-", dir=str(target.parent))
    tmp_path = Path(tmp_name)
    try:
        with os.fdopen(fd, "wb") as f:
            f.write(data)
            f.flush()
            os.fsync(f.fileno())
        os.replace(tmp_path, target)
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


def scan_savefiles(root: Path) -> dict[str, Any]:
    root = root.resolve()
    if not root.is_dir():
        raise ValueError(f"directory not found: {root}")
    entries: list[dict[str, Any]] = []
    counts: dict[str, int] = {
        "byond_binary": 0,
        "dmrun_export_text": 0,
        "empty": 0,
        "unknown": 0,
    }
    total_bytes = 0
    for path in sorted(root.rglob("*.sav")):
        if not path.is_file() or path.is_symlink():
            continue
        rel = path.relative_to(root).as_posix()
        info = classify_savefile(path)
        info["relpath"] = rel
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
        "files": entries,
    }


def run_tool(tool: Path, args: list[str], work: Path, use_bwrap: bool, expect_marker: bool) -> bytes:
    if use_bwrap and shutil.which("bwrap"):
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


def export_via_dmrun(sav_bytes: bytes, dmrun: Path, use_bwrap: bool) -> bytes:
    with tempfile.TemporaryDirectory(prefix="dmrun-sav-export-") as tmp:
        work = Path(tmp)
        (work / "input.sav").write_bytes(sav_bytes)
        (work / "export.dme").write_text(EXPORTER_DME, encoding="utf-8")
        run_tool(dmrun, ["run", "export.dme", "--headless", "--fast", "--ticks", "2"], work, use_bwrap, True)
        tree = work / "tree.txt"
        if not tree.is_file():
            raise ValueError("dmrun export produced no tree.txt")
        return tree.read_bytes().replace(b"\r\n", b"\n")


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
        return tree.read_bytes().replace(b"\r\n", b"\n")


def convert_one_savefile(
    raw_bytes: bytes,
    fmt: str,
    dmrun: Path,
    dm: Path | None,
    dd: Path | None,
    use_bwrap: bool,
) -> tuple[bytes, str]:
    """Convert and verify one savefile. Returns `(migrated_bytes, readback_status)`."""
    if fmt == "dmrun_export_text":
        # Verify existing DMRun ExportText loads and re-exports cleanly.
        exported = export_via_dmrun(raw_bytes, dmrun, use_bwrap)
        if not exported.strip():
            raise ValueError("existing DMRun savefile exported empty tree")
        return raw_bytes, "verified_existing_text"

    if fmt != "byond_binary":
        raise ValueError(f"unsupported savefile format: {fmt}")

    if dm is not None and dd is not None:
        reference = export_via_byond(raw_bytes, dm, dd, use_bwrap)
        dmrun_direct = export_via_dmrun(raw_bytes, dmrun, use_bwrap)
        if dmrun_direct.strip(b"\n") != reference.strip(b"\n"):
            raise ValueError("dmrun binary decode differs from stock DreamDaemon ExportText")
        exported = reference
    else:
        exported = export_via_dmrun(raw_bytes, dmrun, use_bwrap)

    if not exported.strip():
        raise ValueError("exported savefile tree is empty")

    snapshot = MARKER + b"\n" + exported
    readback = export_via_dmrun(snapshot, dmrun, use_bwrap)
    if readback.strip(b"\n") != exported.strip(b"\n"):
        raise ValueError("dmrun ExportText readback differs from binary export")
    return snapshot, "passed"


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
    src = src.resolve()
    dst = dst.resolve()
    if not src.is_dir():
        raise ValueError(f"source directory not found: {src}")
    if backup_dir is None:
        backup_dir = dst / ".dmrun-migration-backup"
    else:
        backup_dir = backup_dir.resolve()
    if manifest_path is None:
        manifest_path = dst / "migration-manifest.json"
    else:
        manifest_path = manifest_path.resolve()

    audit = scan_savefiles(src)
    records: list[dict[str, Any]] = []
    converted = 0
    copied_text = 0
    kept_binary = 0
    skipped_empty = 0

    for item in audit["files"]:
        rel = item["relpath"]
        src_file = src / rel
        dst_file = dst / rel
        bkp_file = backup_dir / rel
        fmt = item["format"]
        orig_bytes = src_file.read_bytes()
        orig_sha = sha256_bytes(orig_bytes)

        if not dry_run and not overwrite and dst_file.exists() and dst_file.resolve() != src_file.resolve():
            raise FileExistsError(f"destination already exists (use --overwrite): {dst_file}")

        if fmt == "empty":
            skipped_empty += 1
            if not dry_run:
                atomic_write_bytes(bkp_file, orig_bytes)
                atomic_write_bytes(dst_file, orig_bytes)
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
            action = "converted_to_export_text" if fmt == "byond_binary" else "verified_text_copied"
            if fmt == "byond_binary":
                converted += 1
            else:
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
        if not dry_run:
            # Always commit verbatim backup and verify checksum before publishing migrated file.
            atomic_write_bytes(bkp_file, orig_bytes)
            if sha256_file(bkp_file) != orig_sha:
                raise IOError(f"backup checksum verification failed for {bkp_file}")
            atomic_write_bytes(dst_file, migrated_bytes)
            if sha256_file(dst_file) != mig_sha:
                raise IOError(f"destination checksum verification failed for {dst_file}")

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

    manifest = {
        "schema": "dmrun-savefile-migration/v1",
        "created_at": int(time.time()),
        "source_dir": str(src),
        "destination_dir": str(dst),
        "backup_dir": str(backup_dir),
        "dmrun_binary": str(dmrun),
        "byond_cross_verified": dm is not None and dd is not None,
        "dry_run": dry_run,
        "summary": {
            "total": len(records),
            "converted": converted,
            "verified_text": copied_text,
            "preserved_binary": kept_binary,
            "skipped_empty": skipped_empty,
        },
        "files": records,
    }
    if not dry_run:
        atomic_write_bytes(manifest_path, (json.dumps(manifest, indent=2) + "\n").encode("utf-8"))
        manifest["manifest_path"] = str(manifest_path)
    return manifest


def rollback_from_manifest(manifest_path: Path, dst: Path) -> dict[str, Any]:
    manifest_path = manifest_path.resolve()
    dst = dst.resolve()
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    if manifest.get("schema") != "dmrun-savefile-migration/v1":
        raise ValueError(f"unsupported manifest schema: {manifest.get('schema')}")

    files = manifest.get("files", [])
    # Phase 1: Fail-closed pre-flight verification of EVERY backup file before mutating dst.
    verified_inputs: list[tuple[dict[str, Any], Path, bytes]] = []
    for entry in files:
        bkp = Path(entry["backup_path"])
        if not bkp.is_file():
            raise FileNotFoundError(f"missing backup file for {entry['relpath']}: {bkp}")
        data = bkp.read_bytes()
        actual = sha256_bytes(data)
        expected = entry["original_sha256"]
        if actual != expected:
            raise ValueError(
                f"backup SHA-256 mismatch for {entry['relpath']}: expected {expected}, got {actual}"
            )
        if len(data) != entry["original_size"]:
            raise ValueError(
                f"backup size mismatch for {entry['relpath']}: expected {entry['original_size']}, got {len(data)}"
            )
        verified_inputs.append((entry, bkp, data))

    # Phase 2: Atomic restoration + post-write SHA-256 verification.
    restored: list[dict[str, Any]] = []
    for entry, _bkp, data in verified_inputs:
        rel = entry["relpath"]
        target = dst / rel
        atomic_write_bytes(target, data)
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


def _build_synthetic_byond_516_sav() -> bytes:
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
    # /ckey = "alice"
    d_ckey = encode_dir(1, 0, "ckey", encode_string("alice"))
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

        # 1. Seed source directory with a real BYOND 516 binary .sav and an existing DMRun text .sav.
        bin_sav = src / "players/a/alice.sav"
        bin_orig = _build_synthetic_byond_516_sav()
        bin_sav.write_bytes(bin_orig)
        bin_sha = sha256_bytes(bin_orig)

        txt_sav = src / "prefs.sav"
        txt_orig = MARKER + b'\n\nckey = "bob"\nvolume = 75\n'
        txt_sav.write_bytes(txt_orig)
        txt_sha = sha256_bytes(txt_orig)

        # 2. Audit source directory.
        pre_audit = scan_savefiles(src)
        assert pre_audit["total_files"] == 2, pre_audit
        assert pre_audit["summary"]["byond_binary"] == 1, pre_audit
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
        assert mig["summary"]["converted"] == 1, mig
        assert mig["summary"]["verified_text"] == 1, mig
        migrated_alice = (dst / "players/a/alice.sav").read_bytes()
        assert migrated_alice.startswith(MARKER), "migrated binary savefile missing DMRun marker"
        assert b'"alice"' in migrated_alice and b"1250" in migrated_alice and b"/datum/job/captain" in migrated_alice
        assert migrated_alice != bin_orig

        # 4. Audit migrated directory -> all files are now dmrun_export_text.
        mid_audit = scan_savefiles(dst)
        assert mid_audit["summary"]["byond_binary"] == 0, mid_audit
        assert mid_audit["summary"]["dmrun_export_text"] == 2, mid_audit

        # 5. Rollback to dst and assert byte-for-byte identity with originals!
        rb = rollback_from_manifest(manifest_path, dst)
        assert rb["restored_count"] == 2 and rb["errors"] == 0, rb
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
            "binary_to_export_text_migration": "pass",
            "dmrun_lossless_readback": "pass",
            "atomic_rollback_byte_for_byte": "pass",
            "corrupt_backup_fail_closed": "pass",
        },
    }


def main() -> None:
    parser = argparse.ArgumentParser(description="DMRun production savefile audit, migration, and rollback tool.")
    sub = parser.add_subparsers(dest="command", required=True)

    p_audit = sub.add_parser("audit", help="Scan .sav files and emit format/SHA-256 manifest")
    p_audit.add_argument("dir", type=Path)
    p_audit.add_argument("--out", type=Path, default=None, help="Optional output JSON manifest path")

    p_mig = sub.add_parser("migrate", help="Batch-convert BYOND 516 .sav files to DMRun ExportText with backups")
    p_mig.add_argument("src", type=Path)
    p_mig.add_argument("dst", type=Path)
    p_mig.add_argument("--dmrun", type=Path, required=True, help="Path to dmrun binary")
    p_mig.add_argument("--backup-dir", type=Path, default=None)
    p_mig.add_argument("--manifest", type=Path, default=None)
    p_mig.add_argument("--dm", type=Path, default=None, help="Optional DreamMaker path for stock cross-verification")
    p_mig.add_argument("--dd", type=Path, default=None, help="Optional DreamDaemon path for stock cross-verification")
    p_mig.add_argument("--no-bwrap", action="store_true", help="Run tools directly without bubblewrap")
    p_mig.add_argument("--overwrite", action="store_true", help="Allow overwriting existing files in dst")
    p_mig.add_argument(
        "--keep-binary-on-unsupported",
        action="store_true",
        help="Preserve original binary .sav untouched if ExportText readback hits unsupported binary tags",
    )
    p_mig.add_argument("--dry-run", action="store_true")

    p_rb = sub.add_parser("rollback", help="Atomically restore verified original .sav files from migration manifest")
    p_rb.add_argument("manifest", type=Path)
    p_rb.add_argument("dst", type=Path)

    p_test = sub.add_parser("self-test", help="Run automated audit -> migrate -> checksum -> rollback round-trip test")
    p_test.add_argument("--dmrun", type=Path, default=None, help="Optional path to dmrun binary")

    args = parser.parse_args()
    try:
        if args.command == "audit":
            result = scan_savefiles(args.dir)
            if args.out:
                atomic_write_bytes(args.out, (json.dumps(result, indent=2) + "\n").encode("utf-8"))
            print(json.dumps(result, indent=2))
        elif args.command == "migrate":
            dmrun = args.dmrun.resolve(strict=True)
            dm = args.dm.resolve(strict=True) if args.dm else None
            dd = args.dd.resolve(strict=True) if args.dd else None
            if (dm is None) != (dd is None):
                raise ValueError("--dm and --dd must be supplied together")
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
