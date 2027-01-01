#!/usr/bin/env python3
"""Differential compatibility test runner for `auxtools/naptime` on DMRun.

Runs `naptime.dme` headlessly on DMRun (`--headless --fast --warm-next-round off`)
in an isolated scratch copy (never dirtying the naptime checkout), parses all
structured naptime case statuses (`PASS`, `FAIL`, `ERROR`, `XFAIL`, `XPASS`,
`SKIP`, `UNSUPPORTED`, `UNAVAILABLE`), separates runtime errors and VM defects,
refuses to silently pass truncated/aborted logs, and supports baseline regression
gating (`--baseline` / `--write-baseline`) plus normal/shuffle/both test order.

Python 3 standard library only (zero third-party dependencies).
"""

from __future__ import annotations

import argparse
from collections import Counter
from dataclasses import dataclass, field
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time
from typing import Any

NAPTIME_REPO_URL = "https://github.com/auxtools/naptime"

CASE_STATUSES = (
    "PASS",
    "FAIL",
    "ERROR",
    "XFAIL",
    "XPASS",
    "SKIP",
    "UNSUPPORTED",
    "UNAVAILABLE",
)

CASE_LINE_RE = re.compile(
    r"^(PASS|FAIL|ERROR|XFAIL|XPASS|SKIP|UNSUPPORTED|UNAVAILABLE)\s+(\S+)(?:\s{2,}(.*))?$"
)
BANNER_RE = re.compile(r"^naptime\s+DM\s+\S+\s+DD\s+\S+.*$")
SEED_RE = re.compile(r"^SEED\s+(\d+)$")
SUMMARY_RE = re.compile(
    r"^(\d+)\s+passed\s+(\d+)\s+failed\s+(\d+)\s+errors\s+(\d+)\s+known\s+"
    r"(\d+)\s+unexpected passes\s+(\d+)\s+skipped\s+(\d+)\s+unsupported\s+(\d+)\s+unavailable$"
)
CHECKS_RE = re.compile(r"^(\d+)\s+checks\s+(\d+)\s+mismatches\s+(\d+)\s+exceptions$")
RESULT_RE = re.compile(r"^RESULT\s+(PASS|FAIL|ERROR|NEUTRAL)$")

RUNTIME_ERROR_RE = re.compile(
    r"^(?:runtime error(?:\s+at\b|:)|BUG:)",
    re.IGNORECASE,
)
VM_DEFECT_RE = re.compile(
    r"(?:\bvm\s+defect\b|\[dmrun\]\s+internal error\b|\bpanicked at\b|thread '[^']+' panicked)",
    re.IGNORECASE,
)
PARSE_ERROR_RE = re.compile(
    r"(?:^\[parse\]\s+\d+\s+errors\b|\bfatal parse error\b|world failed to parse|^[^\s:]+\.dm[e]?:\d+:\d+:\s*error:)",
    re.IGNORECASE,
)

# Severity rank for baseline regression comparison (lower is better).
STATUS_SEVERITY: dict[str, int] = {
    "PASS": 0,
    "XFAIL": 0,
    "UNSUPPORTED": 0,
    "UNAVAILABLE": 0,
    "XPASS": 1,
    "SKIP": 1,
    "FAIL": 2,
    "ERROR": 3,
}


@dataclass
class CaseRecord:
    case_id: str
    status: str
    reason: str = ""
    details: list[str] = field(default_factory=list)


@dataclass
class ParsedNaptimeRun:
    order: str
    seed: int | None
    exit_code: int
    timed_out: bool
    wall_ms: float
    banner: str | None = None
    reported_seed: int | None = None
    cases: dict[str, CaseRecord] = field(default_factory=dict)
    case_order: list[str] = field(default_factory=list)
    counts: dict[str, int] = field(
        default_factory=lambda: {status: 0 for status in CASE_STATUSES}
    )
    summary_counts: dict[str, int] | None = None
    check_totals: dict[str, int] | None = None
    result_line: str | None = None
    done_seen: bool = False
    runtime_errors: list[str] = field(default_factory=list)
    vm_defects: list[str] = field(default_factory=list)
    parse_errors: list[str] = field(default_factory=list)
    post_done_diagnostics: list[str] = field(default_factory=list)
    truncated: bool = False
    truncation_reasons: list[str] = field(default_factory=list)
    last_case_id: str | None = None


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


