#!/usr/bin/env python3
"""Exercise the migration CLI on an isolated, synthetic, mixed-format save tree.

No game data directory is accepted. All destructive cases are made under a
new temporary directory. Run separately from microbenchmarks and real games.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import runpy
import socket
import subprocess
import sys
import tempfile
import time


HERE = Path(__file__).resolve().parent
TOOL = HERE.parents[1] / "tools" / "migrate-savefiles.py"


def digest(blob: bytes) -> str:
    return hashlib.sha256(blob).hexdigest()


def inventory(root: Path) -> dict[str, str]:
    return {
        path.relative_to(root).as_posix(): digest(path.read_bytes())
        for path in root.rglob("*") if path.is_file()
    }


def expected_snapshot(stock: bytes) -> bytes:
    # Independent of the converter: every source byte, including unused
    # space and fields not visible in ExportText, belongs in the snapshot.
    body = len(stock).to_bytes(4, "little") + stock
    return b"DMRUN-SAVE-516\x00\x01" + hashlib.sha256(body).digest() + body


def exercise_pair(work: Path, binary: Path, stock: bytes, command) -> dict:
    """Check a real process-written companion and a deliberately incomplete restore."""
    pair, copy = work / "pair", work / "copy"
    pair.mkdir()
    copy.mkdir()
    source = pair / "input.sav"
    side = pair / "input.sav.dmrun-sidecar"
    source.write_bytes(stock)
    (pair / "write.dme").write_text(
        '/world/New()\n    var/savefile/F = new("input.sav")\n'
        '    F["progress"] << 73\n    F.Flush()\n    shutdown()\n', encoding="utf-8")
    env = {k: v for k, v in os.environ.items() if not k.startswith("DMRUN_")}
    env["DMRUN_BINARY_SAVEFILE_SIDECARS"] = "1"
    subprocess.run([binary, "run", "write.dme", "--headless", "--fast", "--ticks", "4", "--no-cache"],
                   cwd=pair, env=env, capture_output=True, check=True, timeout=30)
    companion = side.read_bytes()
    assert source.read_bytes() == stock and companion.startswith(b"DMRUN-SIDE-516\x00\x01")
    reference = work / "pair.json"
    report = command("pair_audit", "audit", pair, "--out", reference)
    assert report["sidecar_files"] == [{
        "relpath": side.name, "problem": None, "size_bytes": len(companion), "sha256": digest(companion),
    }]
    (copy / source.name).write_bytes(stock)
    command("pair_missing", "audit", copy, "--against", reference, refusal="1 missing")
    (copy / side.name).write_bytes(companion)
    assert command("pair_match", "audit", copy, "--against", reference)["inventory_matches"]
    target = work / "standalone.sav"
    args = ("pack-pair", copy / source.name, target, "--dmrun", binary)
    dry = command("pair_preview", *args, "--dry-run")
    assert dry["phase"] == "dry_run" and not target.exists()
    packed = command("pair_publish", *args)
    assert packed["phase"] == "complete"
    assert target.read_bytes() == b"DMRUN-SAVE-516\x00\x01" + companion[16:]
    assert dry["snapshot_sha256"] == packed["snapshot_sha256"] == digest(target.read_bytes())
    command("pair_replacement", *args, refusal="already exists")
    assert source.read_bytes() == stock == (copy / source.name).read_bytes()
    assert side.read_bytes() == companion == (copy / side.name).read_bytes()
    return packed


def trial(work: Path, binary: Path, count: int) -> dict:
    times = {}

    def command(label, *args, refusal=None):
        start = time.monotonic()
        run = subprocess.run([sys.executable, "-B", TOOL, *args], cwd=work,
                             text=True, capture_output=True)
        times[label] = round(time.monotonic() - start, 3)
        if refusal:
            assert run.returncode == 1 and refusal in run.stderr, run.stderr
            return
        assert run.returncode == 0, run.stderr
        return json.loads(run.stdout)

    # Generate a valid, already converted snapshot through the same external
    # workflow an operator would use. Check the stock source remains intact.
    seed = work / "seed"
    seed.mkdir()
    stock = (HERE / "stock-516.1689.sav").read_bytes()
    (seed / "fixture.sav").write_bytes(stock)
    sample = command("seed", "migrate", seed, work / "seed-output", "--dmrun", binary)
    assert sample["phase"] == "complete" and sample["summary"]["converted"] == 1
    assert (seed / "fixture.sav").read_bytes() == stock
    snapshot = (work / "seed-output" / "fixture.sav").read_bytes()
    assert snapshot == expected_snapshot(stock)
    # Only reuse the self-test's raw fixture generator. Vary the binary
    # in each group so reusing one decoded file is observable.
    synthetic = runpy.run_path(str(TOOL))["_build_synthetic_byond_516_sav"]
    generated = [synthetic(f"batch{n}") for n in range(count // 16)]
    assert len({stock, *generated}) == 1 + len(generated)

    source, backup, candidate, restored, manifest = (
        work / name for name in ("source", "backup", "candidate", "restored", "manifest.json")
    )
    expected, migrated = {}, {}
    total = 0
    for idx in range(count):
        group, kind = divmod(idx, 16)
        ext = ".SAV" if idx % 3 == 0 else ".sav"
        rel = f"{group % 16:02x}/角色 {group:04d}/slot {kind:02d}{ext}"
        if kind < 2:
            raw = stock if kind == 0 else generated[group]
        elif kind < 4:
            raw = snapshot if kind == 2 else expected_snapshot(generated[group])
        elif kind == 4:
            raw = b""
        else:
            # Vary payload sizes and values so swapping two text files
            # is detectable by the independent inventory comparison.
            size = (32, 512, 2048, 8192, 32768)[idx % 5]
            raw = ('// dmrun savefile (BYOND ExportText format)\n'
                   f'index = {idx}\nlabel = "测试 {idx}"\nnotes = "{"a" * size}"\n').encode()
        path = source / rel
        path.parent.mkdir(exist_ok=True, parents=True)
        path.write_bytes(raw)
        expected[rel] = digest(raw)
        migrated[rel] = digest(expected_snapshot(raw) if kind < 2 else raw)
        total += len(raw)

    inventory_file = work / "audit.json"
    audit = command("audit", "audit", source, "--out", inventory_file)
    assert audit["total_files"] == count and audit["total_bytes"] == total
    assert not audit["sidecars"] and audit["summary"]["unknown"] == 0
    assert {row["relpath"]: row["sha256"] for row in audit["files"]} == expected
    args = ("migrate", source, candidate, "--dmrun", binary,
            "--backup-dir", backup, "--manifest", manifest)
    plan = command("preview", *args, "--dry-run")
    assert plan["phase"] == "dry_run"
    assert not any(p.exists() for p in (backup, candidate, manifest))
    done = command("publish", *args)
    recorded = json.loads(manifest.read_bytes())
    assert done["phase"] == recorded["phase"] == "complete"
    assert plan["summary"] == done["summary"] == recorded["summary"] == {
        "total": count, "converted": count // 8, "verified_text": 11 * count // 16,
        "verified_snapshots": count // 8, "preserved_binary": 0, "skipped_empty": count // 16,
    }
    assert len(recorded["files"]) == count
    assert {r["relpath"]: r["migrated_sha256"] for r in recorded["files"]} == migrated
    assert inventory(backup) == expected == inventory(source)
    assert inventory(candidate) == migrated

    # Corrupt the LAST backup without changing the file length. A failed
    # restore may not publish even the first otherwise valid file.
    last = recorded["files"][-1]["relpath"]
    original = (backup / last).read_bytes()
    assert original
    (backup / last).write_bytes(bytes([original[0] ^ 1]) + original[1:])
    command("bad_backup", "rollback", manifest, restored, refusal="backup SHA-256 mismatch")
    assert not inventory(restored)
    (backup / last).write_bytes(original)

    # A retry is not a fresh overwrite. Progress on the last destination
    # must prevent the whole batch from publishing, including the manifest.
    previous = (candidate / last).read_bytes()
    newer = b"// dmrun savefile (BYOND ExportText format)\nlevel = 9\n"
    (candidate / last).write_bytes(newer)
    prior_manifest = manifest.read_bytes()
    command("newer_retry", *args, "--overwrite", refusal="destination changed")
    assert inventory(candidate) == {**migrated, last: digest(newer)}
    assert inventory(backup) == expected == inventory(source)
    assert manifest.read_bytes() == prior_manifest
    (candidate / last).write_bytes(previous)

    # A destination with newer progress is also protected. Then simulate a
    # partial restoration by populating alternating original/candidate files,
    # leaving every third slot absent. Retry twice and compare every byte.
    blocked = work / "newer"
    (blocked / last).parent.mkdir(parents=True)
    (blocked / last).write_bytes(b"new progress")
    before = inventory(blocked)
    command("newer_target", "rollback", manifest, blocked, refusal="destination changed")
    assert inventory(blocked) == before
    for n, rel in enumerate(sorted(expected)):
        if n % 3 == 2:
            continue
        dst = restored / rel
        dst.parent.mkdir(parents=True, exist_ok=True)
        dst.write_bytes(((candidate if n % 3 else source) / rel).read_bytes())
    for label in ("resume", "repeat"):
        result = command(label, "rollback", manifest, restored)
        assert result["errors"] == 0
        assert result["restored_count"] == result["verified_sha256_matches"] == count
        assert inventory(restored) == expected
    assert inventory(backup) == expected == inventory(source)
    assert inventory(candidate) == migrated
    for tree in (backup, restored):
        verified = command("check_" + tree.name, "audit", tree, "--against", inventory_file)
        assert verified["inventory_matches"]
    packed = exercise_pair(work, binary, stock, command)
    return {"summary": done["summary"], "source_bytes": total, "restored_twice": count,
            "pair": packed, "distinct_binary_inputs": 1 + len(generated),
            "snapshots_verified_bytewise": count // 4,
            "refusals": ["damaged last backup", "newer destination", "newer migration target",
                         "missing sidecar", "pair replacement"],
            "seconds": times, "dmrun_sha256": digest(binary.read_bytes()),
            "migration_cli_sha256": digest(TOOL.read_bytes())}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dmrun", type=Path)
    parser.add_argument("--count", type=int, default=64, help="positive multiple of 16")
    options = parser.parse_args()
    if not __debug__:
        parser.error("assertions must be enabled")
    if {name for _, name in socket.if_nameindex()} != {"lo"}:
        parser.error("run in an isolated network namespace with loopback only")
    if options.count <= 0 or options.count % 16:
        parser.error("--count must be a positive multiple of 16")
    binary = options.dmrun.resolve(strict=True)
    os.umask(0o077)
    with tempfile.TemporaryDirectory(prefix="dmrun-batch-") as folder:
        print(json.dumps(trial(Path(folder), binary, options.count), indent=2))


if __name__ == "__main__":
    main()
