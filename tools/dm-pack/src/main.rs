use std::path::PathBuf;

use anyhow::{bail, Result};
use dmrun_pack::bundle::{
    build_bundle, inspect_bundle, parse_define_spec, unpack_bundle, verify_bundle, BuildOptions,
};
use dmrun_pack::rsc::{extract_rsc, inspect_rsc};

fn usage() {
    eprintln!(
        "\
dmrun-pack {} — DMRun portable world bundle & stock .rsc CLI

USAGE:
  dmrun-pack build <world.dme> -o <out.dmrunpkg> [-D NAME[=VAL]]... [--allow-missing] [--level 0-9] [--json]
  dmrun-pack inspect <pkg.dmrunpkg> [--list] [--json]
  dmrun-pack verify <pkg.dmrunpkg> [--json]
  dmrun-pack unpack <pkg.dmrunpkg> -o <dir> [--json]
  dmrun-pack inspect-rsc <file.rsc> [--extract <dir>] [--json]
",
        env!("CARGO_PKG_VERSION")
    );
}

fn print_json(report: &impl serde::Serialize) -> Result<()> {
    use std::io::{BufWriter, Write};
    let mut writer = BufWriter::with_capacity(128 * 1024, std::io::stdout().lock());
    serde_json::to_writer_pretty(&mut writer, report)?;
    writeln!(writer)?;
    writer.flush()?;
    Ok(())
}

fn main() {
    if let Err(err) = run() {
        eprintln!("dmrun-pack error: {err:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let Some(cmd) = args.next() else {
        usage();
        std::process::exit(2);
    };

    match cmd.as_str() {
        "-h" | "--help" => {
            usage();
            Ok(())
        }
        "build" => cmd_build(args),
        "inspect" => cmd_inspect(args),
        "verify" => cmd_verify(args),
        "unpack" => cmd_unpack(args),
        "inspect-rsc" => cmd_inspect_rsc(args),
        other => {
            usage();
            bail!("unknown subcommand: {other:?}");
        }
    }
}

fn cmd_build(mut args: impl Iterator<Item = String>) -> Result<()> {
    let mut dme: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut options = BuildOptions::default();
    let mut json_output = false;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-o" | "--output" => {
                let val = args.next().ok_or_else(|| anyhow::anyhow!("-o requires a path"))?;
                out = Some(PathBuf::from(val));
            }
            "-D" => {
                let val = args
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("-D requires NAME[=VALUE]"))?;
                options.defines.push(parse_define_spec(&val));
            }
            "--allow-missing" => options.allow_missing = true,
            "--level" => {
                let val = args
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("--level requires 0..=9"))?;
                options.compression_level = val.parse()?;
            }
            "--json" => json_output = true,
            other if other.starts_with("-D") => {
                options.defines.push(parse_define_spec(&other[2..]));
            }
            other if !other.starts_with('-') && dme.is_none() => {
                dme = Some(PathBuf::from(other));
            }
            other => bail!("unexpected argument to build: {other:?}"),
        }
    }

    let dme = dme.ok_or_else(|| anyhow::anyhow!("build requires <world.dme>"))?;
    let out = out.ok_or_else(|| anyhow::anyhow!("build requires -o <out.dmrunpkg>"))?;
    let report = build_bundle(&dme, &out, &options)?;

    if json_output {
        print_json(&report)?;
    } else {
        let m = &report.manifest;
        let s = &m.stats;
        println!(
            "Built {} ({} bytes, ratio {:.1}%, {:.2} ms)",
            report.output_path,
            report.package_bytes,
            report.compression_ratio * 100.0,
            report.elapsed_ms
        );
        println!(
            "  World: {} (entry: {})",
            m.world_name, m.entry_dme
        );
        println!(
            "  Files: {} total ({} source, {} map, {} skin, {} resource, {} config), {} bytes uncompressed",
            s.total_files,
            s.source_files,
            s.map_files,
            s.skin_files,
            s.resource_files,
            s.config_files,
            s.total_uncompressed_bytes
        );
        println!(
            "  Tree : {} types, {} procs, {} vars, {} macros",
            s.types, s.procs, s.vars, s.macros
        );
        println!("  Root SHA-256: {}", m.root_sha256);
    }
    Ok(())
}

