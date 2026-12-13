//! CLI utility (`dmrun-delta`) for generating, applying, and inspecting `dmrpatch-v1`
//! incremental binary delta patches for DMRun Native Client releases.
//!
//! Usage:
//!   dmrun-delta create <old-file> <new-file> <out.dmrpatch> [--codec brotli|deflate]
//!   dmrun-delta apply <old-file> <in.dmrpatch> <out-file>
//!   dmrun-delta inspect <in.dmrpatch>

use dmrun_client::delta_update::{
    PatchCodec, apply_patch_file, create_patch_file_with_codec, inspect_patch_file,
};
use std::path::PathBuf;

fn main() {
    if let Err(err) = run() {
        eprintln!("dmrun-delta error: {err}");
        std::process::exit(1);
    }
}

fn print_usage() {
    eprintln!(
        "DMRun Binary Delta Patch Tool (dmrpatch-v1)\n\n\
         USAGE:\n\
           dmrun-delta create <old-file> <new-file> <out.dmrpatch> [--codec brotli|deflate]\n\
           dmrun-delta apply <old-file> <in.dmrpatch> <out-file>\n\
           dmrun-delta inspect <in.dmrpatch>\n"
    );
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print_usage();
        return Ok(());
    }

    match args[0].as_str() {
        "create" => {
            if args.len() < 4 {
                print_usage();
                return Err(
                    "create requires <old-file> <new-file> <out.dmrpatch>".to_string(),
                );
            }
            let old_path = PathBuf::from(&args[1]);
            let new_path = PathBuf::from(&args[2]);
            let out_path = PathBuf::from(&args[3]);
            let mut codec = PatchCodec::default();
            let mut i = 4;
            while i < args.len() {
                match args[i].as_str() {
                    "--codec" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "--codec requires a value (brotli|deflate)".to_string())?;
                        codec = PatchCodec::parse_name(val)?;
                        i += 2;
                    }
                    other => {
                        return Err(format!("Unknown create option: {other}"));
                    }
                }
            }
            let meta = create_patch_file_with_codec(&old_path, &new_path, &out_path, codec)?;
            let json = serde_json::to_string_pretty(&meta)
                .map_err(|e| format!("Failed serializing patch metadata: {e}"))?;
            println!("{json}");
            Ok(())
        }
        "apply" => {
            if args.len() != 4 {
                print_usage();
                return Err("apply requires <old-file> <in.dmrpatch> <out-file>".to_string());
            }
            let old_path = PathBuf::from(&args[1]);
            let patch_path = PathBuf::from(&args[2]);
            let out_path = PathBuf::from(&args[3]);
            let meta = apply_patch_file(&old_path, &patch_path, &out_path)?;
            let json = serde_json::to_string_pretty(&meta)
                .map_err(|e| format!("Failed serializing patch metadata: {e}"))?;
            println!("{json}");
            Ok(())
        }
        "inspect" => {
            if args.len() != 2 {
                print_usage();
                return Err("inspect requires <in.dmrpatch>".to_string());
            }
            let patch_path = PathBuf::from(&args[1]);
            let (_, meta) = inspect_patch_file(&patch_path)?;
            let json = serde_json::to_string_pretty(&meta)
                .map_err(|e| format!("Failed serializing patch metadata: {e}"))?;
            println!("{json}");
            Ok(())
        }
        other => {
            print_usage();
            Err(format!("Unknown subcommand: {other}"))
        }
    }
}
