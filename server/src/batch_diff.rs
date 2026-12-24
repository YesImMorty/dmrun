//! High-speed parallel differential test runner (`dmrun batch-diff`).
//!
//! Executes pure stateless DM fixtures directly in-process across a Rayon thread
//! pool (capturing `[world.log]` in memory with zero fork/exec/tempdir overhead
//! and sharing a single parse across `--vm both`), while automatically isolating
//! filesystem-, savefile-, extension-, and process-mutating fixtures in parallel
//! clean workdirs so 100% of the BYOND 516 differential suite passes reliably.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

use anyhow::{bail, Context as _, Result};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use sha1::{Digest as _, Sha1};

use crate::{
    parse_headless_world, run_parsed_headless_case, HeadlessConfig, ParsedHeadlessWorld,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VmSelection {
    On,
    Off,
    Both,
}

impl VmSelection {
    fn modes(self) -> &'static [bool] {
        match self {
            Self::On => &[true],
            Self::Off => &[false],
            Self::Both => &[true, false],
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::Off => "off",
            Self::Both => "both",
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct ManifestEntry {
    pub name: String,
    pub dme: PathBuf,
    pub cwd: Option<PathBuf>,
    pub expected: PathBuf,
}

#[derive(Debug)]
struct BatchOptions {
    dir: PathBuf,
    manifest: Option<PathBuf>,
    vm: VmSelection,
    gc_verify: bool,
    jobs: usize,
    max_ticks: u64,
    json: bool,
    quiet: bool,
    names: Vec<String>,
}

#[derive(Clone, Debug)]
struct DiffCase {
    name: String,
    dme: PathBuf,
    cwd: PathBuf,
    expected: Option<PathBuf>,
    isolated: bool,
    priority: u8,
}

#[derive(Clone, Debug, Serialize)]
struct ModeFailure {
    mode: &'static str,
    reason: String,
    diff: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
struct CaseReport {
    name: String,
    passed: bool,
    in_process: bool,
    lines: usize,
    elapsed_ms: f64,
    failures: Vec<ModeFailure>,
}

#[derive(Debug, Serialize)]
struct BatchSummary {
    passed: usize,
    failed: usize,
    total: usize,
    in_process_cases: usize,
    isolated_cases: usize,
    vm: &'static str,
    gc_verify: bool,
    jobs: usize,
    elapsed_ms: f64,
    failures: Vec<CaseReport>,
}

pub fn cli(args: &[String]) -> Result<()> {
    let opts = parse_args(args)?;
    let started = Instant::now();

    let (cases, shared_assets, extension_src, fixture_root) = if let Some(manifest) = &opts.manifest
    {
        let entries = load_manifest(manifest)?;
        let filter: HashSet<&str> = opts
            .names
            .iter()
            .map(|n| n.strip_suffix(".dme").unwrap_or(n.as_str()))
            .collect();
        let cwd = std::env::current_dir()?;
        let mut cases = Vec::new();
        for entry in entries {
            if !filter.is_empty() && !filter.contains(entry.name.as_str()) {
                continue;
            }
            let case_cwd = entry
                .cwd
                .unwrap_or_else(|| entry.dme.parent().unwrap_or(&cwd).to_path_buf());
            let case_cwd = case_cwd.canonicalize().unwrap_or(case_cwd);
            let source = fs::read_to_string(&entry.dme).unwrap_or_default();
            let isolated = needs_isolation(&entry.name, &source) || case_cwd != cwd;
            let priority = case_priority(&entry.name, isolated);
            cases.push(DiffCase {
                name: entry.name,
                dme: entry.dme,
                cwd: case_cwd,
                expected: Some(entry.expected),
                isolated,
                priority,
            });
        }
        cases.sort_by(|a, b| a.name.cmp(&b.name));
        (cases, Vec::new(), None, None)
    } else {
        let fixture_dir = opts
            .dir
            .canonicalize()
            .with_context(|| format!("open difftest dir {}", opts.dir.display()))?;
        let out_dir = fixture_dir.join("out");
        let extension_src = find_rust_g_lib(&out_dir);
        let shared = collect_shared_inputs(&fixture_dir, &out_dir)?;
        let oracle_ctx = OracleContext::discover(&fixture_dir, extension_src.as_deref());

        let mut names = if opts.names.is_empty() {
            let mut found = Vec::new();
            for entry in fs::read_dir(&fixture_dir)? {
                let entry = entry?;
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("dme") && path.is_file() {
                    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                        found.push(stem.to_owned());
                    }
                }
            }
            found
        } else {
            opts.names
                .iter()
                .map(|n| n.strip_suffix(".dme").unwrap_or(n.as_str()).to_owned())
                .collect()
        };
        names.sort();
        names.dedup();

        let mut cases = Vec::with_capacity(names.len());
        for name in names {
            let dme_abs = fixture_dir.join(format!("{name}.dme"));
            let source = fs::read_to_string(&dme_abs).unwrap_or_default();
            let isolated = needs_isolation(&name, &source);
            let expected = oracle_ctx.find_expected(&fixture_dir, &out_dir, &name);
            let priority = case_priority(&name, isolated);
            cases.push(DiffCase {
                name,
                dme: PathBuf::from(format!("{}.dme", dme_abs.file_stem().unwrap().to_string_lossy())),
                cwd: fixture_dir.clone(),
                expected,
                isolated,
                priority,
            });
        }
        (cases, shared, extension_src, Some(fixture_dir))
    };

    if cases.is_empty() {
        bail!("no difftest cases matched");
    }

    let original_cwd = std::env::current_dir()?;
    if let Some(dir) = &fixture_root {
        std::env::set_current_dir(dir)?;
    }

    let exe = std::env::current_exe().context("resolve current dmrun executable")?;
    let scratch = if cases.iter().any(|c| c.isolated) {
        Some(tempfile::Builder::new().prefix("dmrun-batch-diff.").tempdir()?)
    } else {
        None
    };

    // Schedule slowest & isolated cases first while keeping final output sorted.
    let mut order: Vec<usize> = (0..cases.len()).collect();
    order.sort_by_key(|&i| (cases[i].priority, i));

    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(opts.jobs.min(cases.len()).max(1))
        .build()
        .context("build Rayon thread pool")?;

    let reports_by_idx: Vec<(usize, CaseReport)> = pool.install(|| {
        order
            .into_par_iter()
            .map(|idx| {
                let case = &cases[idx];
                let report = run_case(
                    idx,
                    case,
                    &opts,
                    &exe,
                    scratch.as_ref().map(|d| d.path()),
                    fixture_root.as_deref(),
                    &shared_assets,
                    extension_src.as_deref(),
                );
                (idx, report)
            })
            .collect()
    });

    let _ = std::env::set_current_dir(&original_cwd);

    let mut ordered: BTreeMap<usize, CaseReport> = reports_by_idx.into_iter().collect();
    let mut passed = 0usize;
    let mut failed = 0usize;
    let mut in_process_cases = 0usize;
    let mut isolated_cases = 0usize;
    let mut failures = Vec::new();

    for idx in 0..cases.len() {
        let report = ordered.remove(&idx).unwrap();
        if report.in_process {
            in_process_cases += 1;
        } else {
            isolated_cases += 1;
        }
        if report.passed {
            passed += 1;
            if !opts.json && !opts.quiet {
                let tag = if report.in_process { "inproc" } else { "subproc" };
                println!(
                    "PASS {} ({} lines, {}, {:.1}ms)",
                    report.name, report.lines, tag, report.elapsed_ms
                );
            }
        } else {
            failed += 1;
            if !opts.json {
                for f in &report.failures {
                    println!("FAIL {} [{}]: {}", report.name, f.mode, f.reason);
                    if let Some(diff) = &f.diff {
                        for line in diff.lines().take(24) {
                            println!("  {line}");
                        }
                    }
                }
            }
            failures.push(report);
        }
    }

    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
    if opts.json {
        let summary = BatchSummary {
            passed,
            failed,
            total: passed + failed,
            in_process_cases,
            isolated_cases,
            vm: opts.vm.as_str(),
            gc_verify: opts.gc_verify,
            jobs: opts.jobs,
            elapsed_ms,
            failures,
        };
        println!("{}", serde_json::to_string_pretty(&summary)?);
    } else {
        println!(
            "== {} passed, {} failed (total {}, {} in-process, {} isolated, vm={}, gc_verify={}, {:.2}s)",
            passed,
            failed,
            passed + failed,
            in_process_cases,
            isolated_cases,
            opts.vm.as_str(),
            opts.gc_verify,
            elapsed_ms / 1000.0
        );
    }

    if failed > 0 {
        std::process::exit(1);
    }
    Ok(())
}

fn parse_args(args: &[String]) -> Result<BatchOptions> {
    let mut dir = PathBuf::from("tests/diff");
    let mut manifest = None;
    let mut vm: Option<VmSelection> = None;
    let mut gc_verify = crate::settings::env_var_os("DMRUN_VERIFY_GC").is_some();
    let default_jobs = crate::settings::env_var("DMRUN_DIFF_JOBS")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or_else(|| {
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4)
        });
    let mut jobs = default_jobs;
    let mut max_ticks = 5000u64;
    let mut json = false;
    let mut quiet = false;
    let mut names = Vec::new();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--dir" => {
                i += 1;
                dir = PathBuf::from(args.get(i).context("--dir requires a path")?);
            }
            "--manifest" => {
                i += 1;
                manifest = Some(PathBuf::from(args.get(i).context("--manifest requires a path")?));
            }
            "--vm" => {
                i += 1;
                vm = Some(match args.get(i).context("--vm requires both|on|off")?.as_str() {
                    "both" => VmSelection::Both,
                    "on" | "1" | "true" => VmSelection::On,
                    "off" | "0" | "false" => VmSelection::Off,
                    other => bail!("invalid --vm value {other:?}; expected both, on, or off"),
                });
            }
            "--gc-verify" => gc_verify = true,
            "--jobs" | "-j" => {
                i += 1;
                jobs = args
                    .get(i)
                    .context("--jobs requires a positive integer")?
                    .parse::<usize>()
                    .context("--jobs must be a positive integer")?;
                if jobs == 0 {
                    bail!("--jobs must be >= 1");
                }
            }
            "--ticks" => {
                i += 1;
                max_ticks = args
                    .get(i)
                    .context("--ticks requires an integer")?
                    .parse::<u64>()
                    .context("--ticks must be an integer")?;
            }
            "--json" => json = true,
            "--quiet" | "-q" => quiet = true,
            other if other.starts_with('-') => bail!("unknown batch-diff flag: {other}"),
            name => names.push(name.to_owned()),
        }
        i += 1;
    }

    let vm = vm.unwrap_or_else(|| {
        if crate::settings::env_var_os("DMRUN_VM").is_some_and(|v| v == "off" || v == "0") {
            VmSelection::Off
        } else {
            VmSelection::On
        }
    });

    Ok(BatchOptions {
        dir,
        manifest,
        vm,
        gc_verify,
        jobs,
        max_ticks,
        json,
        quiet,
        names,
    })
}