def dm_escape(value: str) -> str:
    return value.replace("\\", "\\\\").replace('"', '\\"')


def stage_naptime_workdir(
    naptime_dir: Path,
    stage_dir: Path,
    *,
    params: dict[str, str],
) -> Path:
    """Copy naptime files into a scratch directory and inject world.params keys cleanly."""
    required = ["naptime.dme", "framework", "compat", "tests"]
    for item in required:
        src = naptime_dir / item
        if not src.exists():
            raise FileNotFoundError(
                f"Expected `{item}` inside naptime directory `{naptime_dir}`"
            )
        dst = stage_dir / item
        if src.is_dir():
            shutil.copytree(src, dst)
        else:
            shutil.copy2(src, dst)

    isolated = naptime_dir / "isolated"
    if isolated.is_dir():
        shutil.copytree(isolated, stage_dir / "isolated")

    staged_dme = stage_dir / "naptime.dme"
    if params:
        original = staged_dme.read_text(encoding="utf-8")
        # Inject parameter initialization at the top of /world/New() before nt_start().
        # DMRun initializes world.params as a mutable list without a CLI -params flag,
        # so mutating world.params[k] = v inside the scratch copy enables verbose/seed/filter.
        match = re.search(r"^(/world/New\(\)\r?\n)([ \t]+)nt_start\(\)", original, re.M)
        if not match:
            raise RuntimeError(
                "Could not locate `/world/New()` -> `nt_start()` entry point in naptime.dme"
            )
        indent = match.group(2)
        param_lines = "".join(
            f'{indent}world.params["{dm_escape(k)}"] = "{dm_escape(v)}"\n'
            for k, v in params.items()
        )
        patched = (
            original[: match.start(2)]
            + param_lines
            + original[match.start(2) :]
        )
        staged_dme.write_text(patched, encoding="utf-8")

    return staged_dme


