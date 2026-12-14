//! Static previews for a trusted local source tree. Do not call the usual
//! world loader here: even prewarm installs a cache and retains boot history.
use anyhow::{bail, ensure, Result};
use dm::ast::{BinaryOp, Expression, Term};
use dm::constants::Constant;
use dm::objtree::{ObjectTree, TypeRef, VarValue};
use std::collections::HashMap;
use std::io::{self, Write};
use std::path::Path;

const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_ROWS: usize = 100_000;

pub(crate) fn run(args: &[String]) -> Result<()> {
    let mut flags = args[2..].iter();
    let mut project = false;
    while let Some(arg) = flags.next() {
        match arg.as_str() {
            "--lenient" | "--no-lenient" => {}
            "-D" | "--config" => {
                ensure!(
                    flags
                        .next()
                        .is_some_and(|s| !s.starts_with('-') && !s.is_empty()),
                    "missing option value"
                );
            }
            arg if arg.starts_with("-D") || arg.starts_with("--config=") => {}
            arg if !project
                && !arg.starts_with('-')
                && arg.to_ascii_lowercase().ends_with(".dme") =>
            {
                project = true
            }
            _ => bail!(
                "usage: dmrun atelier-index file.dme [--config file.toml] [--lenient] [-D define]"
            ),
        }
    }
    ensure!(project, "atelier-index requires an explicit .dme");
    let cwd = std::env::current_dir()?;
    let settings =
        crate::resolve_run_settings(args, &cwd, |key| crate::settings::env_var(key).ok())
            .map_err(|_| anyhow::anyhow!("invalid project settings"))?;
    let dme = cwd.join(&settings.dme);
    let root = dme.parent().unwrap_or(&cwd).canonicalize()?;

    // Same config and precedence as prewarm, without logging configuration,
    // macro values, source filenames or parse diagnostics.
    let config = match std::fs::read(root.join("dmrun.json")) {
        Ok(bytes) => serde_json::from_slice::<crate::compat::Config>(&bytes)
            .map_err(|_| anyhow::anyhow!("invalid dmrun.json"))?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Default::default(),
        Err(e) => return Err(e.into()),
    };
    let ctx = dm::Context::default();
    let mut pp = dm::preprocessor::Preprocessor::new(&ctx, dme)
        .map_err(|_| anyhow::anyhow!("cannot read project source"))?;
    for (key, value) in crate::build_predefines(&config.defines, &settings.extra_defines) {
        pp.define(&key, &value);
    }
    // As in prewarm, --lenient controls runtime compatibility, not parse errors.
    let indents = dm::indents::IndentProcessor::new(&ctx, pp);
    let (fatal, tree) = dm::parser::Parser::new(&ctx, indents).parse_object_tree_2();
    let errors = ctx
        .errors()
        .iter()
        .filter(|e| e.severity() == dm::Severity::Error)
        .count();
    ensure!(
        !fatal && errors == 0,
        "project failed to parse ({errors} diagnostics)"
    );
    let json = index(&tree, &root)?;
    io::stdout().lock().write_all(&json)?;
    Ok(())
}