fn load_manifest(path: &Path) -> Result<Vec<ManifestEntry>> {
    let text = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    let trimmed = text.trim_start();
    if trimmed.starts_with('[') {
        return serde_json::from_str(trimmed).context("parse JSON array manifest");
    }
    let mut out = Vec::new();
    for (lineno, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('{') {
            let entry: ManifestEntry = serde_json::from_str(line)
                .with_context(|| format!("parse JSONL manifest line {}", lineno + 1))?;
            out.push(entry);
        } else {
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() != 4 {
                bail!(
                    "manifest line {} expected 4 tab-separated columns (name, dme, cwd, expected)",
                    lineno + 1
                );
            }
            out.push(ManifestEntry {
                name: parts[0].to_owned(),
                dme: PathBuf::from(parts[1]),
                cwd: if parts[2].is_empty() {
                    None
                } else {
                    Some(PathBuf::from(parts[2]))
                },
                expected: PathBuf::from(parts[3]),
            });
        }
    }
    Ok(out)
}

/// Conservative check for fixtures that mutate files, create generated icon
/// files, open savefiles/databases, invoke shell/extensions/network, or rely on
/// custom staged directory layouts. Everything else runs safely in-process.
fn needs_isolation(name: &str, source: &str) -> bool {
    if matches!(
        name,
        "world_ban_rules"
            | "world_ban_sticky"
            | "world_sticky_associations"
            | "savefile_binary"
            | "fcopy_rsc_identity"
            | "iconforge"
            | "extension_refs"
            | "file_listing_exists"
            | "icons"
            | "inline_icon"
            | "world_export_ext"
            | "world_topic_defaults"
    ) || name.starts_with("icon_")
        || name.starts_with("savefile")
        || name.starts_with("fcopy_")
    {
        return true;
    }

    const PATTERNS: &[&str] = &[
        "text2file(",
        "fdel(",
        "fcopy(",
        "fcopy_rsc(",
        "file(",
        "file2text(",
        "fexists(",
        "flist(",
        "ftime(",
        "/savefile",
        "savefile/",
        "/database",
        "database/",
        "shell(",
        "startup(",
        "call_ext(",
        "world.Export",
        "world.OpenPort",
        "world.Ban",
        "world.hub",
        "new /icon",
        "new/icon",
        "icon(",
        "data/dmrun-rsc",
    ];
    PATTERNS.iter().any(|pat| source.contains(pat))
}