fn cmd_inspect(args: impl Iterator<Item = String>) -> Result<()> {
    let mut pkg: Option<PathBuf> = None;
    let mut json_output = false;
    let mut list_entries = false;

    for arg in args {
        match arg.as_str() {
            "--json" => json_output = true,
            "--list" | "-l" => list_entries = true,
            other if !other.starts_with('-') && pkg.is_none() => {
                pkg = Some(PathBuf::from(other));
            }
            other => bail!("unexpected argument to inspect: {other:?}"),
        }
    }

    let pkg = pkg.ok_or_else(|| anyhow::anyhow!("inspect requires <pkg.dmrunpkg>"))?;
    let report = inspect_bundle(&pkg)?;

    if json_output {
        print_json(&report)?;
    } else {
        let m = &report.manifest;
        let s = &m.stats;
        println!("Package      : {}", report.package_path);
        println!("Format       : v{} (codec={})", report.format_version, report.codec);
        println!("World        : {} (entry: {})", m.world_name, m.entry_dme);
        println!(
            "Sizes        : {} bytes package ({} manifest + {} compressed payload, {:.1}% of {} uncompressed)",
            report.package_bytes,
            report.manifest_bytes,
            report.compressed_payload_bytes,
            report.compression_ratio * 100.0,
            s.total_uncompressed_bytes
        );
        println!(
            "Files        : {} total ({} source, {} map, {} skin, {} script, {} resource, {} config)",
            s.total_files,
            s.source_files,
            s.map_files,
            s.skin_files,
            s.script_files,
            s.resource_files,
            s.config_files
        );
        println!(
            "ObjectTree   : {} types, {} procs, {} vars, {} macros",
            s.types, s.procs, s.vars, s.macros
        );
        println!("Manifest SHA : {}", report.manifest_sha256);
        println!("Root SHA-256 : {}", m.root_sha256);
        if list_entries {
            println!("Entries:");
            for e in &m.entries {
                let crc = e
                    .byond_crc32
                    .as_deref()
                    .map(|c| format!(" byond_crc={c}"))
                    .unwrap_or_default();
                println!(
                    "  [{:<6}] {:>8} B  {}  {}{}",
                    e.kind.as_str(),
                    e.size,
                    &e.sha256[..12],
                    e.path,
                    crc
                );
            }
        }
    }
    Ok(())
}

fn cmd_verify(args: impl Iterator<Item = String>) -> Result<()> {
    let mut pkg: Option<PathBuf> = None;
    let mut json_output = false;

    for arg in args {
        match arg.as_str() {
            "--json" => json_output = true,
            other if !other.starts_with('-') && pkg.is_none() => {
                pkg = Some(PathBuf::from(other));
            }
            other => bail!("unexpected argument to verify: {other:?}"),
        }
    }

    let pkg = pkg.ok_or_else(|| anyhow::anyhow!("verify requires <pkg.dmrunpkg>"))?;
    let report = verify_bundle(&pkg)?;

    if json_output {
        print_json(&report)?;
    } else {
        println!(
            "OK: verified {} entries ({} bytes) in {:.2} ms",
            report.verified_entries, report.verified_bytes, report.elapsed_ms
        );
        println!("  Root SHA-256: {}", report.root_sha256);
    }
    Ok(())
}

fn cmd_unpack(mut args: impl Iterator<Item = String>) -> Result<()> {
    let mut pkg: Option<PathBuf> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut json_output = false;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-o" | "--output" => {
                let val = args.next().ok_or_else(|| anyhow::anyhow!("-o requires a directory"))?;
                out_dir = Some(PathBuf::from(val));
            }
            "--json" => json_output = true,
            other if !other.starts_with('-') && pkg.is_none() => {
                pkg = Some(PathBuf::from(other));
            }
            other => bail!("unexpected argument to unpack: {other:?}"),
        }
    }

    let pkg = pkg.ok_or_else(|| anyhow::anyhow!("unpack requires <pkg.dmrunpkg>"))?;
    let out_dir = out_dir.ok_or_else(|| anyhow::anyhow!("unpack requires -o <dir>"))?;
    let report = unpack_bundle(&pkg, &out_dir)?;

    if json_output {
        print_json(&report)?;
    } else {
        println!(
            "Unpacked {} files ({} bytes) into {} in {:.2} ms",
            report.extracted_files, report.extracted_bytes, report.output_dir, report.elapsed_ms
        );
        println!("  Entry DME   : {}/{}", report.output_dir, report.entry_dme);
        println!("  Root SHA-256: {}", report.root_sha256);
    }
    Ok(())
}

fn cmd_inspect_rsc(mut args: impl Iterator<Item = String>) -> Result<()> {
    let mut rsc: Option<PathBuf> = None;
    let mut extract_dir: Option<PathBuf> = None;
    let mut json_output = false;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--extract" => {
                let val = args
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("--extract requires a directory"))?;
                extract_dir = Some(PathBuf::from(val));
            }
            "--json" => json_output = true,
            other if !other.starts_with('-') && rsc.is_none() => {
                rsc = Some(PathBuf::from(other));
            }
            other => bail!("unexpected argument to inspect-rsc: {other:?}"),
        }
    }

    let rsc = rsc.ok_or_else(|| anyhow::anyhow!("inspect-rsc requires <file.rsc>"))?;
    let summary = match extract_dir {
        Some(ref dir) => extract_rsc(&rsc, dir)?,
        None => inspect_rsc(&rsc)?,
    };

    if json_output {
        print_json(&summary)?;
    } else {
        println!(
            "RSC Archive: {} ({} bytes, {} active / {} deleted records, {} valid CRC, {} payload bytes)",
            summary.path,
            summary.file_size,
            summary.active_records,
            summary.deleted_records,
            summary.valid_crc_records,
            summary.total_payload_bytes
        );
        for e in &summary.entries {
            let status = if e.crc_valid { "OK" } else { "BAD_CRC" };
            println!(
                "  #{:<3} [{:<5}] {:>8} B  crc={}({})  sha256={}  {}",
                e.index,
                e.kind,
                e.size,
                e.stored_crc32,
                status,
                &e.sha256[..12],
                e.name
            );
        }
        if let Some(dir) = extract_dir {
            println!("Extracted {} active entries into {}", summary.active_records, dir.display());
        }
    }
    Ok(())
}
