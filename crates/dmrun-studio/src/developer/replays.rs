//! Workspace replay summaries. Never decode frame data or decompress audit logs here.
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{ensure, Context, Result};
use serde::{de::IgnoredAny, Deserialize};
use serde_json::{json, Value};

use super::{detect_dmrun_bin, run_command_with_timeout, scan_workspace_files, StudioResponse};

const MAX_HEADER: usize = 1 << 20;
const MAX_INDEX: usize = 64 << 20;
const INDEX_MAGIC: &[u8; 8] = b"DMRIDX1\0";

pub(super) fn collect_archives(
    root: &Path,
    dir: &Path,
    suffix: &str,
    files: &mut Vec<String>,
    limit: usize,
) {
    let Ok(entries) = dir.read_dir() else { return };
    for entry in entries.flatten() {
        if files.len() >= limit {
            break;
        }
        let path = entry.path();
        let Some(relative) = path.strip_prefix(root).ok().and_then(Path::to_str) else {
            continue;
        };
        if relative.ends_with(suffix) && entry.file_type().is_ok_and(|kind| kind.is_file()) {
            files.push(relative.replace(std::path::MAIN_SEPARATOR, "/"));
        }
    }
}

fn resolve(root: &Path, relative: &str) -> Result<PathBuf> {
    ensure!(!relative.contains(['\\', ':', '\0']), "invalid replay path");
    let root = root.canonicalize()?;
    let mut path = root.clone();
    for part in relative.split('/') {
        ensure!(
            !matches!(part, "" | "." | ".."),
            "expected a workspace-relative path"
        );
        path.push(part);
        ensure!(
            !path.symlink_metadata()?.is_symlink(),
            "replay symlinks are not allowed"
        );
    }
    let path = path.canonicalize()?;
    ensure!(
        path.starts_with(root) && path.is_file(),
        "expected a file inside the workspace"
    );
    Ok(path)
}

fn read_json<T: serde::de::DeserializeOwned>(
    file: &mut File,
    len: usize,
    limit: usize,
) -> Result<T> {
    ensure!(len <= limit, "replay metadata exceeds size limit");
    let mut bytes = file.take(len as u64);
    let data = serde_json::from_reader(BufReader::new(&mut bytes))?;
    ensure!(bytes.limit() == 0, "truncated replay metadata");
    Ok(data)
}

// Keep neither segment tables nor marker and mob data in memory.
#[derive(Deserialize)]
struct Index {
    total_ticks: u64,
    duration_ms: u64,
    #[serde(default)]
    markers: Vec<IgnoredAny>,
    #[serde(default)]
    mobs: Vec<IgnoredAny>,
}

fn read_index(file: &mut File, size: u64, header_end: u64) -> Result<Index> {
    // u64 offset | u32 length | DMRIDX1\0 | 32-byte archive digest.
    // This is a summary, not a full-file digest verification.
    const FOOTER: u64 = 52;
    ensure!(size >= header_end + FOOTER, "missing DMRIDX1 footer");
    file.seek(SeekFrom::Start(size - FOOTER))?;
    let mut trailer = [0; 20];
    file.read_exact(&mut trailer)?;
    ensure!(&trailer[12..] == INDEX_MAGIC, "missing DMRIDX1 footer");
    let offset = u64::from_le_bytes(trailer[..8].try_into().unwrap());
    let len = u32::from_le_bytes(trailer[8..12].try_into().unwrap());
    ensure!(
        offset >= header_end && offset.checked_add(u64::from(len)) == Some(size - FOOTER),
        "invalid DMRIDX1 range"
    );
    file.seek(SeekFrom::Start(offset))?;
    read_json(file, len as usize, MAX_INDEX)
}