fn case_priority(name: &str, isolated: bool) -> u8 {
    if matches!(
        name,
        "gc_world_iteration" | "walk" | "world_ban_rules" | "world_sticky_associations"
    ) {
        0
    } else if isolated {
        1
    } else {
        2
    }
}

#[allow(clippy::too_many_arguments)]
fn run_case(
    idx: usize,
    case: &DiffCase,
    opts: &BatchOptions,
    exe: &Path,
    scratch_root: Option<&Path>,
    fixture_root: Option<&Path>,
    shared_assets: &[PathBuf],
    extension_src: Option<&Path>,
) -> CaseReport {
    let started = Instant::now();
    let Some(expected_path) = &case.expected else {
        return CaseReport {
            name: case.name.clone(),
            passed: false,
            in_process: !case.isolated,
            lines: 0,
            elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
            failures: vec![ModeFailure {
                mode: opts.vm.as_str(),
                reason: "missing cached BYOND oracle log (run tests/difftest.sh once to populate tests/diff/out/)".into(),
                diff: None,
            }],
        };
    };

    let expected_bytes = match fs::read(expected_path) {
        Ok(b) => b,
        Err(e) => {
            return CaseReport {
                name: case.name.clone(),
                passed: false,
                in_process: !case.isolated,
                lines: 0,
                elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
                failures: vec![ModeFailure {
                    mode: opts.vm.as_str(),
                    reason: format!("cannot read oracle {}: {e}", expected_path.display()),
                    diff: None,
                }],
            };
        }
    };
    let expected_text = String::from_utf8_lossy(&expected_bytes);
    let expected_lines = expected_text.lines().count();

    let mut failures = Vec::new();
    if !case.isolated {
        // Parse the DME once even when testing both VM and AST modes!
        let parsed: Result<ParsedHeadlessWorld> = parse_headless_world(&case.dme, false, &[]);
        match parsed {
            Err(e) => {
                failures.push(ModeFailure {
                    mode: opts.vm.as_str(),
                    reason: format!("parse failed: {e:#}"),
                    diff: None,
                });
            }
            Ok(parsed) => {
                for &vm_on in opts.vm.modes() {
                    let mode_label = if vm_on { "vm" } else { "ast" };
                    let cfg = HeadlessConfig {
                        vm_enabled: vm_on,
                        gc_verify: opts.gc_verify,
                        max_ticks: opts.max_ticks,
                        trusted: true,
                        lenient: false,
                    };
                    match run_parsed_headless_case(&parsed, &cfg) {
                        Err(e) => failures.push(ModeFailure {
                            mode: mode_label,
                            reason: format!("execution failed: {e:#}"),
                            diff: None,
                        }),
                        Ok(res) => {
                            if res.exit_code != 0 {
                                failures.push(ModeFailure {
                                    mode: mode_label,
                                    reason: res.error.unwrap_or_else(|| {
                                        format!("non-zero exit code {}", res.exit_code)
                                    }),
                                    diff: None,
                                });
                                continue;
                            }
                            let actual = format_log_lines(&res.world_log);
                            if actual.as_bytes() != expected_bytes.as_slice() {
                                let (diff_count, snippet) =
                                    compact_diff(&expected_text, &actual);
                                failures.push(ModeFailure {
                                    mode: mode_label,
                                    reason: format!("{diff_count} line(s) differ"),
                                    diff: Some(snippet),
                                });
                            }
                        }
                    }
                }
            }
        }
    } else {
        let scratch_root = scratch_root.expect("scratch dir allocated for isolated cases");
        for &vm_on in opts.vm.modes() {
            let mode_label = if vm_on { "vm" } else { "ast" };
            match run_isolated_subprocess(
                idx,
                case,
                vm_on,
                opts.gc_verify,
                opts.max_ticks,
                exe,
                scratch_root,
                fixture_root,
                shared_assets,
                extension_src,
            ) {
                Err(reason) => failures.push(ModeFailure {
                    mode: mode_label,
                    reason,
                    diff: None,
                }),
                Ok(actual) => {
                    if actual.as_bytes() != expected_bytes.as_slice() {
                        let (diff_count, snippet) = compact_diff(&expected_text, &actual);
                        failures.push(ModeFailure {
                            mode: mode_label,
                            reason: format!("{diff_count} line(s) differ"),
                            diff: Some(snippet),
                        });
                    }
                }
            }
        }
    }

    CaseReport {
        name: case.name.clone(),
        passed: failures.is_empty(),
        in_process: !case.isolated,
        lines: expected_lines,
        elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
        failures,
    }
}

