use std::collections::HashMap;
use std::io::{self, BufReader, BufWriter};
use std::path::PathBuf;

use dmrun_lsp::lsp::{LspConfig, LspServer};
use dmrun_lsp::workspace::{parse_define_arg, WorkspaceIndex};

fn main() {
    let mut args = std::env::args().skip(1);
    let mut config = LspConfig::default();
    let mut benchmark_dme: Option<PathBuf> = None;
    let mut json_output = false;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dme" => {
                let Some(val) = args.next() else {
                    eprintln!("dmrun-lsp: --dme requires a path");
                    std::process::exit(2);
                };
                config.dme_path = Some(PathBuf::from(val));
            }
            "-D" => {
                let Some(val) = args.next() else {
                    eprintln!("dmrun-lsp: -D requires NAME[=VALUE]");
                    std::process::exit(2);
                };
                config.defines.push(parse_define_arg(&val));
            }
            "--benchmark" => {
                let Some(val) = args.next() else {
                    eprintln!("dmrun-lsp: --benchmark requires a .dme path");
                    std::process::exit(2);
                };
                benchmark_dme = Some(PathBuf::from(val));
            }
            "--json" => json_output = true,
            "-h" | "--help" => {
                eprintln!(
                    "Usage: dmrun-lsp [--dme <world.dme>] [-D NAME[=VAL]]... [--benchmark <world.dme> [--json]]"
                );
                std::process::exit(0);
            }
            other if other.starts_with("-D") => {
                config.defines.push(parse_define_arg(&other[2..]));
            }
            other => {
                eprintln!("dmrun-lsp: unexpected argument {other:?}");
                std::process::exit(2);
            }
        }
    }

    if let Some(dme) = benchmark_dme {
        match WorkspaceIndex::build(&dme, &config.defines, &HashMap::new()) {
            Ok(index) => {
                if json_output {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&index.stats).expect("serialize stats")
                    );
                } else {
                    let s = &index.stats;
                    println!(
                        "Indexed {} in {:.2} ms: {} files, {} types, {} procs, {} vars, {} macros ({} user), {} symbols, {} diagnostics ({} errors, {} warnings)",
                        s.dme_path,
                        s.elapsed_ms,
                        s.files,
                        s.types,
                        s.procs,
                        s.vars,
                        s.macros,
                        s.user_macros,
                        s.symbols,
                        s.diagnostics,
                        s.errors,
                        s.warnings
                    );
                }
                std::process::exit(0);
            }
            Err(err) => {
                eprintln!("dmrun-lsp benchmark failed: {err:#}");
                std::process::exit(1);
            }
        }
    }

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = BufWriter::new(stdout.lock());

    let mut server = LspServer::new(config);
    match server.run(&mut reader, &mut writer) {
        Ok(code) => std::process::exit(code),
        Err(err) => {
            eprintln!("dmrun-lsp error: {err:#}");
            std::process::exit(1);
        }
    }
}