def parse_naptime_output(
    stdout_text: str,
    stderr_text: str,
    *,
    order: str = "normal",
    seed: int | None = None,
    exit_code: int = 0,
    timed_out: bool = False,
    wall_ms: float = 0.0,
    expect_verbose: bool = True,
) -> ParsedNaptimeRun:
    """Parse structured naptime world.log output + DMRun stderr diagnostics."""
    parsed = ParsedNaptimeRun(
        order=order,
        seed=seed,
        exit_code=exit_code,
        timed_out=timed_out,
        wall_ms=wall_ms,
    )

    world_lines: list[str] = []
    other_lines: list[str] = []

    for raw in stdout_text.splitlines():
        line = raw.rstrip("\r")
        if line.startswith("[world.log] "):
            world_lines.append(line[len("[world.log] ") :])
        else:
            # Support raw logs (e.g., DreamDaemon or pre-stripped fixtures) too.
            world_lines.append(line)

    for raw in stderr_text.splitlines():
        line = raw.rstrip("\r")
        other_lines.append(line)

    # Scan stderr (and raw stdout) for engine VM defects, panics, parse errors, runtime errors.
    for line in other_lines:
        stripped = line.strip()
        if not stripped:
            continue
        if VM_DEFECT_RE.search(stripped):
            parsed.vm_defects.append(stripped)
        elif PARSE_ERROR_RE.search(stripped):
            parsed.parse_errors.append(stripped)
        elif RUNTIME_ERROR_RE.search(stripped):
            parsed.runtime_errors.append(stripped)

    active_case: CaseRecord | None = None
    for line in world_lines:
        if not line:
            continue

        if parsed.done_seen:
            stripped_post = line.strip()
            if stripped_post:
                parsed.post_done_diagnostics.append(stripped_post)
                if VM_DEFECT_RE.search(stripped_post):
                    parsed.vm_defects.append(stripped_post)
                elif RUNTIME_ERROR_RE.search(stripped_post):
                    parsed.runtime_errors.append(stripped_post)
            continue

        # Check indented detail lines immediately following a case result line.
        if active_case is not None and line.startswith("  ") and not line.startswith("   "):
            active_case.details.append(line[2:])
            continue

        # Any non-detail line closes active_case attachment.
        active_case = None
        stripped = line.strip()

        if VM_DEFECT_RE.search(stripped):
            parsed.vm_defects.append(stripped)
            continue
        if PARSE_ERROR_RE.search(stripped):
            parsed.parse_errors.append(stripped)
            continue
        if RUNTIME_ERROR_RE.search(stripped):
            parsed.runtime_errors.append(stripped)
            continue

        if parsed.banner is None and BANNER_RE.match(line):
            parsed.banner = line
            continue

        seed_m = SEED_RE.match(line)
        if seed_m:
            parsed.reported_seed = int(seed_m.group(1))
            continue

        sum_m = SUMMARY_RE.match(line)
        if sum_m:
            parsed.summary_counts = {
                "PASS": int(sum_m.group(1)),
                "FAIL": int(sum_m.group(2)),
                "ERROR": int(sum_m.group(3)),
                "XFAIL": int(sum_m.group(4)),
                "XPASS": int(sum_m.group(5)),
                "SKIP": int(sum_m.group(6)),
                "UNSUPPORTED": int(sum_m.group(7)),
                "UNAVAILABLE": int(sum_m.group(8)),
            }
            continue

        chk_m = CHECKS_RE.match(line)
        if chk_m:
            parsed.check_totals = {
                "checks": int(chk_m.group(1)),
                "mismatches": int(chk_m.group(2)),
                "exceptions": int(chk_m.group(3)),
            }
            continue

        res_m = RESULT_RE.match(line)
        if res_m:
            parsed.result_line = res_m.group(1)
            continue

        if line == "DONE":
            parsed.done_seen = True
            continue

        case_m = CASE_LINE_RE.match(line)
        if case_m:
            status = case_m.group(1)
            case_id = case_m.group(2)
            reason = (case_m.group(3) or "").strip()
            rec = CaseRecord(case_id=case_id, status=status, reason=reason)
            # Track duplicate IDs cleanly without silently losing the worst outcome.
            if case_id not in parsed.cases:
                parsed.case_order.append(case_id)
                parsed.cases[case_id] = rec
            else:
                prev = parsed.cases[case_id]
                if STATUS_SEVERITY.get(status, 3) >= STATUS_SEVERITY.get(prev.status, 0):
                    parsed.cases[case_id] = rec
            parsed.counts[status] += 1
            parsed.last_case_id = case_id
            active_case = rec
            continue

    # Detect truncated or aborted runs (never silently pass a premature exit!).
    reasons: list[str] = []
    if timed_out:
        reasons.append("process timed out before completing")
    if exit_code != 0:
        reasons.append(f"non-zero exit code ({exit_code})")
    if parsed.banner is None:
        reasons.append("missing `naptime DM ... DD ...` startup banner")
    if parsed.summary_counts is None:
        reasons.append("missing final summary counts line")
    if parsed.result_line is None:
        reasons.append("missing `RESULT ...` trailer line")
    if not parsed.done_seen:
        reasons.append("missing final `DONE` sentinel")
    if seed is not None and parsed.reported_seed != seed:
        reasons.append(f"expected `SEED {seed}`, observed {parsed.reported_seed!r}")

    if parsed.summary_counts is not None:
        if expect_verbose:
            for status in CASE_STATUSES:
                if parsed.counts[status] != parsed.summary_counts[status]:
                    reasons.append(
                        f"parsed {status} count ({parsed.counts[status]}) != summary count ({parsed.summary_counts[status]})"
                    )
        else:
            # Even in non-verbose mode, FAIL/ERROR/XPASS/SKIP are always printed.
            for status in ("FAIL", "ERROR", "XPASS", "SKIP"):
                if parsed.counts[status] != parsed.summary_counts[status]:
                    reasons.append(
                        f"parsed {status} count ({parsed.counts[status]}) != summary count ({parsed.summary_counts[status]})"
                    )

    parsed.truncation_reasons = reasons
    parsed.truncated = len(reasons) > 0
    return parsed


