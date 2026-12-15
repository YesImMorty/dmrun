//! Replay and snapshot options, including early inspection and output safety.
use super::*;

pub(super) struct WorldFiles {
    pub record_replay_path: Option<PathBuf>,
    pub save_snapshot_path: Option<PathBuf>,
    pub load_snapshot_path: Option<PathBuf>,
    pub replay_file: Option<replay::ReplayFile>,
    pub replay_verify: bool,
    pub max_ticks: Option<u64>,
    pub replay_checkpoint_interval: u64,
    pub allow_snapshot_fallback: bool,
}

pub(super) fn parse(args: &[String], managed: bool) -> anyhow::Result<Option<WorldFiles>> {
    let opt_path = |flag: &str| -> anyhow::Result<Option<PathBuf>> {
        let prefix = format!("{flag}=");
        anyhow::ensure!(
            args.iter()
                .filter(|arg| *arg == flag || arg.starts_with(&prefix))
                .count()
                <= 1,
            "{flag} specified more than once",
        );
        let Some(path) = parse_cli_flag_str(args, flag)? else {
            return Ok(None);
        };
        anyhow::ensure!(!path.trim().is_empty(), "{flag} requires a file path");
        Ok(Some(PathBuf::from(path)))
    };
    if let Some(inspect_path) = opt_path("--replay-inspect")? {
        println!("{}", replay::inspect_file_json(&inspect_path)?);
        return Ok(None);
    }
    if let Some(inspect_path) = opt_path("--snapshot-inspect")? {
        println!("{}", snapshot::inspect_file_json(&inspect_path)?);
        return Ok(None);
    }
    let record_replay_path = opt_path("--record-replay")?
        .map(std::path::absolute)
        .transpose()?;
    let replay_path = opt_path("--replay")?.map(std::path::absolute).transpose()?;
    let replay_verify = args.iter().any(|a| a == "--replay-verify");
    let max_ticks = parse_cli_flag_str(args, "--ticks")?
        .map(|value| {
            value
                .parse::<u64>()
                .context("--ticks requires a non-negative integer")
        })
        .transpose()?;
    let replay_checkpoint_interval = parse_cli_flag_str(args, "--replay-checkpoint-interval")?
        .map(|value| {
            value
                .parse::<u64>()
                .ok()
                .context("--replay-checkpoint-interval requires a nonnegative integer")
        })
        .transpose()?
        .unwrap_or(replay::DEFAULT_CHECKPOINT_INTERVAL);
    let save_snapshot_path = opt_path("--save-snapshot")?
        .map(std::path::absolute)
        .transpose()?;
    let load_snapshot_path = opt_path("--load-snapshot")?
        .map(std::path::absolute)
        .transpose()?;
    // An explicit restore is a request for a specific world. Do not boot and
    // overwrite that world merely because restoration or verification failed.
    let allow_snapshot_fallback = args.iter().any(|a| a == "--allow-snapshot-fallback");
    if allow_snapshot_fallback {
        anyhow::ensure!(
            load_snapshot_path.is_some(),
            "--allow-snapshot-fallback requires --load-snapshot"
        );
        anyhow::ensure!(
            save_snapshot_path.is_none() && record_replay_path.is_none(),
            "--allow-snapshot-fallback cannot be used with --save-snapshot or --record-replay"
        );
        anyhow::ensure!(
            !managed
                && std::env::var_os("DMRUN_DEPLOY_CHANNEL").is_none()
                && std::env::var_os("DMRUN_DEPLOY_HOLD").is_none(),
            "--allow-snapshot-fallback is only available for standalone worlds"
        );
    }
    anyhow::ensure!(
        replay_path.is_none() || (load_snapshot_path.is_none() && save_snapshot_path.is_none()),
        "snapshot paths cannot be used with --replay",
    );
    validate_outputs(
        &record_replay_path,
        &load_snapshot_path,
        &save_snapshot_path,
    )?;
    if replay_path.is_some() && record_replay_path.is_some() {
        anyhow::bail!("--replay and --record-replay cannot be used together");
    }
    anyhow::ensure!(
        !replay_verify || replay_path.is_some(),
        "--replay-verify requires --replay"
    );
    let replay_file = replay_path
        .as_deref()
        .map(replay::ReplayFile::load)
        .transpose()?;

    Ok(Some(WorldFiles {
        record_replay_path,
        save_snapshot_path,
        load_snapshot_path,
        replay_file,
        replay_verify,
        max_ticks,
        replay_checkpoint_interval,
        allow_snapshot_fallback,
    }))
}

pub(super) fn validate_outputs(
    record_replay_path: &Option<PathBuf>,
    load_snapshot_path: &Option<PathBuf>,
    save_snapshot_path: &Option<PathBuf>,
) -> anyhow::Result<()> {
    if let Some(record) = record_replay_path {
        for snap in load_snapshot_path.iter().chain(save_snapshot_path) {
            anyhow::ensure!(
                !same_world_file(snap, record)?,
                "snapshot and replay output paths must be distinct"
            );
        }
        // DMRPLAY1 reconstructs its starting state from world/New and
        // the seed. It cannot embed an arbitrary restored heap.
        anyhow::ensure!(
            load_snapshot_path.is_none(),
            "--record-replay cannot start from --load-snapshot; record a fresh world"
        );
    }
    Ok(())
}

pub(super) fn save(
    vm: &mut interp::Vm,
    snap_path: &Path,
    dme: &Path,
    fingerprint: [u8; 32],
    defines: &[(String, String)],
) -> anyhow::Result<()> {
    let summary = snapshot::save_snapshot(
        vm,
        snap_path,
        &dme.to_string_lossy(),
        fingerprint,
        defines.to_vec(),
    )?;
    eprintln!(
        "[snapshot] saved {} ({} bytes from {} raw, {} objs, {} lists, {:.1} ms, hash={}..)",
        summary.path.display(),
        summary.bytes_written,
        summary.uncompressed_bytes,
        summary.live_objs,
        summary.list_count,
        summary.elapsed.as_secs_f64() * 1000.0,
        &replay::hex32(&summary.state_hash)[..16],
    );
    Ok(())
}