fn inspect(root: &Path, relative: &str, entry: &mut Value) -> Result<()> {
    let mut file = File::open(resolve(root, relative)?)?;
    let size = file.metadata()?.len();
    entry["size_bytes"] = size.into();
    let mut prefix = [0; 12];
    file.read_exact(&mut prefix)
        .context("truncated replay header")?;
    let version = u32::from_le_bytes(prefix[8..].try_into().unwrap());
    entry["version"] = version.into();
    if relative.ends_with(".dmreplay") {
        ensure!(&prefix[..8] == b"DMRPLAY1", "invalid DMRPLAY1 magic");
        ensure!(version == 1, "unsupported DMRPLAY1 version {version}");
        return Ok(());
    }
    ensure!(&prefix[..8] == b"DMRREC1\0", "invalid DMRREC1 magic");
    ensure!(version == 1, "unsupported DMRREC1 version {version}");
    let mut flags = [0; 4];
    file.read_exact(&mut flags)?;
    let flags = u32::from_le_bytes(flags);
    entry["flags"] = flags.into();
    ensure!(flags & !7 == 0, "unknown DMRREC1 flags");
    let mut length = [0; 4];
    file.read_exact(&mut length)?;
    let header: Value = read_json(&mut file, u32::from_le_bytes(length) as usize, MAX_HEADER)?;
    ensure!(header.is_object(), "invalid DMRREC1 metadata");
    for key in [
        "round_id",
        "world_name",
        "map_name",
        "started_unix_ms",
        "ended_unix_ms",
    ] {
        if header[key].as_str().is_some_and(|s| s.len() <= 4096) || header[key].is_u64() {
            entry[key] = header[key].clone();
        }
    }
    // The recording worker writes the index and footer only on finalization.
    if relative.ends_with(".dmrec.partial") {
        return Ok(());
    }
    let header_end = file.stream_position()?;
    let index = read_index(&mut file, size, header_end)?;
    entry["total_ticks"] = index.total_ticks.into();
    entry["duration_ms"] = index.duration_ms.into();
    entry["markers_count"] = index.markers.len().into();
    entry["mobs_count"] = index.mobs.len().into();
    Ok(())
}

pub(crate) fn list(root: &Path) -> Vec<Value> {
    scan_workspace_files(root)
        .1
        .into_iter()
        .map(|relative| {
            let visual = !relative.ends_with(".dmreplay");
            let status = if relative.ends_with(".dmrec.partial") {
                "partial"
            } else if relative.ends_with(".recovered.dmrec") {
                "recovered"
            } else {
                "final"
            };
            let mut entry = json!({
                "path": relative,
                "status": status,
                "kind": if visual { "visual" } else { "deterministic" },
                "format": if visual { "DMRREC1" } else { "DMRPLAY1" },
            });
            if let Err(error) = inspect(root, &relative, &mut entry) {
                // An unfinished or damaged archive shouldn't hide the rest of the workspace.
                entry["error"] = error.to_string().into();
            }
            entry
        })
        .collect()
}

pub(crate) fn verify(root: &Path, relative: &str, configured: Option<&Path>) -> StudioResponse {
    let Ok(path) = resolve(root, relative) else {
        return StudioResponse::error(
            400,
            "expected a regular .dmreplay file inside the workspace",
        );
    };
    if path.extension().is_none_or(|ext| ext != "dmreplay") {
        return StudioResponse::error(400, "only .dmreplay files can be verified");
    }
    let Some(bin) = detect_dmrun_bin(configured, root) else {
        return StudioResponse::error(503, "dmrun binary not found");
    };
    let started = Instant::now();
    match run_verifier(&bin, root, &path) {
        Ok(result) => {
            let passed = result.exit_code == 0 && !result.timed_out;
            StudioResponse::json(
                200,
                json!({
                    "ok": passed, "passed": passed, "path": relative,
                    "exit_code": result.exit_code, "timed_out": result.timed_out,
                    "elapsed_ms": started.elapsed().as_millis(), "stdout": result.stdout, "stderr": result.stderr,
                }),
            )
        }
        Err(error) => StudioResponse::error(500, format!("failed to launch dmrun: {error}")),
    }
}

fn run_verifier(bin: &Path, root: &Path, path: &Path) -> std::io::Result<super::CapturedCmd> {
    let start = Instant::now();
    let run = |mut cmd: Command| {
        let remaining = Duration::from_secs(60).saturating_sub(start.elapsed());
        cmd.current_dir(root);
        run_command_with_timeout(cmd, remaining)
    };
    let verify = |mut cmd: Command| {
        cmd.arg("--replay").arg(path).arg("--replay-verify");
        run(cmd)
    };
    let first = verify(Command::new(bin))?;
    if first.exit_code != 2 || !first.stderr.contains("usage: dmrun init") {
        return Ok(first);
    }

    // Older CLIs require the run subcommand. Never retry an actual verification
    // failure or accept an arbitrary executable or flags from the recording.
    let mut cmd = Command::new(bin);
    cmd.arg("run");
    if !root.join("dmrun.toml").is_file() && !root.join("config.toml").is_file() {
        let mut inspect = Command::new(bin);
        inspect.arg("--replay-inspect").arg(path);
        let info = run(inspect)?;
        if info.exit_code != 0 {
            return Ok(info);
        }
        if let Some(relative) = recorded_world(root, &info.stdout) {
            // The archive stores an absolute DME even when recorded with a
            // relative argument. Older builds include the spelling in the
            // fingerprint. They reject a mismatch before booting the world.
            cmd.arg(&relative);
            let result = verify(cmd)?;
            if result.exit_code != 1
                || !result
                    .stderr
                    .trim_end()
                    .ends_with("Error: replay world fingerprint differs from recording")
            {
                return Ok(result);
            }
            cmd = Command::new(bin);
            cmd.arg("run").arg(root.join(relative));
        }
    }
    verify(cmd)
}