#[allow(clippy::too_many_arguments)]
fn run_isolated_subprocess(
    idx: usize,
    case: &DiffCase,
    vm_on: bool,
    gc_verify: bool,
    max_ticks: u64,
    exe: &Path,
    scratch_root: &Path,
    fixture_root: Option<&Path>,
    shared_assets: &[PathBuf],
    extension_src: Option<&Path>,
) -> std::result::Result<String, String> {
    let mode_tag = if vm_on { "vm" } else { "ast" };
    let (work_cwd, dme_arg, norm_from, norm_to, tmp_dir) = if let Some(fixture) = fixture_root {
        let here = fixture.parent().unwrap_or(fixture);
        let work = scratch_root.join(format!("{idx}-{mode_tag}"));
        let diff_dir = work.join("diff");
        let tmp_dir = work.join("tmp");
        fs::create_dir_all(diff_dir.join("out")).map_err(|e| e.to_string())?;
        fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;

        {
            #[cfg(unix)]
            use std::os::unix::fs::symlink as stage_input;
            // Windows symlinks may require elevated privileges. Copy into
            // the isolated scratch directory so fixtures work unelevated.
            #[cfg(not(unix))]
            fn stage_input(src: impl AsRef<Path>, dst: impl AsRef<Path>) -> std::io::Result<()> {
                if src.as_ref().is_dir() {
                    copy_dir_all(src.as_ref(), dst.as_ref())
                } else {
                    fs::copy(src, dst).map(|_| ())
                }
            }
            for src in shared_assets {
                if let Some(name) = src.file_name() {
                    let dst = diff_dir.join(name);
                    if !dst.exists() {
                        stage_input(src, &dst).map_err(|e| e.to_string())?;
                    }
                }
            }
            let dme_src = fixture.join(format!("{}.dme", case.name));
            let dme_dst = diff_dir.join(format!("{}.dme", case.name));
            if !dme_dst.exists() {
                stage_input(&dme_src, &dme_dst).map_err(|e| e.to_string())?;
            }
            match case.name.as_str() {
                "savefile_binary" => {
                    copy_dir_all(&here.join("savefile"), &work.join("savefile"))
                        .map_err(|e| e.to_string())?;
                }
                "sound_args" => {
                    let dst_dir = work.join("native/protocol-probe");
                    fs::create_dir_all(&dst_dir).map_err(|e| e.to_string())?;
                    stage_input(
                        here.join("native/protocol-probe/beep.wav"),
                        dst_dir.join("beep.wav"),
                    )
                    .map_err(|e| e.to_string())?;
                }
                "fcopy_rsc_identity" => {
                    fs::copy(
                        fixture.join("icons/facings_rect.dmi"),
                        diff_dir.join("out/fcopy_rsc_identity-source.dmi"),
                    )
                    .map_err(|e| e.to_string())?;
                    fs::write(diff_dir.join("out/fcopy_rsc_identity-map.txt"), "map literal\n")
                        .map_err(|e| e.to_string())?;
                    fs::write(
                        diff_dir.join("out/fcopy_rsc_identity-source.txt"),
                        "compiled literal\n",
                    )
                    .map_err(|e| e.to_string())?;
                }
                "iconforge" | "extension_refs" => {
                    if let Some(ext) = extension_src {
                        stage_input(ext, diff_dir.join("out/librust_g.so"))
                            .map_err(|e| e.to_string())?;
                    }
                }
                _ => {}
            }
        }
        let work_prefix = format!("{}/", work.display());
        let here_prefix = format!("{}/", here.display());
        (
            diff_dir,
            PathBuf::from(format!("{}.dme", case.name)),
            Some(work_prefix),
            Some(here_prefix),
            Some(tmp_dir),
        )
    } else {
        (case.cwd.clone(), case.dme.clone(), None, None, None)
    };

    let mut cmd = Command::new(exe);
    cmd.arg("run")
        .arg(&dme_arg)
        .args([
            "--headless",
            "--fast",
            "--ticks",
            &max_ticks.to_string(),
            "--trusted",
        ])
        .current_dir(&work_cwd)
        .env("DMRUN_CACHE", "0")
        .env("DMRUN_VM", if vm_on { "on" } else { "off" })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(tmp) = &tmp_dir {
        cmd.env("TMPDIR", tmp);
    }
    if gc_verify {
        cmd.env("DMRUN_VERIFY_GC", "1");
        cmd.env("DMRUN_VERIFY_GC_FATAL", "1");
    } else {
        cmd.env_remove("DMRUN_VERIFY_GC");
        cmd.env_remove("DMRUN_VERIFY_GC_FATAL");
    }

    let output = cmd.output().map_err(|e| format!("spawn dmrun: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let tail: String = stderr
            .lines()
            .rev()
            .take(6)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" | ");
        return Err(format!("dmrun exited {}: {tail}", output.status));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut out = String::new();
    for line in stdout.lines() {
        if let Some(body) = line.strip_prefix("[world.log] ") {
            if let (Some(from), Some(to)) = (&norm_from, &norm_to) {
                out.push_str(&body.replace(from, to));
            } else {
                out.push_str(body);
            }
            out.push('\n');
        }
    }
    Ok(out)
}

fn copy_dir_all(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        if ty.is_dir() {
            copy_dir_all(&entry.path(), &dst.join(entry.file_name()))?;
        } else {
            fs::copy(entry.path(), dst.join(entry.file_name()))?;
        }
    }
    Ok(())
}