def execute_naptime(
    dmrun_bin: Path,
    naptime_dir: Path,
    *,
    order: str,
    seed: int | None,
    filter_prefix: str | None,
    exact: bool,
    timeout_secs: float,
    dmrun_jit: str,
    dmrun_vm: str,
    allow_parse_errors: bool,
) -> ParsedNaptimeRun:
    params: dict[str, str] = {"verbose": "1"}
    if seed is not None:
        params["seed"] = str(seed)
    if filter_prefix:
        params["filter"] = filter_prefix
    if exact:
        params["exact"] = "1"

    with tempfile.TemporaryDirectory(prefix="dmrun-naptime-") as tmp_str:
        tmp_dir = Path(tmp_str)
        stage_dir = tmp_dir / "naptime"
        stage_dir.mkdir(parents=True, exist_ok=True)
        cache_dir = tmp_dir / "dmrun-cache"
        cache_dir.mkdir(parents=True, exist_ok=True)

        staged_dme = stage_naptime_workdir(naptime_dir, stage_dir, params=params)

        cmd = [
            str(dmrun_bin),
            "run",
            str(staged_dme),
            "--headless",
            "--fast",
            "--warm-next-round",
            "off",
        ]
        if allow_parse_errors:
            cmd.append("--allow-parse-errors")

        env = {k: v for k, v in os.environ.items() if not k.startswith("DMRUN_")}
        env["DMRUN_CACHE_DIR"] = str(cache_dir)
        env["DMRUN_VM"] = "1" if dmrun_vm == "on" else "0"
        if dmrun_jit == "on":
            env["DMRUN_JIT"] = "1"
        elif dmrun_jit == "off":
            env["DMRUN_JIT"] = "0"

        t0 = time.monotonic()
        timed_out = False
        try:
            proc = subprocess.run(
                cmd,
                cwd=str(stage_dir),
                env=env,
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
                errors="replace",
                timeout=timeout_secs,
                check=False,
            )
            exit_code = proc.returncode
            stdout_text = proc.stdout
            stderr_text = proc.stderr
        except subprocess.TimeoutExpired as exc:
            timed_out = True
            exit_code = -1
            stdout_text = (
                exc.stdout.decode("utf-8", errors="replace")
                if isinstance(exc.stdout, bytes)
                else (exc.stdout or "")
            )
            stderr_text = (
                exc.stderr.decode("utf-8", errors="replace")
                if isinstance(exc.stderr, bytes)
                else (exc.stderr or "")
            )
        wall_ms = (time.monotonic() - t0) * 1000.0

        # Handle naptime's fallback file log (only used on BYOND 516.1665, harmless to check).
        fallback_log = stage_dir / "naptime.log"
        if fallback_log.is_file() and fallback_log.stat().st_size > 0:
            stdout_text = stdout_text + "\n" + fallback_log.read_text(encoding="utf-8", errors="replace")

    return parse_naptime_output(
        stdout_text,
        stderr_text,
        order=order,
        seed=seed,
        exit_code=exit_code,
        timed_out=timed_out,
        wall_ms=wall_ms,
        expect_verbose=True,
    )


def summarize_failure_categories(run: ParsedNaptimeRun, top_n: int = 12) -> list[dict[str, Any]]:
    by_suite: Counter[str] = Counter()
    by_status: dict[str, Counter[str]] = {}
    samples: dict[str, list[str]] = {}
    for cid in run.case_order:
        rec = run.cases[cid]
        if rec.status in ("FAIL", "ERROR"):
            suite = cid.split("/", 1)[0]
            by_suite[suite] += 1
            by_status.setdefault(suite, Counter())[rec.status] += 1
            sample_list = samples.setdefault(suite, [])
            if len(sample_list) < 3:
                detail = rec.details[0] if rec.details else rec.reason
                sample_list.append(f"{cid} ({rec.status})" + (f": {detail}" if detail else ""))

    out: list[dict[str, Any]] = []
    for suite, total in by_suite.most_common(top_n):
        st = by_status[suite]
        out.append(
            {
                "suite": suite,
                "total": total,
                "fail": st["FAIL"],
                "error": st["ERROR"],
                "samples": samples[suite],
            }
        )
    return out