fn recorded_world(root: &Path, report: &str) -> Option<PathBuf> {
    let summary: Value = serde_json::from_str(report).ok()?;
    let source = Path::new(summary["dme_path"].as_str()?);
    let relative = source
        .strip_prefix(root)
        .or_else(|_| source.strip_prefix("."))
        .unwrap_or(source);
    let local = resolve(root, &relative.to_string_lossy().replace('\\', "/")).ok()?;
    let relative = local.strip_prefix(root.canonicalize().ok()?).ok()?;
    if local.extension()? != "dme" || relative.to_str()?.starts_with('-') {
        return None;
    }
    Some(relative.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn recovery_discovery_has_independent_limits_and_excludes_unrelated_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let dir = root.join("data/replays");
        for folder in [".pending", ".recovered", ".other/.pending", ".pending/sub"] {
            fs::create_dir_all(dir.join(folder)).unwrap();
        }
        for n in 0..65 {
            fs::write(dir.join(format!("{n}.dmrec")), []).unwrap();
            fs::write(dir.join(format!(".recovered/{n}.recovered.dmrec")), []).unwrap();
        }
        for path in [
            ".pending/only.admin.dmrec.partial",
            ".pending/only.admin.dmrec.partial.lock",
            ".other/.pending/ignored.dmrec.partial",
            ".pending/sub/ignored.dmrec.partial",
            ".pending/ignored.dmreplay",
            ".recovered/ignored.dmrec",
        ] {
            fs::write(dir.join(path), []).unwrap();
        }
        let entries = list(root);
        assert_eq!(entries.len(), 129);
        let mut partial = entries.iter().filter(|item| item["status"] == "partial");
        assert_eq!(
            partial.next().unwrap()["path"],
            "data/replays/.pending/only.admin.dmrec.partial"
        );
        assert!(partial.next().is_none());
    }

    #[test]
    fn recorded_dme_must_be_local_and_cannot_add_flags() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("game");
        fs::create_dir(&root).unwrap();
        for path in [
            "world.dme",
            "--config=alt.dme",
            "../outside.dme",
            "other.dm",
        ] {
            fs::write(root.join(path), "").unwrap();
            let report = json!({"dme_path":path}).to_string();
            assert_eq!(
                recorded_world(&root, &report).is_some(),
                path == "world.dme"
            );
        }
        let report = json!({"dme_path":root.join("world.dme")}).to_string();
        assert_eq!(recorded_world(&root, &report), Some("world.dme".into()));
    }

    #[test]
    fn real_dmrun_verifies_a_fresh_recording_when_available() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let Some(bin) = detect_dmrun_bin(None, repo) else {
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::write(root.join("world.dme"), "/world/New()\n\t..()\n").unwrap();
        let mut record = Command::new(&bin);
        record.current_dir(root).args([
            "run",
            "world.dme",
            "--headless",
            "--fast",
            "--ticks",
            "2",
            "--record-replay",
            "test.dmreplay",
        ]);
        let result = run_command_with_timeout(record, Duration::from_secs(10)).unwrap();
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        let response = verify(root, "test.dmreplay", Some(&bin));
        let out: Value = serde_json::from_slice(&response.body).unwrap();
        assert_eq!(out["passed"], true, "{out}");
        assert!(out["stderr"]
            .as_str()
            .unwrap()
            .contains("checkpoints verified"));
    }

    #[test]
    fn reads_visual_summary_without_reading_frames() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let mut file = File::create(dir.path().join("test.dmrec")).unwrap();
        let header = br#"{"round_id":"r42","world_name":"SS13","map_name":"Meta"}"#;
        let index = br#"{"total_ticks":321,"duration_ms":32100,"markers":[{},{}],"mobs":[{}]}"#;
        file.write_all(b"DMRREC1\0\x01\0\0\0\x05\0\0\0").unwrap();
        file.write_all(&(header.len() as u32).to_le_bytes())
            .unwrap();
        file.write_all(header).unwrap();
        file.seek(SeekFrom::Start(1 << 28)).unwrap();
        file.write_all(index).unwrap();
        file.write_all(&(1u64 << 28).to_le_bytes()).unwrap();
        file.write_all(&(index.len() as u32).to_le_bytes()).unwrap();
        file.write_all(INDEX_MAGIC).unwrap();
        file.write_all(&[0; 32]).unwrap();
        assert_eq!(
            list(dir.path()),
            vec![json!({
                "path":"test.dmrec","kind":"visual","format":"DMRREC1","status":"final",
                "version":1,"flags":5,"round_id":"r42","world_name":"SS13","map_name":"Meta",
                "total_ticks":321,"duration_ms":32100,"markers_count":2,"mobs_count":1,
                "size_bytes":file.metadata().unwrap().len(),
            })]
        );
    }

    #[test]
    fn bounds_lengths_and_preserves_partial_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.dmrec");
        fs::write(&path, b"DMRREC1\0\x01\0\0\0\x01\0\0\0\xff\xff\xff\xff").unwrap();
        assert!(list(dir.path())[0]["error"]
            .as_str()
            .unwrap()
            .contains("limit"));
        let mut invalid = b"DMRREC1\0\x01\0\0\0\x01\0\0\0\x0e\0\0\0{\"round_id\":7}".to_vec();
        invalid.extend_from_slice(&u64::MAX.to_le_bytes());
        invalid.extend_from_slice(&2u32.to_le_bytes());
        invalid.extend_from_slice(INDEX_MAGIC);
        invalid.extend_from_slice(&[0; 32]);
        fs::write(&path, invalid).unwrap();
        let r = &list(dir.path())[0];
        assert_eq!(r["round_id"], 7);
        assert!(r["error"].as_str().unwrap().contains("DMRIDX1"));
    }

    #[cfg(unix)]
    #[test]
    fn verification_runner_times_out() {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "sleep 30"]);
        let result = run_command_with_timeout(cmd, Duration::from_millis(60)).unwrap();
        assert!(result.timed_out);
        assert_eq!(result.exit_code, 124);
        assert!(result.elapsed_ms < 5000);
    }

    #[test]
    fn studio_inspects_archive_with_include_inputs_without_error() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let mut file = File::create(dir.path().join("with_inputs.dmrec")).unwrap();
        let header = br#"{"round_id":"r99","world_name":"SS13","map_name":"Meta","include_inputs":true}"#;
        let seg_payload = br#"{"keyframe":true,"world_time_start":0,"ticks":[{"tick":0,"wt":0,"inputs":[{"t":100,"kind":"verb","mob_id":42,"verb":"drop"}]}]}"#;
        let index = br#"{"total_ticks":10,"duration_ms":5000,"markers":[],"mobs":[{"id":42}]}"#;
        // Flags = 1 (FLAG_FULL_WORLD); must stay within flags & !7 == 0.
        file.write_all(b"DMRREC1\0\x01\0\0\0\x01\0\0\0").unwrap();
        file.write_all(&(header.len() as u32).to_le_bytes()).unwrap();
        file.write_all(header).unwrap();
        for n in [0u32, 0u32, 0u32, 0u32, seg_payload.len() as u32, seg_payload.len() as u32] {
            file.write_all(&n.to_le_bytes()).unwrap();
        }
        file.write_all(seg_payload).unwrap();
        let idx_offset = file.stream_position().unwrap();
        file.write_all(index).unwrap();
        file.write_all(&idx_offset.to_le_bytes()).unwrap();
        file.write_all(&(index.len() as u32).to_le_bytes()).unwrap();
        file.write_all(INDEX_MAGIC).unwrap();
        file.write_all(&[0; 32]).unwrap();

        let listed = list(dir.path());
        assert_eq!(listed.len(), 1);
        assert!(listed[0].get("error").is_none(), "unexpected studio inspect error: {}", listed[0]);
        assert_eq!(listed[0]["flags"], 1);
        assert_eq!(listed[0]["round_id"], "r99");
        assert_eq!(listed[0]["total_ticks"], 10);
        assert_eq!(listed[0]["mobs_count"], 1);
    }
}