fn format_log_lines(lines: &[String]) -> String {
    let mut out = String::new();
    for line in lines {
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn compact_diff(expected: &str, actual: &str) -> (usize, String) {
    let exp: Vec<&str> = expected.lines().collect();
    let act: Vec<&str> = actual.lines().collect();
    let n = exp.len().max(act.len());
    let mut diffs = 0usize;
    let mut out = String::new();
    for i in 0..n {
        let e = exp.get(i).copied();
        let a = act.get(i).copied();
        if e != a {
            diffs += 1;
            if diffs <= 10 {
                if let Some(line) = e {
                    out.push_str(&format!("-L{}: {line}\n", i + 1));
                }
                if let Some(line) = a {
                    out.push_str(&format!("+L{}: {line}\n", i + 1));
                }
            }
        }
    }
    (diffs, out)
}

fn collect_shared_inputs(fixture: &Path, out_dir: &Path) -> Result<Vec<PathBuf>> {
    let mut shared = Vec::new();
    let mut included_dmes = HashSet::new();
    for entry in fs::read_dir(fixture)? {
        let entry = entry?;
        let path = entry.path();
        if path == out_dir || path == fixture.join("data") {
            continue;
        }
        if path.is_dir() {
            shared.push(path);
        } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            if matches!(ext, "dm" | "dmi" | "dmf" | "dmm" | "dmp" | "txt")
                || ext.eq_ignore_ascii_case("dmm")
                || ext.eq_ignore_ascii_case("dmp")
            {
                shared.push(path);
            } else if ext == "dme" {
                if let Ok(text) = fs::read_to_string(&path) {
                    for line in text.lines() {
                        if let Some(rest) = line.trim().strip_prefix("#include") {
                            let rest = rest.trim();
                            if let Some(inc) =
                                rest.strip_prefix('"').and_then(|s| s.strip_suffix('"'))
                            {
                                if inc.ends_with(".dme") && included_dmes.insert(inc.to_owned()) {
                                    let p = fixture.join(inc);
                                    if p.is_file() {
                                        shared.push(p);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(shared)
}

fn find_rust_g_lib(out_dir: &Path) -> Option<PathBuf> {
    if let Ok(p) = crate::settings::env_var("RUST_G_LIB") {
        let path = PathBuf::from(p);
        if path.is_file() {
            return Some(path);
        }
    }
    let local = out_dir.join("librust_g.so");
    if local.is_file() {
        return Some(local);
    }
    if let Ok(entries) = fs::read_dir("/nix/store") {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().ends_with("-rust-g-6.2.0") {
                let candidate = entry.path().join("lib/librust_g.so");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

struct OracleContext {
    oracle_hash: Option<String>,
    env_hash: String,
    extension_hash: Option<String>,
    fs_type: Option<String>,
    today_utc: String,
}

impl OracleContext {
    fn discover(fixture: &Path, extension_src: Option<&Path>) -> Self {
        let (dm, dd) = find_byond_pair();
        let oracle_hash = dm.zip(dd).and_then(|(dm, dd)| {
            let dm_h = sha1_file(&dm).ok()?;
            let dd_h = sha1_file(&dd).ok()?;
            let combined = format!("{dm_h}  {}\n{dd_h}  {}\n", dm.display(), dd.display());
            Some(sha1_12(combined.as_bytes()))
        });
        let tz = crate::settings::env_var("TZ").unwrap_or_default();
        let offset = local_tz_offset_str();
        let env_payload = format!("{}\0{tz}\0{offset}\0", fixture.display());
        let env_hash = sha1_12(env_payload.as_bytes());
        let extension_hash = extension_src.and_then(|p| sha1_file(p).ok()).map(|h| h[..12].to_owned());
        let fs_type = tmp_fs_type_hex();
        let today_utc = chrono::DateTime::<chrono::Utc>::from(std::time::SystemTime::now())
            .format("%F")
            .to_string();
        Self {
            oracle_hash,
            env_hash,
            extension_hash,
            fs_type,
            today_utc,
        }
    }

    fn find_expected(&self, fixture: &Path, out_dir: &Path, name: &str) -> Option<PathBuf> {
        if let Some(oracle) = &self.oracle_hash {
            if let Ok(dme_h) = sha1_file(&fixture.join(format!("{name}.dme"))) {
                let mut sum = format!("{oracle}.{}.{}", self.env_hash, &dme_h[..12]);
                let dmm = fixture.join(format!("{name}.dmm"));
                if dmm.is_file() {
                    if let Ok(dmm_h) = sha1_file(&dmm) {
                        sum.push('.');
                        sum.push_str(&dmm_h[..12]);
                    }
                }
                match name {
                    "init_order_compat" => {
                        if let Some(h) = sha1_glob(fixture, "init_order_compat", "", ".dm") {
                            sum.push('.');
                            sum.push_str(&h);
                        }
                    }
                    "fcopy_rsc_identity" => {
                        if let Ok(h) = sha1_file(&fixture.join("icons/facings_rect.dmi")) {
                            sum.push('.');
                            sum.push_str(&h[..12]);
                        }
                    }
                    "icon_facings" | "icon_scale_alpha" | "icon_blend_bounds" => {
                        if let Some(h) = sha1_glob(fixture, "icons", "facings_", ".dmi") {
                            sum.push('.');
                            sum.push_str(&h);
                        }
                    }
                    "file_listing_exists" => {
                        if let Some(fs_t) = &self.fs_type {
                            sum.push('.');
                            sum.push_str(fs_t);
                        }
                    }
                    "time2text_tz" => {
                        sum.push('.');
                        sum.push_str(&self.today_utc);
                    }
                    "iconforge" | "extension_refs" => {
                        if let Some(ext) = &self.extension_hash {
                            sum.push('.');
                            sum.push_str(ext);
                        }
                    }
                    _ => {}
                }
                let exact = out_dir.join(format!("{name}.byond.{sum}"));
                if exact.is_file() {
                    return Some(exact);
                }
            }
        }
        // Fallback: latest published oracle log in tests/diff/out/<name>.byond
        let fallback = out_dir.join(format!("{name}.byond"));
        if fallback.is_file() {
            return Some(fallback);
        }
        None
    }
}

fn find_byond_pair() -> (Option<PathBuf>, Option<PathBuf>) {
    if let (Ok(dm), Ok(dd)) = (
        crate::settings::env_var("DM"),
        crate::settings::env_var("DD"),
    ) {
        let dm = PathBuf::from(dm);
        let dd = PathBuf::from(dd);
        if dm.is_file() && dd.is_file() {
            return (Some(dm), Some(dd));
        }
    }
    if let Ok(entries) = fs::read_dir("/nix/store") {
        let mut dirs: Vec<PathBuf> = entries
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with("-byond-516.1689"))
            .map(|e| e.path().join("bin"))
            .collect();
        dirs.sort();
        for bin in dirs {
            let dm = bin.join("DreamMaker");
            let dd = bin.join("DreamDaemon");
            if dm.is_file() && dd.is_file() {
                return (Some(dm), Some(dd));
            }
        }
    }
    (None, None)
}

fn sha1_hex(bytes: &[u8]) -> String {
    let digest = Sha1::digest(bytes);
    let mut s = String::with_capacity(40);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(s, "{b:02x}");
    }
    s
}

fn sha1_12(bytes: &[u8]) -> String {
    sha1_hex(bytes)[..12].to_owned()
}

fn sha1_file(path: &Path) -> std::io::Result<String> {
    let bytes = fs::read(path)?;
    Ok(sha1_hex(&bytes))
}

fn sha1_glob(fixture: &Path, subdir: &str, prefix: &str, suffix: &str) -> Option<String> {
    let dir = fixture.join(subdir);
    let mut rels = Vec::new();
    for entry in fs::read_dir(&dir).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(prefix) && name.ends_with(suffix) {
            rels.push(format!("{subdir}/{name}"));
        }
    }
    rels.sort();
    let mut combined = Vec::new();
    for rel in rels {
        let h = sha1_file(&fixture.join(&rel)).ok()?;
        let _ = writeln!(combined, "{h}  {rel}");
    }
    Some(sha1_12(&combined))
}

#[cfg(unix)]
fn local_tz_offset_str() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as libc::time_t)
        .unwrap_or(0);
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&now, &mut tm) };
    let gmtoff = tm.tm_gmtoff;
    let sign = if gmtoff < 0 { '-' } else { '+' };
    let abs = gmtoff.unsigned_abs();
    let hours = abs / 3600;
    let mins = (abs % 3600) / 60;
    format!("{sign}{hours:02}{mins:02}")
}

#[cfg(not(unix))]
fn local_tz_offset_str() -> String {
    "+0000".into()
}

#[cfg(target_os = "linux")]
fn tmp_fs_type_hex() -> Option<String> {
    use std::ffi::CString;
    let tmp = std::env::temp_dir();
    let c = CString::new(tmp.to_string_lossy().as_bytes()).ok()?;
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(c.as_ptr(), &mut st) } == 0 {
        Some(format!("{:x}", st.f_type))
    } else {
        None
    }
}

#[cfg(not(target_os = "linux"))]
fn tmp_fs_type_hex() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run_headless_case;

    #[test]
    fn headless_case_captures_world_log_across_vm_and_ast_without_exiting_process() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("sample.dme");
        fs::write(
            &dme,
            "/world/New()\n    var/sum = 0\n    for(var/i = 1 to 5)\n        sum += i\n    world.log << \"sum=[sum]\"\n    del(world)\n",
        )
        .unwrap();
        for vm_enabled in [true, false] {
            let res = run_headless_case(
                &dme,
                &HeadlessConfig {
                    vm_enabled,
                    gc_verify: true,
                    max_ticks: 10,
                    trusted: true,
                    lenient: false,
                },
            )
            .unwrap();
            assert_eq!(res.exit_code, 0);
            assert_eq!(res.world_log, vec!["sum=15"]);
        }
    }

    #[test]
    fn load_manifest_parses_json_jsonl_and_tsv() {
        let dir = tempfile::tempdir().unwrap();
        let json_path = dir.path().join("m.json");
        fs::write(
            &json_path,
            r#"[{"name":"a","dme":"a.dme","cwd":".","expected":"a.byond"}]"#,
        )
        .unwrap();
        assert_eq!(load_manifest(&json_path).unwrap().len(), 1);

        let jsonl_path = dir.path().join("m.jsonl");
        fs::write(
            &jsonl_path,
            "{\"name\":\"a\",\"dme\":\"a.dme\",\"expected\":\"a.byond\"}\n",
        )
        .unwrap();
        assert_eq!(load_manifest(&jsonl_path).unwrap().len(), 1);

        let tsv_path = dir.path().join("m.tsv");
        fs::write(&tsv_path, "# comment\na\ta.dme\t\ta.byond\n").unwrap();
        assert_eq!(load_manifest(&tsv_path).unwrap().len(), 1);
    }

    #[test]
    fn collect_shared_inputs_includes_dmp_maps() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        let dmm = dir.path().join("a.dmm");
        let dmp = dir.path().join("b.dmp");
        let upper_dmp = dir.path().join("c.DMP");
        let ignored = dir.path().join("notes.md");
        for path in [&dmm, &dmp, &upper_dmp, &ignored] {
            fs::write(path, "").unwrap();
        }
        let shared = collect_shared_inputs(dir.path(), &out).unwrap();
        assert!(shared.contains(&dmm));
        assert!(shared.contains(&dmp));
        assert!(shared.contains(&upper_dmp));
        assert!(!shared.contains(&ignored));
    }
}