def diff_against_baseline(
    run: ParsedNaptimeRun,
    baseline_cases: dict[str, str],
    baseline_vm_defects: int = 0,
) -> dict[str, Any]:
    regressions: list[dict[str, str]] = []
    improvements: list[dict[str, str]] = []
    new_passing: list[str] = []
    missing_cases: list[dict[str, str]] = []

    current_cases = {cid: rec.status for cid, rec in run.cases.items()}

    for cid, cur_status in sorted(current_cases.items()):
        if cid not in baseline_cases:
            if STATUS_SEVERITY.get(cur_status, 3) >= 2:
                regressions.append(
                    {"case_id": cid, "before": "MISSING", "after": cur_status}
                )
            elif cur_status == "PASS":
                new_passing.append(cid)
            continue

        prev_status = baseline_cases[cid]
        if prev_status == cur_status:
            continue

        prev_sev = STATUS_SEVERITY.get(prev_status, 3)
        cur_sev = STATUS_SEVERITY.get(cur_status, 3)
        if cur_sev > prev_sev:
            regressions.append(
                {"case_id": cid, "before": prev_status, "after": cur_status}
            )
        elif cur_sev < prev_sev:
            improvements.append(
                {"case_id": cid, "before": prev_status, "after": cur_status}
            )

    for cid, prev_status in sorted(baseline_cases.items()):
        if cid not in current_cases:
            missing_cases.append(
                {"case_id": cid, "before": prev_status, "after": "MISSING"}
            )
            if STATUS_SEVERITY.get(prev_status, 3) == 0:
                regressions.append(
                    {"case_id": cid, "before": prev_status, "after": "MISSING"}
                )

    new_vm_defects = max(0, len(run.vm_defects) - baseline_vm_defects)
    return {
        "regressions": regressions,
        "improvements": improvements,
        "new_passing": new_passing,
        "missing_cases": missing_cases,
        "new_vm_defects": new_vm_defects,
        "has_regressions": bool(regressions) or new_vm_defects > 0 or run.truncated,
    }


def serialize_run(run: ParsedNaptimeRun) -> dict[str, Any]:
    return {
        "order": run.order,
        "seed": run.seed,
        "reported_seed": run.reported_seed,
        "banner": run.banner,
        "exit_code": run.exit_code,
        "timed_out": run.timed_out,
        "wall_ms": round(run.wall_ms, 2),
        "result_line": run.result_line,
        "done_seen": run.done_seen,
        "truncated": run.truncated,
        "truncation_reasons": run.truncation_reasons,
        "last_case_id": run.last_case_id,
        "counts": run.counts,
        "summary_counts": run.summary_counts,
        "check_totals": run.check_totals,
        "runtime_errors": run.runtime_errors,
        "vm_defects": run.vm_defects,
        "parse_errors": run.parse_errors,
        "post_done_diagnostics": run.post_done_diagnostics,
        "failure_categories": summarize_failure_categories(run),
        "cases": {
            cid: {
                "status": run.cases[cid].status,
                "reason": run.cases[cid].reason,
                "details": run.cases[cid].details,
            }
            for cid in run.case_order
        },
    }


def build_baseline_payload(runs: list[ParsedNaptimeRun]) -> dict[str, Any]:
    primary = runs[0]
    return {
        "schema_version": 1,
        "generated_utc": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "banner": primary.banner,
        "counts": primary.counts,
        "vm_defects_count": len(primary.vm_defects),
        "cases": {cid: primary.cases[cid].status for cid in primary.case_order},
    }


def compare_order_divergence(
    normal_run: ParsedNaptimeRun,
    shuffle_run: ParsedNaptimeRun,
) -> list[dict[str, str]]:
    divergences: list[dict[str, str]] = []
    all_ids = sorted(set(normal_run.cases) | set(shuffle_run.cases))
    for cid in all_ids:
        n_st = normal_run.cases[cid].status if cid in normal_run.cases else "MISSING"
        s_st = shuffle_run.cases[cid].status if cid in shuffle_run.cases else "MISSING"
        if n_st != s_st:
            divergences.append({"case_id": cid, "normal": n_st, "shuffle": s_st})
    return divergences


