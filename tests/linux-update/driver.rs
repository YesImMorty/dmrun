//! Drive the public updater against the isolated loopback fixture.
use dmrun_client::updater::*;
use std::{env, path::PathBuf};

fn main() -> Result<(), String> {
    let endpoint = env::args().nth(1).unwrap();
    assert!(endpoint.starts_with("http://127.0.0.1:"));
    let target = PathBuf::from(env::var_os("DMRUN_CLIENT_HOME").unwrap()).join("bin/dmrun-client");
    let result = check_for_updates_with_exe(
        "1.0.0",
        &[endpoint],
        TargetPlatform::current(),
        Some(&target),
    )?;
    let UpdateCheckOutcome::Available(candidate) = result else {
        println!("UP_TO_DATE");
        return Ok(());
    };
    match download_and_prepare_update_with_fallback(
        &candidate,
        Some(&target),
        &env::temp_dir(),
        |_| {},
    )? {
        PreparedUpdate::FullInstaller { installer_path } => {
            println!("FULL");
            launch_verified_installer(&installer_path)
        }
        PreparedUpdate::DeltaBinary {
            target_exe,
            staged_exe,
            patch_file,
            ..
        } => {
            println!("DELTA");
            apply_delta_and_relaunch(&target_exe, &staged_exe, &patch_file)
        }
    }
}
