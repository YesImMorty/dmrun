#!/usr/bin/env python3
"""Reproducible multi-engine DM VM benchmark harness.

Compares DMRun JIT (DMRUN_JIT=1) vs DMRun JIT off (DMRUN_JIT=0) by default,
and optionally BYOND DreamDaemon (--dreamdaemon) and Within (--within).

Measures per-process CPU time (ru_utime + ru_stime via os.wait4) and monotonic
wall time across a warmup round plus N measured rounds, while strictly verifying
exact workload output, zero runtime errors/exceptions/panics, SHA-256 workload
digests, and DMRun parse cache hits after warmup.

Python 3 standard library only (zero third-party dependencies).
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass, field
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from typing import Any


@dataclass(frozen=True)
class WorkloadSpec:
    name: str
    filename: str
    expected_exact: tuple[str, ...]
    description: str


WORKLOADS: dict[str, WorkloadSpec] = {
    "mixed": WorkloadSpec(
        name="mixed",
        filename="bench.dme",
        expected_exact=(
            "total=3e+06 n=1e+06 len=10000 s=1000",
            "total=3e+006 n=1e+006 len=10000 s=1000",
            "total=2999998 n=1000000 len=10000 s=1000",
        ),
        description="Mixed proc calls, datum vars, lists, strings (examples/bench/bench.dme)",
    ),
    "arithmetic": WorkloadSpec(
        name="arithmetic",
        filename="arithmetic.dme",
        expected_exact=("RESULT=838",),
        description="Tight numeric loop + modulo + branch across 30 chunks w/ sleep(1)",
    ),
    "calls": WorkloadSpec(
        name="calls",
        filename="calls.dme",
        expected_exact=("RESULT=58217 val=5620",),
        description="High-frequency global & datum proc calls across 30 chunks w/ sleep(1)",
    ),
    "lists": WorkloadSpec(
        name="lists",
        filename="lists.dme",
        expected_exact=("RESULT=252",),
        description="List build (+=), value iteration, and indexed reads across 30 chunks w/ sleep(1)",
    ),
    "assoc_lists": WorkloadSpec(
        name="assoc_lists",
        filename="assoc_lists.dme",
        expected_exact=("RESULT=90411 slen=0 rlen=0",),
        description="Associative list insert/lookup/overwrite/remove across string + ref keys",
    ),
    "mass_del": WorkloadSpec(
        name="mass_del",
        filename="mass_del.dme",
        expected_exact=("RESULT=50136 deleted=4000 survivors=1000",),
        description="Allocate + cross-link + del() storm triggering GC census & reclamation",
    ),
}

DEFAULT_WORKLOAD_ORDER = (
    "mixed",
    "arithmetic",
    "calls",
    "lists",
    "assoc_lists",
    "mass_del",
)

ERROR_PATTERNS: tuple[tuple[str, re.Pattern[str]], ...] = (
    ("runtime_error", re.compile(r"(?:^|\b)runtime error(?:\s+at\b|:)", re.IGNORECASE)),
    ("vm_defect", re.compile(r"\bvm\s+defect\b", re.IGNORECASE)),
    ("internal_error", re.compile(r"\[dmrun\]\s+internal error\b", re.IGNORECASE)),
    ("panic", re.compile(r"\bpanicked at\b|thread '[^']+' panicked", re.IGNORECASE)),
    ("byond_bug", re.compile(r"^BUG:", re.MULTILINE)),
    ("parse_error", re.compile(r"^\[parse\]\s+\d+\s+errors\b|fatal parse error", re.IGNORECASE | re.MULTILINE)),
    ("uncaught_exception", re.compile(r"\buncaught exception\b", re.IGNORECASE)),
)


@dataclass
class RunSample:
    round_index: int
    is_warmup: bool
    exit_code: int
    timed_out: bool
    wall_ms: float
    cpu_ms: float
    user_ms: float
    sys_ms: float
    cache_hit: bool
    matched_output: str | None
    errors: list[str] = field(default_factory=list)


@dataclass
class EngineConfig:
    key: str
    label: str
    kind: str  # "dmrun" | "dreamdaemon" | "within"
    binary: Path
    env_overrides: dict[str, str] = field(default_factory=dict)
    extra_bin_dir: Path | None = None
    within_args_template: str = "{dme}"


def repo_root() -> Path:
    return Path(__file__).resolve().parent.parent


def detect_dmrun_binary(root: Path) -> Path | None:
    candidates = [
        root / "target" / "release" / "dmrun",
        root / "target" / "fast-release" / "dmrun",
        root / "target" / "debug" / "dmrun",
    ]
    for candidate in candidates:
        if candidate.is_file() and os.access(candidate, os.X_OK):
            return candidate
    found = shutil.which("dmrun")
    return Path(found) if found else None


def detect_dmrun_jit_compiled(binary: Path) -> bool | None:
    """Best-effort check for whether the dmrun binary was compiled with `--features jit`."""
    try:
        data = binary.read_bytes()
    except OSError:
        return None
    return b"DMRUN_JIT_THRESHOLD" in data


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        while chunk := fh.read(65536):
            h.update(chunk)
    return h.hexdigest()


def clean_dmrun_env(cache_dir: Path, overrides: dict[str, str]) -> dict[str, str]:
    env = {k: v for k, v in os.environ.items() if not k.startswith("DMRUN_")}
    env["DMRUN_CACHE_DIR"] = str(cache_dir)
    env.update(overrides)
    return env


def run_measured_process(
    argv: list[str],
    *,
    cwd: Path,
    env: dict[str, str],
    timeout_secs: float,
) -> tuple[int, bool, float, float, float, float, str, str]:
    """Run a child process and measure exact monotonic wall ms + wait4 CPU ms."""
    with tempfile.TemporaryFile(mode="w+b") as out_fh, tempfile.TemporaryFile(mode="w+b") as err_fh:
        timed_out = False
        t0 = time.monotonic()
        proc = subprocess.Popen(
            argv,
            cwd=str(cwd),
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=out_fh,
            stderr=err_fh,
        )

        def _kill_on_timeout() -> None:
            nonlocal timed_out
            timed_out = True
            try:
                proc.kill()
            except OSError:
                pass

        timer = threading.Timer(timeout_secs, _kill_on_timeout)
        timer.daemon = True
        timer.start()
        try:
            _, status, rusage = os.wait4(proc.pid, 0)
            t1 = time.monotonic()
        finally:
            timer.cancel()

        exit_code = os.waitstatus_to_exitcode(status)
        proc.returncode = exit_code

        out_fh.seek(0)
        err_fh.seek(0)
        stdout_text = out_fh.read().decode("utf-8", errors="replace")
        stderr_text = err_fh.read().decode("utf-8", errors="replace")

        wall_ms = (t1 - t0) * 1000.0
        user_ms = rusage.ru_utime * 1000.0
        sys_ms = rusage.ru_stime * 1000.0
        cpu_ms = user_ms + sys_ms
        return exit_code, timed_out, wall_ms, cpu_ms, user_ms, sys_ms, stdout_text, stderr_text


def extract_world_lines(stdout_text: str, stderr_text: str) -> list[str]:
    lines: list[str] = []
    for raw in (stdout_text + "\n" + stderr_text).splitlines():
        line = raw.rstrip("\r")
        if line.startswith("[world.log] "):
            lines.append(line[len("[world.log] ") :])
        else:
            lines.append(line)
    return lines


def verify_output(
    workload: WorkloadSpec,
    engine: EngineConfig,
    *,
    is_warmup: bool,
    require_cache_hit: bool,
    exit_code: int,
    timed_out: bool,
    stdout_text: str,
    stderr_text: str,
) -> tuple[bool, str | None, list[str]]:
    errors: list[str] = []

    if timed_out:
        errors.append("process timed out")
    if exit_code != 0:
        errors.append(f"non-zero exit code ({exit_code})")

    combined = stdout_text + "\n" + stderr_text
    for err_kind, pattern in ERROR_PATTERNS:
        m = pattern.search(combined)
        if m:
            # Capture the offending line for diagnostics.
            line_start = combined.rfind("\n", 0, m.start()) + 1
            line_end = combined.find("\n", m.end())
            if line_end == -1:
                line_end = len(combined)
            snippet = combined[line_start:line_end].strip()
            errors.append(f"{err_kind}: {snippet}")

    world_lines = extract_world_lines(stdout_text, stderr_text)
    matched: str | None = None
    for line in world_lines:
        stripped = line.strip()
        if stripped in workload.expected_exact:
            matched = stripped
            break

    if matched is None:
        observed_candidates = [
            ln.strip()
            for ln in world_lines
            if ln.strip().startswith(("RESULT=", "total="))
        ]
        errors.append(
            f"expected one of {workload.expected_exact!r}, observed {observed_candidates!r}"
        )

    cache_hit = "[cache] hit" in stderr_text or "[cache] prepared image accepted" in stderr_text
    if engine.kind == "dmrun" and not is_warmup and require_cache_hit and not cache_hit:
        errors.append("expected DMRun parse cache hit (`[cache] hit`) after warmup")

    return cache_hit, matched, errors


def resolve_byond_tools(path_str: str) -> tuple[Path, Path, Path]:
    """Resolve (DreamMaker, DreamDaemon, bin_dir) from a BYOND dir or executable path."""
    p = Path(path_str).expanduser().resolve()
    candidates: list[Path] = []
    if p.is_file():
        candidates.append(p.parent)
    elif p.is_dir():
        candidates.extend([p, p / "bin", p / "byond" / "bin"])
    for bin_dir in candidates:
        dm = bin_dir / "DreamMaker"
        dd = bin_dir / "DreamDaemon"
        if dm.is_file() and dd.is_file():
            return dm, dd, bin_dir
    raise FileNotFoundError(
        f"Could not find DreamMaker and DreamDaemon under {path_str!r}"
    )


def compile_dmb_for_byond(
    dm_bin: Path,
    bin_dir: Path,
    dme_src: Path,
    build_dir: Path,
    timeout_secs: float,
) -> Path:
    build_dir.mkdir(parents=True, exist_ok=True)
    staged_dme = build_dir / dme_src.name
    shutil.copy2(dme_src, staged_dme)
    env = os.environ.copy()
    existing_ld = env.get("LD_LIBRARY_PATH", "")
    env["LD_LIBRARY_PATH"] = f"{bin_dir}:{existing_ld}" if existing_ld else str(bin_dir)
    env["PATH"] = f"{bin_dir}:{env.get('PATH', '')}"
    proc = subprocess.run(
        [str(dm_bin), staged_dme.name],
        cwd=str(build_dir),
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        timeout=timeout_secs,
        check=False,
    )
    dmb = staged_dme.with_suffix(".dmb")
    if proc.returncode != 0 or not dmb.is_file():
        raise RuntimeError(
            f"DreamMaker failed for {dme_src.name} (exit {proc.returncode}):\n{proc.stdout}"
        )
    return dmb


def summarize_samples(samples: list[RunSample]) -> dict[str, Any]:
    measured = [s for s in samples if not s.is_warmup]
    cpu_vals = [s.cpu_ms for s in measured]
    wall_vals = [s.wall_ms for s in measured]
    user_vals = [s.user_ms for s in measured]
    sys_vals = [s.sys_ms for s in measured]
    cache_hits = sum(1 for s in measured if s.cache_hit)
    all_errors = [
        {"round": s.round_index, "warmup": s.is_warmup, "errors": s.errors}
        for s in samples
        if s.errors
    ]

    def _stats(vals: list[float]) -> dict[str, float]:
        if not vals:
            return {"median": 0.0, "mean": 0.0, "min": 0.0, "max": 0.0, "stdev": 0.0}
        return {
            "median": round(statistics.median(vals), 3),
            "mean": round(statistics.fmean(vals), 3),
            "min": round(min(vals), 3),
            "max": round(max(vals), 3),
            "stdev": round(statistics.stdev(vals), 3) if len(vals) > 1 else 0.0,
        }

    return {
        "ok": len(all_errors) == 0,
        "rounds": len(measured),
        "warmup_rounds": sum(1 for s in samples if s.is_warmup),
        "cache_hits": cache_hits,
        "cache_total": len(measured),
        "cpu_ms": _stats(cpu_vals),
        "wall_ms": _stats(wall_vals),
        "user_ms": _stats(user_vals),
        "sys_ms": _stats(sys_vals),
        "matched_output": measured[-1].matched_output if measured else None,
        "errors": all_errors,
        "samples": [
            {
                "round": s.round_index,
                "warmup": s.is_warmup,
                "exit_code": s.exit_code,
                "timed_out": s.timed_out,
                "cpu_ms": round(s.cpu_ms, 3),
                "user_ms": round(s.user_ms, 3),
                "sys_ms": round(s.sys_ms, 3),
                "wall_ms": round(s.wall_ms, 3),
                "cache_hit": s.cache_hit,
                "matched_output": s.matched_output,
                "errors": s.errors,
            }
            for s in samples
        ],
    }


def format_markdown_report(report: dict[str, Any]) -> str:
    meta = report["meta"]
    engines: list[dict[str, Any]] = report["engines"]
    workloads: list[dict[str, Any]] = report["workloads"]
    results: dict[str, dict[str, Any]] = report["results"]

    lines: list[str] = []
    lines.append("# DMRun VM Benchmark Report")
    lines.append("")
    lines.append(f"- **Timestamp (UTC)**: `{meta['timestamp_utc']}`")
    lines.append(f"- **Host**: `{meta['platform']}` (`{meta['machine']}`)")
    lines.append(
        f"- **Schedule**: `{meta['warmup']}` warmup + `{meta['rounds']}` measured round(s)"
        + (f", pinned to CPU `{meta['cpu_pin']}`" if meta["cpu_pin"] is not None else "")
    )
    jit_note = ""
    if meta["dmrun_jit_compiled"] is True:
        jit_note = " (compiled WITH `--features jit`)"
    elif meta["dmrun_jit_compiled"] is False:
        jit_note = " (compiled WITHOUT `--features jit`; `DMRUN_JIT=1` runs interpreter)"
    lines.append(f"- **DMRun**: `{meta['dmrun_binary']}`{jit_note}")
    lines.append("")

    # Table 1: Workload digests and verified outputs
    lines.append("## Workloads")
    lines.append("")
    lines.append("| Workload | File | SHA-256 (12) | Verified Output |")
    lines.append("| :--- | :--- | :--- | :--- |")
    for wl in workloads:
        lines.append(
            f"| `{wl['name']}` | `{wl['file']}` | `{wl['sha256'][:12]}` | `{wl['verified_output'] or 'FAILED'}` |"
        )
    lines.append("")

    # Table 2: Per-workload, per-engine CPU & wall summary
    has_no_jit = any(e["key"] == "dmrun-no-jit" for e in engines)
    has_dd = any(e["key"] == "dreamdaemon" for e in engines)

    header = "| Workload | Engine | Median CPU (ms) | CPU Min..Max (ms) | Median Wall (ms) | Cache Hits |"
    sep = "| :--- | :--- | ---: | ---: | ---: | :---: |"
    if has_no_jit:
        header += " vs JIT-off |"
        sep += " ---: |"
    if has_dd:
        header += " vs DreamDaemon |"
        sep += " ---: |"
    header += " Status |"
    sep += " :---: |"

    lines.append("## Results")
    lines.append("")
    lines.append(header)
    lines.append(sep)

    for wl in workloads:
        wname = wl["name"]
        wl_res = results[wname]
        no_jit_cpu = (
            wl_res["dmrun-no-jit"]["cpu_ms"]["median"]
            if has_no_jit and "dmrun-no-jit" in wl_res
            else 0.0
        )
        dd_cpu = (
            wl_res["dreamdaemon"]["cpu_ms"]["median"]
            if has_dd and "dreamdaemon" in wl_res
            else 0.0
        )

        for eng in engines:
            ekey = eng["key"]
            entry = wl_res[ekey]
            cpu = entry["cpu_ms"]
            wall = entry["wall_ms"]
            cache_col = (
                f"{entry['cache_hits']}/{entry['cache_total']}"
                if eng["kind"] == "dmrun"
                else "n/a"
            )
            row = (
                f"| `{wname}` | {eng['label']} | {cpu['median']:.2f} | "
                f"{cpu['min']:.2f}..{cpu['max']:.2f} | {wall['median']:.2f} | {cache_col} |"
            )
            if has_no_jit:
                if ekey == "dmrun-no-jit":
                    row += " 1.00x |"
                elif cpu["median"] > 0.0 and no_jit_cpu > 0.0:
                    row += f" {no_jit_cpu / cpu['median']:.2f}x |"
                else:
                    row += " n/a |"
            if has_dd:
                if ekey == "dreamdaemon":
                    row += " 1.00x |"
                elif cpu["median"] > 0.0 and dd_cpu > 0.0:
                    row += f" {dd_cpu / cpu['median']:.2f}x |"
                else:
                    row += " n/a |"
            status = "PASS" if entry["ok"] else "FAIL"
            row += f" {status} |"
            lines.append(row)

    if not report["all_ok"]:
        lines.append("")
        lines.append("## Verification Failures")
        lines.append("")
        for wl in workloads:
            wname = wl["name"]
            for eng in engines:
                entry = results[wname][eng["key"]]
                if not entry["ok"]:
                    for err_rec in entry["errors"]:
                        kind = "warmup" if err_rec["warmup"] else f"round {err_rec['round']}"
                        lines.append(
                            f"- `{wname}` / **{eng['label']}** ({kind}): "
                            + "; ".join(err_rec["errors"])
                        )

    return "\n".join(lines) + "\n"


def write_tsv_report(path: Path, report: dict[str, Any]) -> None:
    cols = [
        "workload",
        "sha256",
        "engine_key",
        "engine_label",
        "rounds",
        "median_cpu_ms",
        "mean_cpu_ms",
        "min_cpu_ms",
        "max_cpu_ms",
        "stdev_cpu_ms",
        "median_wall_ms",
        "mean_wall_ms",
        "min_wall_ms",
        "max_wall_ms",
        "cache_hits",
        "cache_total",
        "verified_output",
        "ok",
    ]
    rows = ["\t".join(cols)]
    engines = report["engines"]
    results = report["results"]
    for wl in report["workloads"]:
        wname = wl["name"]
        for eng in engines:
            entry = results[wname][eng["key"]]
            cpu = entry["cpu_ms"]
            wall = entry["wall_ms"]
            rows.append(
                "\t".join(
                    [
                        wname,
                        wl["sha256"],
                        eng["key"],
                        eng["label"],
                        str(entry["rounds"]),
                        f"{cpu['median']:.3f}",
                        f"{cpu['mean']:.3f}",
                        f"{cpu['min']:.3f}",
                        f"{cpu['max']:.3f}",
                        f"{cpu['stdev']:.3f}",
                        f"{wall['median']:.3f}",
                        f"{wall['mean']:.3f}",
                        f"{wall['min']:.3f}",
                        f"{wall['max']:.3f}",
                        str(entry["cache_hits"]),
                        str(entry["cache_total"]),
                        str(entry["matched_output"] or ""),
                        "1" if entry["ok"] else "0",
                    ]
                )
            )
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("\n".join(rows) + "\n", encoding="utf-8")


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    root = repo_root()
    parser = argparse.ArgumentParser(
        description="Reproducible multi-engine DM VM benchmark harness.",
    )
    parser.add_argument(
        "--dmrun",
        type=Path,
        default=None,
        help="Path to dmrun executable (auto-detected under target/release/dmrun if omitted).",
    )
    parser.add_argument(
        "--bench-dir",
        type=Path,
        default=root / "examples" / "bench",
        help="Directory containing benchmark .dme workloads (default: examples/bench).",
    )
    parser.add_argument(
        "--workloads",
        type=str,
        default=",".join(DEFAULT_WORKLOAD_ORDER),
        help="Comma-separated workload names to run (default: all 6).",
    )
    parser.add_argument(
        "--rounds",
        type=int,
        default=5,
        help="Number of measured rounds per engine/workload (default: 5).",
    )
    parser.add_argument(
        "--warmup",
        type=int,
        default=1,
        help="Number of warmup rounds per engine/workload (default: 1).",
    )
    parser.add_argument(
        "--cpu",
        type=int,
        default=None,
        help="Pin benchmark harness and child processes to a single Linux CPU core ID.",
    )
    parser.add_argument(
        "--timeout",
        type=float,
        default=120.0,
        help="Timeout in seconds per process invocation (default: 120).",
    )
    parser.add_argument(
        "--dreamdaemon",
        type=str,
        default=None,
        help="Optional BYOND bin directory (containing DreamMaker & DreamDaemon) to compare.",
    )
    parser.add_argument(
        "--within",
        type=Path,
        default=None,
        help="Optional `within` binary path to compare.",
    )
    parser.add_argument(
        "--within-args",
        type=str,
        default="{dme}",
        help="Space-separated argument template for --within (supports {dme} and {dmb}; default: '{dme}').",
    )
    parser.add_argument(
        "--include-ast",
        action="store_true",
        help="Also benchmark DMRun AST interpreter mode (DMRUN_VM=0).",
    )
    parser.add_argument(
        "--jit-threshold",
        type=int,
        default=None,
        help="Optional DMRUN_JIT_THRESHOLD override for DMRun JIT mode.",
    )
    parser.add_argument(
        "--no-cache-check",
        action="store_true",
        help="Skip requiring `[cache] hit` on measured DMRun rounds after warmup.",
    )
    parser.add_argument(
        "--json",
        type=Path,
        default=None,
        help="Write machine-readable JSON benchmark report to this path.",
    )
    parser.add_argument(
        "--tsv",
        type=Path,
        default=None,
        help="Write machine-readable TSV summary table to this path.",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    if args.rounds < 1:
        print("ERROR: --rounds must be >= 1", file=sys.stderr)
        return 2
    if args.warmup < 0:
        print("ERROR: --warmup must be >= 0", file=sys.stderr)
        return 2
    if args.timeout <= 0:
        print("ERROR: --timeout must be > 0", file=sys.stderr)
        return 2

    if args.cpu is not None:
        if not hasattr(os, "sched_setaffinity"):
            print("ERROR: --cpu pinning requires Linux os.sched_setaffinity", file=sys.stderr)
            return 2
        try:
            os.sched_setaffinity(0, {args.cpu})
        except OSError as exc:
            print(f"ERROR: failed to pin to CPU {args.cpu}: {exc}", file=sys.stderr)
            return 2

    root = repo_root()
    dmrun_bin = args.dmrun.expanduser().resolve() if args.dmrun else detect_dmrun_binary(root)
    if dmrun_bin is None or not dmrun_bin.is_file():
        print(
            "ERROR: could not locate dmrun binary. Pass --dmrun <path> or run `cargo build --release -p dmrun`.",
            file=sys.stderr,
        )
        return 2

    selected_names = [w.strip() for w in args.workloads.split(",") if w.strip()]
    unknown = [w for w in selected_names if w not in WORKLOADS]
    if unknown:
        print(
            f"ERROR: unknown workload(s): {', '.join(unknown)}. Valid: {', '.join(WORKLOADS)}",
            file=sys.stderr,
        )
        return 2
    selected_workloads = [WORKLOADS[w] for w in selected_names]

    bench_dir = args.bench_dir.expanduser().resolve()
    workload_paths: dict[str, Path] = {}
    workload_digests: dict[str, str] = {}
    for wl in selected_workloads:
        p = bench_dir / wl.filename
        if not p.is_file():
            print(f"ERROR: missing benchmark file: {p}", file=sys.stderr)
            return 2
        workload_paths[wl.name] = p
        workload_digests[wl.name] = sha256_file(p)

    jit_env: dict[str, str] = {"DMRUN_VM": "1", "DMRUN_JIT": "1"}
    if args.jit_threshold is not None:
        jit_env["DMRUN_JIT_THRESHOLD"] = str(args.jit_threshold)

    engines: list[EngineConfig] = [
        EngineConfig(
            key="dmrun-jit",
            label="DMRun JIT",
            kind="dmrun",
            binary=dmrun_bin,
            env_overrides=jit_env,
        ),
        EngineConfig(
            key="dmrun-no-jit",
            label="DMRun JIT off",
            kind="dmrun",
            binary=dmrun_bin,
            env_overrides={"DMRUN_VM": "1", "DMRUN_JIT": "0"},
        ),
    ]
    if args.include_ast:
        engines.append(
            EngineConfig(
                key="dmrun-ast",
                label="DMRun AST",
                kind="dmrun",
                binary=dmrun_bin,
                env_overrides={"DMRUN_VM": "0", "DMRUN_JIT": "0"},
            )
        )

    dm_compiler: Path | None = None
    byond_bin_dir: Path | None = None
    if args.dreamdaemon:
        try:
            dm_compiler, dd_bin, byond_bin_dir = resolve_byond_tools(args.dreamdaemon)
        except FileNotFoundError as exc:
            print(f"ERROR: {exc}", file=sys.stderr)
            return 2
        engines.append(
            EngineConfig(
                key="dreamdaemon",
                label="BYOND DreamDaemon",
                kind="dreamdaemon",
                binary=dd_bin,
                extra_bin_dir=byond_bin_dir,
            )
        )

    if args.within:
        within_bin = args.within.expanduser().resolve()
        if not within_bin.is_file():
            print(f"ERROR: --within binary not found: {within_bin}", file=sys.stderr)
            return 2
        engines.append(
            EngineConfig(
                key="within",
                label="Within",
                kind="within",
                binary=within_bin,
                within_args_template=args.within_args,
            )
        )

    require_cache_hit = (not args.no_cache_check) and (args.warmup >= 1)
    results: dict[str, dict[str, Any]] = {}
    verified_outputs: dict[str, str | None] = {}
    all_ok = True

    with tempfile.TemporaryDirectory(prefix="dmrun-bench-vm-") as tmp_str:
        tmp_dir = Path(tmp_str)
        cache_dir = tmp_dir / "dmrun-cache"
        cache_dir.mkdir(parents=True, exist_ok=True)
        compiled_dmbs: dict[str, Path] = {}

        if dm_compiler is not None and byond_bin_dir is not None:
            for wl in selected_workloads:
                dmb_dir = tmp_dir / "byond-build" / wl.name
                compiled_dmbs[wl.name] = compile_dmb_for_byond(
                    dm_compiler,
                    byond_bin_dir,
                    workload_paths[wl.name],
                    dmb_dir,
                    args.timeout,
                )

        for wl in selected_workloads:
            wname = wl.name
            dme_path = workload_paths[wname]
            results[wname] = {}
            verified_outputs[wname] = None

            for eng in engines:
                samples: list[RunSample] = []
                total_iters = args.warmup + args.rounds
                for idx in range(total_iters):
                    is_warmup = idx < args.warmup
                    round_num = idx - args.warmup + 1

                    if eng.kind == "dmrun":
                        cmd = [
                            str(eng.binary),
                            "run",
                            str(dme_path),
                            "--headless",
                            "--fast",
                            "--warm-next-round",
                            "off",
                        ]
                        env = clean_dmrun_env(cache_dir, eng.env_overrides)
                        run_cwd = tmp_dir
                    elif eng.kind == "dreamdaemon":
                        dmb = compiled_dmbs[wname]
                        cmd = [
                            str(eng.binary),
                            dmb.name,
                            "-close",
                            "-invisible",
                            "-quiet",
                            "-safe",
                            "-ip",
                            "127.0.0.1",
                        ]
                        env = os.environ.copy()
                        assert eng.extra_bin_dir is not None
                        existing_ld = env.get("LD_LIBRARY_PATH", "")
                        env["LD_LIBRARY_PATH"] = (
                            f"{eng.extra_bin_dir}:{existing_ld}"
                            if existing_ld
                            else str(eng.extra_bin_dir)
                        )
                        run_cwd = dmb.parent
                    else:
                        dmb_str = str(compiled_dmbs[wname]) if wname in compiled_dmbs else ""
                        rendered_args = [
                            tok.format(dme=str(dme_path), dmb=dmb_str)
                            for tok in eng.within_args_template.split()
                        ]
                        cmd = [str(eng.binary), *rendered_args]
                        env = os.environ.copy()
                        run_cwd = tmp_dir

                    (
                        exit_code,
                        timed_out,
                        wall_ms,
                        cpu_ms,
                        user_ms,
                        sys_ms,
                        stdout_text,
                        stderr_text,
                    ) = run_measured_process(
                        cmd,
                        cwd=run_cwd,
                        env=env,
                        timeout_secs=args.timeout,
                    )
                    cache_hit, matched, errors = verify_output(
                        wl,
                        eng,
                        is_warmup=is_warmup,
                        require_cache_hit=require_cache_hit,
                        exit_code=exit_code,
                        timed_out=timed_out,
                        stdout_text=stdout_text,
                        stderr_text=stderr_text,
                    )
                    samples.append(
                        RunSample(
                            round_index=round_num if not is_warmup else -(args.warmup - idx),
                            is_warmup=is_warmup,
                            exit_code=exit_code,
                            timed_out=timed_out,
                            wall_ms=wall_ms,
                            cpu_ms=cpu_ms,
                            user_ms=user_ms,
                            sys_ms=sys_ms,
                            cache_hit=cache_hit,
                            matched_output=matched,
                            errors=errors,
                        )
                    )
                    if matched and verified_outputs[wname] is None:
                        verified_outputs[wname] = matched

                summary = summarize_samples(samples)
                if not summary["ok"]:
                    all_ok = False
                results[wname][eng.key] = summary

    report: dict[str, Any] = {
        "schema_version": 1,
        "all_ok": all_ok,
        "meta": {
            "timestamp_utc": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
            "platform": platform.platform(),
            "machine": platform.machine(),
            "python": platform.python_version(),
            "dmrun_binary": str(dmrun_bin),
            "dmrun_jit_compiled": detect_dmrun_jit_compiled(dmrun_bin),
            "rounds": args.rounds,
            "warmup": args.warmup,
            "cpu_pin": args.cpu,
            "timeout_secs": args.timeout,
            "require_cache_hit": require_cache_hit,
        },
        "engines": [
            {"key": e.key, "label": e.label, "kind": e.kind, "binary": str(e.binary)}
            for e in engines
        ],
        "workloads": [
            {
                "name": wl.name,
                "file": wl.filename,
                "description": wl.description,
                "sha256": workload_digests[wl.name],
                "verified_output": verified_outputs[wl.name],
            }
            for wl in selected_workloads
        ],
        "results": results,
    }

    markdown = format_markdown_report(report)
    sys.stdout.write(markdown)

    if args.json:
        args.json.parent.mkdir(parents=True, exist_ok=True)
        args.json.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")

    if args.tsv:
        write_tsv_report(args.tsv, report)

    return 0 if all_ok else 1


if __name__ == "__main__":
    raise SystemExit(main())