def print_run_summary(
    run: ParsedNaptimeRun,
    *,
    diff: dict[str, Any] | None = None,
    verbose_cases: bool = False,
) -> None:
    label = f"order={run.order}" + (f" seed={run.seed}" if run.seed is not None else "")
    print(f"=== naptime ({label}) ===")
    if run.banner:
        print(f"Banner: {run.banner}")
    print(
        f"Status: result={run.result_line or 'MISSING'}  done={run.done_seen}  "
        f"exit={run.exit_code}  wall={run.wall_ms:.1f}ms  truncated={run.truncated}"
    )

    total_cases = sum(run.counts.values())
    counts_str = "  ".join(f"{st}={run.counts[st]}" for st in CASE_STATUSES)
    print(f"Cases ({total_cases} total): {counts_str}")
    if run.check_totals:
        ct = run.check_totals
        print(
            f"Checks: {ct['checks']} total, {ct['mismatches']} mismatches, {ct['exceptions']} exceptions"
        )
    print(
        f"Diagnostics: runtime_errors={len(run.runtime_errors)}  "
        f"vm_defects={len(run.vm_defects)}  parse_errors={len(run.parse_errors)}  "
        f"post_done={len(run.post_done_diagnostics)}"
    )

    if run.truncated:
        print("TRUNCATED / ABORTED RUN:")
        for reason in run.truncation_reasons:
            print(f"  - {reason}")
        if run.last_case_id:
            print(f"  - last completed case before exit: {run.last_case_id}")

    if run.post_done_diagnostics:
        print("Post-DONE diagnostics (during world shutdown):")
        for item in run.post_done_diagnostics[:10]:
            print(f"  - {item}")
        if len(run.post_done_diagnostics) > 10:
            print(f"  ... ({len(run.post_done_diagnostics) - 10} more)")

    if run.vm_defects:
        print("Engine VM defects / panics:")
        for item in run.vm_defects[:10]:
            print(f"  - {item}")
        if len(run.vm_defects) > 10:
            print(f"  ... ({len(run.vm_defects) - 10} more)")

    if run.parse_errors:
        print("Parse errors:")
        for item in run.parse_errors[:10]:
            print(f"  - {item}")

    if run.runtime_errors:
        print("Uncaught runtime errors (outside case log):")
        for item in run.runtime_errors[:10]:
            print(f"  - {item}")
        if len(run.runtime_errors) > 10:
            print(f"  ... ({len(run.runtime_errors) - 10} more)")

    categories = summarize_failure_categories(run)
    if categories:
        print("Top failure categories:")
        for cat in categories:
            print(
                f"  - {cat['suite']}: {cat['total']} "
                f"(FAIL={cat['fail']}, ERROR={cat['error']})"
            )
            for sample in cat["samples"]:
                print(f"      {sample}")

    if verbose_cases:
        failing = [
            run.cases[cid]
            for cid in run.case_order
            if run.cases[cid].status in ("FAIL", "ERROR", "XPASS", "SKIP")
        ]
        if failing:
            print("All non-passing cases:")
            for rec in failing:
                print(
                    f"  {rec.status} {rec.case_id}"
                    + (f"  {rec.reason}" if rec.reason else "")
                )
                for detail in rec.details:
                    print(f"    {detail}")

    if diff is not None:
        print(
            f"Baseline diff: regressions={len(diff['regressions'])}  "
            f"improvements={len(diff['improvements'])}  "
            f"new_passing={len(diff['new_passing'])}  "
            f"missing={len(diff['missing_cases'])}  "
            f"new_vm_defects={diff['new_vm_defects']}"
        )
        if diff["regressions"]:
            print("NEW REGRESSIONS vs baseline:")
            for item in diff["regressions"][:30]:
                print(f"  - {item['case_id']}: {item['before']} -> {item['after']}")
            if len(diff["regressions"]) > 30:
                print(f"  ... ({len(diff['regressions']) - 30} more)")
        if diff["improvements"]:
            print("Improvements vs baseline:")
            for item in diff["improvements"][:20]:
                print(f"  + {item['case_id']}: {item['before']} -> {item['after']}")
            if len(diff["improvements"]) > 20:
                print(f"  ... ({len(diff['improvements']) - 20} more)")
    print()