fn valid_type(path: &str) -> bool {
    path.len() <= 512
        && path.split('/').skip(1).all(|part| {
            let mut bytes = part.bytes();
            part.len() <= 128
                && bytes
                    .next()
                    .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
                && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
}

// Check the final resource name after normal DM FILE_DIR and case resolution.
// Keep unresolved references (source-only projects) but do not follow symlinks.
fn valid_icon(root: &Path, file: &str) -> bool {
    if file.encode_utf16().count() > 512
        || !file.to_ascii_lowercase().ends_with(".dmi")
        || file.contains(['\\', ':', '%', '?', '#'])
        || file.chars().any(char::is_control)
        || file.split('/').any(|s| {
            matches!(s, "" | "." | "..")
                || s.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}') != s
        })
    {
        return false;
    }
    let mut path = root.to_path_buf();
    for part in file.split('/') {
        path.push(part);
        match std::fs::symlink_metadata(&path) {
            Ok(m) if m.is_symlink() => return false,
            Ok(_) => {}
            Err(e) => return e.kind() == io::ErrorKind::NotFound,
        }
    }
    path.is_file()
}

// Resolve the nearest initializer, never falling through to a parent's literal
// after an override. A folded constant alone could be an interpolation or call.
fn literal(value: &VarValue) -> Option<&Term> {
    let mut term = value.expression.as_ref()?.as_term()?;
    while let Term::Expr(inner) = term {
        term = inner.as_term()?;
    }
    Some(term)
}

fn state(value: &VarValue) -> Option<String> {
    if value.location.is_builtins() {
        return Some(String::new());
    }
    let Term::String(s) = literal(value)? else {
        return None;
    };
    // __FILE__ becomes a plain string token. Reject path-shaped literals
    // before processing escapes too, especially drive and UNC paths.
    if s.contains(['/', '\\', ':']) {
        return None;
    }
    let state = crate::text::parse_string_literal(s);
    if state.encode_utf16().count() > 256
        || state
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
        || state.rsplit_once('.').is_some_and(|(_, ext)| {
            ext.eq_ignore_ascii_case("dm") || ext.eq_ignore_ascii_case("dme")
        })
    {
        return None;
    }
    Some(state)
}

// NORTH|WEST is another common spelling of NORTHWEST. Let the parser
// compute its value, but check the syntax so pick(), vars, etc. cannot pass.
fn compass(expr: &Expression) -> bool {
    if let Expression::BinaryOp {
        op: BinaryOp::BitOr,
        lhs,
        rhs,
    } = expr
    {
        return compass(lhs) && compass(rhs);
    }
    match expr.as_term() {
        Some(Term::Int(_) | Term::Float(_)) => true,
        Some(Term::Expr(inner)) => compass(inner),
        Some(Term::Ident(name)) => matches!(
            name.as_str(),
            "NORTH"
                | "SOUTH"
                | "EAST"
                | "WEST"
                | "NORTHEAST"
                | "SOUTHEAST"
                | "NORTHWEST"
                | "SOUTHWEST"
        ),
        _ => false,
    }
}

fn direction(value: &VarValue) -> Option<u8> {
    if value.location.is_builtins() {
        return Some(2);
    }
    if !compass(value.expression.as_ref()?) {
        return None;
    }
    let Constant::Float(dir) = value.constant.as_ref()? else {
        return None;
    };
    [1, 2, 4, 8, 5, 6, 9, 10]
        .into_iter()
        .find(|n| f32::from(*n) == *dir)
}

fn appearance(ty: TypeRef<'_>) -> Option<(&str, String, u8)> {
    let Term::Resource(file) = literal(ty.get_value("icon")?)? else {
        return None;
    };
    Some((
        file,
        state(ty.get_value("icon_state")?)?,
        direction(ty.get_value("dir")?)?,
    ))
}

fn index(tree: &ObjectTree, root: &Path) -> Result<Vec<u8>> {
    let object = tree.expect("/obj");
    let turf = tree.expect("/turf");
    let mut candidates: Vec<_> = tree
        .iter_types()
        .filter(|ty| {
            ((ty.path.starts_with("/obj/") && ty.is_subtype_of(&object))
                || (ty.path.starts_with("/turf/") && ty.is_subtype_of(&turf)))
                && valid_type(&ty.path)
        })
        .collect();
    candidates.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    let mut files = HashMap::new();
    let mut out = br#"{"format":"dmrun-atelier-icons-v1","types":["#.to_vec();
    let mut count = 0;
    for ty in candidates {
        let Some((file, state, dir)) = appearance(ty) else {
            continue;
        };
        if !*files.entry(file).or_insert_with(|| valid_icon(root, file)) {
            continue;
        }
        ensure!(count < MAX_ROWS, "icon index exceeds 100000 types");
        if count != 0 {
            out.push(b',');
        }
        serde_json::to_writer(&mut out, &(&ty.path, file, state, dir))?;
        ensure!(out.len() + 3 <= MAX_BYTES, "icon index exceeds 16 MiB");
        count += 1;
    }
    ensure!(count != 0, "no static object or turf icons");
    out.extend_from_slice(b"]}\n");
    Ok(out)
}