def maybe_clone_naptime(clone_to: Path) -> Path:
    clone_to = clone_to.expanduser().resolve()
    if (clone_to / "naptime.dme").is_file():
        return clone_to
    if clone_to.exists() and any(clone_to.iterdir()):
        raise RuntimeError(
            f"--clone-to target `{clone_to}` already exists and is non-empty without naptime.dme"
        )
    clone_to.parent.mkdir(parents=True, exist_ok=True)
    proc = subprocess.run(
        ["git", "clone", "--depth", "1", NAPTIME_REPO_URL, str(clone_to)],
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        raise RuntimeError(
            f"git clone {NAPTIME_REPO_URL} -> {clone_to} failed (exit {proc.returncode}):\n{proc.stdout}"
        )
    return clone_to


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Run auxtools/naptime compatibility suite against DMRun.",
    )
    parser.add_argument(
        "--dmrun",
        type=Path,
        default=None,
        help="Path to dmrun executable (auto-detected under target/release/dmrun if omitted).",
    )
    parser.add_argument(
        "--naptime-dir",
        type=Path,
        default=None,
        help="Path to local checkout of https://github.com/auxtools/naptime.",
    )
    parser.add_argument(
        "--clone-to",
        type=Path,
        default=None,
        help="Optional directory to shallow-clone auxtools/naptime into if not present.",
    )
    parser.add_argument(
        "--order",
        choices=("normal", "shuffle", "both"),
        default="normal",
        help="Test execution order: normal, shuffle, or both (default: normal).",
    )
    parser.add_argument(
        "--seed",
        type=int,
        default=1337,
        help="Shuffle seed in 0..32767 (used for --order shuffle|both; default: 1337).",
    )
    parser.add_argument(
        "--filter",
        dest="filter_prefix",
        type=str,
        default=None,
        help="Optional naptime case prefix filter (e.g. `lists` or `operators`).",
    )
    parser.add_argument(
        "--exact",
        action="store_true",
        help="Require exact case ID match for --filter.",
    )
    parser.add_argument(
        "--baseline",
        type=Path,
        default=None,
        help="Baseline JSON file; fail only on NEW regressions (or truncated/crashed runs).",
    )
    parser.add_argument(
        "--write-baseline",
        type=Path,
        default=None,
        help="Write current run's case statuses as a baseline JSON file.",
    )
    parser.add_argument(
        "--json",
        type=Path,
        default=None,
        help="Write full structured JSON report to this path.",
    )
    parser.add_argument(
        "--timeout",
        type=float,
        default=120.0,
        help="Subprocess timeout in seconds per run (default: 120).",
    )
    parser.add_argument(
        "--dmrun-jit",
        choices=("auto", "on", "off"),
        default="auto",
        help="Control DMRUN_JIT env var (default: auto).",
    )
    parser.add_argument(
        "--dmrun-vm",
        choices=("on", "off"),
        default="on",
        help="Control DMRUN_VM env var (default: on).",
    )
    parser.add_argument(
        "--allow-parse-errors",
        action="store_true",
        help="Pass --allow-parse-errors to dmrun.",
    )
    parser.add_argument(
        "--verbose-cases",
        action="store_true",
        help="Print every failing/erroring/xpass/skip case and its detail lines.",
    )
    parser.add_argument(
        "--parse-log",
        type=Path,
        default=None,
        help="Offline mode: parse an already-captured naptime log file instead of running dmrun.",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    if not (0 <= args.seed <= 32767):
        print("ERROR: --seed must be an integer between 0 and 32767", file=sys.stderr)
        return 2
    if args.exact and not args.filter_prefix:
        print("ERROR: --exact requires --filter", file=sys.stderr)
        return 2
    if args.timeout <= 0:
        print("ERROR: --timeout must be > 0", file=sys.stderr)
        return 2

    baseline_cases: dict[str, str] | None = None
    baseline_vm_defects = 0
    if args.baseline:
        baseline_path = args.baseline.expanduser().resolve()
        if not baseline_path.is_file():
            print(f"ERROR: baseline file not found: {baseline_path}", file=sys.stderr)
            return 2
        baseline_data = json.loads(baseline_path.read_text(encoding="utf-8"))
        baseline_cases = dict(baseline_data.get("cases", {}))
        baseline_vm_defects = int(baseline_data.get("vm_defects_count", 0))

    runs: list[ParsedNaptimeRun] = []
    dmrun_bin: Path | None = None
    naptime_dir: Path | None = None

    if args.parse_log:
        log_path = args.parse_log.expanduser().resolve()
        if not log_path.is_file():
            print(f"ERROR: log file not found: {log_path}", file=sys.stderr)
            return 2
        raw_text = log_path.read_text(encoding="utf-8", errors="replace")
        runs.append(
            parse_naptime_output(
                raw_text,
                "",
                order=args.order,
                seed=args.seed if args.order == "shuffle" else None,
                expect_verbose=True,
            )
        )
    else:
        root = repo_root()
        dmrun_bin = args.dmrun.expanduser().resolve() if args.dmrun else detect_dmrun_binary(root)
        if dmrun_bin is None or not dmrun_bin.is_file():
            print(
                "ERROR: could not locate dmrun binary. Pass --dmrun <path> or run `cargo build --release -p dmrun`.",
                file=sys.stderr,
            )
            return 2

        if args.naptime_dir:
            naptime_dir = args.naptime_dir.expanduser().resolve()
        elif args.clone_to:
            try:
                naptime_dir = maybe_clone_naptime(args.clone_to)
            except RuntimeError as exc:
                print(f"ERROR: {exc}", file=sys.stderr)
                return 2

        if naptime_dir is None or not (naptime_dir / "naptime.dme").is_file():
            print(
                "ERROR: a local checkout of auxtools/naptime is required.\n"
                f"  Clone it with:  git clone --depth 1 {NAPTIME_REPO_URL} /tmp/naptime\n"
                "  Then re-run:    tools/run-naptime.py --naptime-dir /tmp/naptime\n"
                "  Or let this tool clone it automatically with: --clone-to /tmp/naptime",
                file=sys.stderr,
            )
            return 2

        schedule: list[tuple[str, int | None]] = []
        if args.order in ("normal", "both"):
            schedule.append(("normal", None))
        if args.order in ("shuffle", "both"):
            schedule.append(("shuffle", args.seed))

        for order_name, run_seed in schedule:
            run_result = execute_naptime(
                dmrun_bin,
                naptime_dir,
                order=order_name,
                seed=run_seed,
                filter_prefix=args.filter_prefix,
                exact=args.exact,
                timeout_secs=args.timeout,
                dmrun_jit=args.dmrun_jit,
                dmrun_vm=args.dmrun_vm,
                allow_parse_errors=args.allow_parse_errors,
            )
            runs.append(run_result)

    diffs: list[dict[str, Any] | None] = []
    for run in runs:
        diff = (
            diff_against_baseline(run, baseline_cases, baseline_vm_defects)
            if baseline_cases is not None
            else None
        )
        diffs.append(diff)
        print_run_summary(run, diff=diff, verbose_cases=args.verbose_cases)

    order_divergences: list[dict[str, str]] = []
    if len(runs) == 2:
        order_divergences = compare_order_divergence(runs[0], runs[1])
        print(
            f"Order comparison (normal vs shuffle seed={runs[1].seed}): "
            f"{len(order_divergences)} divergence(s)"
        )
        for div in order_divergences[:20]:
            print(f"  - {div['case_id']}: normal={div['normal']} vs shuffle={div['shuffle']}")
        if len(order_divergences) > 20:
            print(f"  ... ({len(order_divergences) - 20} more)")
        print()

    any_truncated = any(r.truncated for r in runs)
    any_vm_defects = any(bool(r.vm_defects) for r in runs)
    any_parse_errors = any(bool(r.parse_errors) for r in runs)

    if args.write_baseline:
        if any_truncated:
            print(
                "ERROR: refusing to write baseline from a truncated/aborted naptime run.",
                file=sys.stderr,
            )
            return 2
        payload = build_baseline_payload(runs)
        args.write_baseline.parent.mkdir(parents=True, exist_ok=True)
        args.write_baseline.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
        print(f"Wrote baseline ({len(payload['cases'])} cases) -> {args.write_baseline}")

    report: dict[str, Any] = {
        "schema_version": 1,
        "timestamp_utc": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "dmrun_binary": str(dmrun_bin) if dmrun_bin else None,
        "naptime_dir": str(naptime_dir) if naptime_dir else None,
        "order": args.order,
        "seed": args.seed if args.order in ("shuffle", "both") else None,
        "filter": args.filter_prefix,
        "runs": [serialize_run(r) for r in runs],
        "baseline_diffs": diffs if baseline_cases is not None else None,
        "order_divergences": order_divergences if len(runs) == 2 else None,
    }

    if args.json:
        args.json.parent.mkdir(parents=True, exist_ok=True)
        args.json.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")

    # Exit code policy:
    # - Truncated / crashed / fatal-parse run -> ALWAYS 2 (hard failure)
    # - With --baseline: 0 if zero new regressions & zero new VM defects & no order divergence; else 1
    # - Without --baseline: 0 if zero FAIL/ERROR/VM defects/order divergence; else 1 (or 2 on VM defect)
    if any_truncated or (any_parse_errors and not args.allow_parse_errors):
        return 2
    if baseline_cases is not None:
        if any(d is not None and d["has_regressions"] for d in diffs):
            return 1
        if order_divergences:
            return 1
        return 0

    if any_vm_defects:
        return 2
    if any(r.counts["FAIL"] > 0 or r.counts["ERROR"] > 0 for r in runs):
        return 1
    if order_divergences:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
