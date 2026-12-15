//! Deterministic, checksum-verified `.dmrunpkg` portable world bundle format.
//!
//! Binary layout (Format Version 1):
//! - `[0..8]`                Magic `b"DMRUNPKG"`
//! - `[8..10]`               `u16 LE` format_version (`1`)
//! - `[10..12]`              `u16 LE` compression codec (`1` = gzip)
//! - `[12..16]`              `u32 LE` flags (`0`)
//! - `[16..48]`              32-byte raw SHA-256 of canonical `manifest.json` bytes
//! - `[48..52]`              `u32 LE` manifest JSON length in bytes (`M`)
//! - `[52..52+M]`            UTF-8 canonical `manifest.json`
//! - `[52+M..]`              Deterministic gzip stream (`mtime = 0`) of raw entry
//!   payloads concatenated in manifest entry order

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{bail, ensure, Context, Result};
use dm::constants::Constant;
use dm::lexer::{LocatedToken, Token};
use flate2::bufread::GzDecoder;
use flate2::{Compression, GzBuilder};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::output::{extraction_path, validate_path, PendingFile, IO_SIZE};
use crate::rsc::{hex_lower, update_crc};

pub const MAGIC: &[u8; 8] = b"DMRUNPKG";
pub const FORMAT_VERSION: u16 = 1;
pub const CODEC_GZIP: u16 = 1;
pub const HEADER_SIZE: usize = 52;
const MAX_MANIFEST_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    Dme,
    Source,
    Map,
    Skin,
    Script,
    Icon,
    Sound,
    Font,
    Config,
    I18n,
    Asset,
}

impl EntryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dme => "dme",
            Self::Source => "source",
            Self::Map => "map",
            Self::Skin => "skin",
            Self::Script => "script",
            Self::Icon => "icon",
            Self::Sound => "sound",
            Self::Font => "font",
            Self::Config => "config",
            Self::I18n => "i18n",
            Self::Asset => "asset",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BundleStats {
    pub source_files: usize,
    pub map_files: usize,
    pub skin_files: usize,
    pub script_files: usize,
    pub resource_files: usize,
    pub config_files: usize,
    pub total_files: usize,
    pub total_uncompressed_bytes: u64,
    pub types: usize,
    pub procs: usize,
    pub vars: usize,
    pub macros: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BundleEntry {
    pub path: String,
    pub kind: EntryKind,
    pub size: u64,
    pub offset: u64,
    pub sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub byond_crc32: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BundleManifest {
    pub format_version: u16,
    pub tool_version: String,
    pub world_name: String,
    pub entry_dme: String,
    pub defines: Vec<String>,
    pub compiler_schema: String,
    pub stats: BundleStats,
    pub root_sha256: String,
    pub entries: Vec<BundleEntry>,
}

#[derive(Debug, Clone)]
pub struct BuildOptions {
    pub defines: Vec<(String, String)>,
    pub allow_missing: bool,
    pub compression_level: u32,
}

impl Default for BuildOptions {
    fn default() -> Self {
        Self {
            defines: Vec::new(),
            allow_missing: false,
            compression_level: 6,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct BuildReport {
    pub output_path: String,
    pub package_bytes: u64,
    pub manifest_bytes: usize,
    pub compressed_payload_bytes: u64,
    pub compression_ratio: f64,
    pub elapsed_ms: f64,
    pub manifest: BundleManifest,
}

#[derive(Debug, Clone, Serialize)]
pub struct InspectReport {
    pub package_path: String,
    pub package_bytes: u64,
    pub format_version: u16,
    pub codec: u16,
    pub manifest_bytes: usize,
    pub manifest_sha256: String,
    pub compressed_payload_bytes: u64,
    pub compression_ratio: f64,
    pub manifest: BundleManifest,
}

#[derive(Debug, Clone, Serialize)]
pub struct VerifyReport {
    pub package_path: String,
    pub verified_entries: usize,
    pub verified_bytes: u64,
    pub root_sha256: String,
    pub manifest_sha256: String,
    pub elapsed_ms: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct UnpackReport {
    pub package_path: String,
    pub output_dir: String,
    pub entry_dme: String,
    pub extracted_files: usize,
    pub extracted_bytes: u64,
    pub root_sha256: String,
    pub elapsed_ms: f64,
}

/// Tee iterator that observes every `Token::Resource` emitted by `Preprocessor`
/// without altering the token stream fed into `IndentProcessor` and `Parser`.
struct ResourceCollector<'a, I> {
    inner: I,
    resources: &'a mut BTreeSet<String>,
}

impl<I: Iterator<Item = LocatedToken>> Iterator for ResourceCollector<'_, I> {
    type Item = LocatedToken;

    fn next(&mut self) -> Option<Self::Item> {
        let tok = self.inner.next()?;
        if let Token::Resource(ref r) = tok.token {
            self.resources.insert(r.clone());
        }
        Some(tok)
    }
}

/// Parse `<world.dme>` with `dmrun-lang`, collect all transitive includes and
/// referenced media resources, verify zero missing files, and write a
/// deterministic `.dmrunpkg` bundle.
pub fn build_bundle(
    dme_path: &Path,
    out_path: &Path,
    options: &BuildOptions,
) -> Result<BuildReport> {
    let start = Instant::now();
    let dme_canon = dme_path
        .canonicalize()
        .with_context(|| format!("failed to locate DME file {}", dme_path.display()))?;
    ensure!(
        dme_canon.is_file(),
        "DME path is not a file: {}",
        dme_canon.display()
    );
    let env_dir = dme_canon
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| anyhow::anyhow!("DME file has no parent directory"))?
        .to_path_buf();

    // Combine explicit CLI defines with any defines declared in `dmrun.json`.
    let mut effective_defines: Vec<(String, String)> = Vec::new();
    let mut seen_def_names = HashSet::new();
    for (k, v) in &options.defines {
        if seen_def_names.insert(k.clone()) {
            effective_defines.push((k.clone(), v.clone()));
        }
    }
    let dmrun_json = env_dir.join("dmrun.json");
    if dmrun_json.is_file() {
        let canon = dmrun_json.canonicalize()?;
        relative_posix_path(&env_dir, &canon)?;
        let reader = BufReader::with_capacity(IO_SIZE, File::open(canon)?);
        if let Ok(val) = serde_json::from_reader::<_, serde_json::Value>(reader) {
            if let Some(arr) = val.get("defines").and_then(serde_json::Value::as_array) {
                for item in arr.iter().filter_map(serde_json::Value::as_str) {
                    let (k, v) = parse_define_spec(item);
                    if seen_def_names.insert(k.clone()) {
                        effective_defines.push((k, v));
                    }
                }
            }
        }
    }

    let ctx = dm::Context::default();
    let mut pp = dm::preprocessor::Preprocessor::with_dependencies(&ctx, dme_canon.clone(), true)
        .map_err(|e| {
        anyhow::anyhow!(
            "failed to preprocess {}: {}",
            dme_canon.display(),
            e.description()
        )
    })?;
    for (name, val) in &effective_defines {
        pp.define(name, val);
    }

    let mut referenced_resources = BTreeSet::new();
    let tree = {
        let tee = ResourceCollector {
            inner: pp.by_ref(),
            resources: &mut referenced_resources,
        };
        dm::parser::parse(&ctx, dm::indents::IndentProcessor::new(&ctx, tee))
    };

    let errors = ctx.take_errors();
    let mut missing_files: Vec<String> = Vec::new();
    for err in &errors {
        let desc = err.description();
        if desc.contains("failed to find #include") || desc.contains("failed to open") {
            missing_files.push(desc.to_owned());
        }
    }

    let macro_count = pp.defines().len();
    let outputs = pp.outputs().clone();
    let file_dirs = pp.file_dirs().to_vec();
    let deps = pp.take_dependencies();

    // Collect every file into a sorted, deduplicated table keyed by POSIX relative path.
    let mut collected: BTreeMap<String, (EntryKind, PathBuf)> = BTreeMap::new();

    let entry_dme_rel = relative_posix_path(&env_dir, &dme_canon)?;
    collected.insert(entry_dme_rel.clone(), (EntryKind::Dme, dme_canon.clone()));

    if let Some(deps) = &deps {
        for path in deps.included_files() {
            if !path.is_file() {
                missing_files.push(format!("missing included file: {}", path.display()));
                continue;
            }
            let canon = path.canonicalize()?;
            let rel = relative_posix_path(&env_dir, &canon)?;
            if rel == entry_dme_rel {
                continue;
            }
            let kind = classify_included_file(&canon);
            collected.entry(rel).or_insert((kind, canon));
        }
    }

    // Ensure maps, skins, and scripts from preprocessor Outputs are all included.
    for (list, kind) in [
        (&outputs.maps, EntryKind::Map),
        (&outputs.skins, EntryKind::Skin),
        (&outputs.scripts, EntryKind::Script),
    ] {
        for p in list {
            if !p.is_file() {
                missing_files.push(format!("missing {} file: {}", kind.as_str(), p.display()));
                continue;
            }
            let canon = p.canonicalize()?;
            let rel = relative_posix_path(&env_dir, &canon)?;
            collected.entry(rel).or_insert((kind, canon));
        }
    }

    // Resolve every referenced `'resource'` literal against env_dir & FILE_DIR.
    for res in &referenced_resources {
        let normalized = res.replace('\\', "/");
        if let Some(found) = resolve_asset_file(&env_dir, &file_dirs, &normalized)? {
            let rel = relative_posix_path(&env_dir, &found)?;
            let kind = classify_resource_file(&found);
            collected.entry(rel).or_insert((kind, found));
        } else {
            missing_files.push(format!("missing resource: '{normalized}'"));
        }
    }

    // Include `dmrun.json` and `i18n/*.json` runtime config/localization files if present.
    if dmrun_json.is_file() {
        let canon = dmrun_json.canonicalize()?;
        let rel = relative_posix_path(&env_dir, &canon)?;
        collected.entry(rel).or_insert((EntryKind::Config, canon));
    }
    let i18n_dir = env_dir.join("i18n");
    if i18n_dir.is_dir() {
        relative_posix_path(&env_dir, &i18n_dir.canonicalize()?)?;
        // The manifest BTreeMap is already sorted. Avoid a second filename list.
        for entry in fs::read_dir(&i18n_dir)? {
            let path = entry?.path();
            if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("json"))
                && path.is_file()
            {
                let canon = path.canonicalize()?;
                let rel = relative_posix_path(&env_dir, &canon)?;
                collected.entry(rel).or_insert((EntryKind::I18n, canon));
            }
        }
    }

    if !missing_files.is_empty() && !options.allow_missing {
        missing_files.sort();
        missing_files.dedup();
        bail!(
            "cannot build bundle: {} missing file(s):\n  - {}",
            missing_files.len(),
            missing_files.join("\n  - ")
        );
    }

    // Extract world metadata & ObjectTree counts.
    let world_name = tree
        .find("/world")
        .and_then(|w| w.get_value("name"))
        .and_then(|v| v.constant.as_ref())
        .and_then(|c| match c {
            Constant::String(s) => Some(s.as_str().to_owned()),
            _ => None,
        })
        .unwrap_or_else(|| {
            dme_canon
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("world")
                .to_owned()
        });

    let mut types_count = 0usize;
    let mut procs_count = 0usize;
    let mut vars_count = 0usize;
    for ty in tree.iter_types() {
        if !ty.is_root() {
            types_count += 1;
        }
        vars_count += ty.vars.len();
        for tp in ty.procs.values() {
            procs_count += tp.value.len();
        }
    }

    // Release compiler state before processing potentially large media.
    drop(tree);
    drop(pp);
    drop(ctx);

    // Hashes have fixed-width hex encodings. Reserve the exact manifest
    // length up front so the gzip stream can go directly to the output file.
    let mut entries = Vec::with_capacity(collected.len());
    let mut raw_offset = 0u64;
    let output_canon = out_path.canonicalize().ok();

    let mut source_files = 0usize;
    let mut map_files = 0usize;
    let mut skin_files = 0usize;
    let mut script_files = 0usize;
    let mut resource_files = 0usize;
    let mut config_files = 0usize;

    for (rel_path, (kind, abs_path)) in &collected {
        ensure!(
            output_canon.as_ref() != Some(abs_path),
            "bundle would overwrite input {rel_path}"
        );
        let size = fs::metadata(abs_path)?.len();
        let sha256 = "0".repeat(64);
        let byond_crc32 = matches!(kind, EntryKind::Icon | EntryKind::Sound).then(|| "0".repeat(8));

        match kind {
            EntryKind::Dme | EntryKind::Source => source_files += 1,
            EntryKind::Map => map_files += 1,
            EntryKind::Skin => skin_files += 1,
            EntryKind::Script => script_files += 1,
            EntryKind::Icon | EntryKind::Sound | EntryKind::Font | EntryKind::Asset => {
                resource_files += 1
            }
            EntryKind::Config | EntryKind::I18n => config_files += 1,
        }

        entries.push(BundleEntry {
            path: rel_path.clone(),
            kind: *kind,
            size,
            offset: raw_offset,
            sha256,
            byond_crc32,
        });
        raw_offset = raw_offset
            .checked_add(size)
            .context("bundle size overflow")?;
    }
    let root_sha256 = "0".repeat(64);

    let mut define_strings: Vec<String> = effective_defines
        .into_iter()
        .map(|(k, v)| if v.is_empty() { k } else { format!("{k}={v}") })
        .collect();
    define_strings.sort();

    let stats = BundleStats {
        source_files,
        map_files,
        skin_files,
        script_files,
        resource_files,
        config_files,
        total_files: entries.len(),
        total_uncompressed_bytes: raw_offset,
        types: types_count,
        procs: procs_count,
        vars: vars_count,
        macros: macro_count,
    };

    let mut manifest = BundleManifest {
        format_version: FORMAT_VERSION,
        tool_version: env!("CARGO_PKG_VERSION").to_owned(),
        world_name,
        entry_dme: entry_dme_rel,
        defines: define_strings,
        compiler_schema: dm::COMPILER_SCHEMA.to_owned(),
        stats,
        root_sha256,
        entries,
    };

    validate_entries(&manifest)?;
    let mut manifest_bytes = serde_json::to_vec(&manifest)?;
    ensure!(
        manifest_bytes.len() <= MAX_MANIFEST_BYTES,
        "manifest JSON exceeds size limit"
    );
    if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let (pending, file) = PendingFile::create(out_path)?;
    let mut writer = BufWriter::with_capacity(IO_SIZE, file);
    let payload_start = (HEADER_SIZE + manifest_bytes.len()) as u64;
    writer.seek(SeekFrom::Start(payload_start))?;
    write_payload(
        &mut writer,
        &mut manifest.entries,
        collected.into_values().map(|(_, path)| path),
        options.compression_level,
    )?;
    let package_bytes = writer.stream_position()?;
    let compressed_payload_bytes = package_bytes - payload_start;

    manifest.root_sha256 = compute_root_sha256(&manifest.entries);
    manifest_bytes.clear();
    serde_json::to_writer(&mut manifest_bytes, &manifest)?;
    ensure!(
        (HEADER_SIZE + manifest_bytes.len()) as u64 == payload_start,
        "manifest length changed"
    );
    let manifest_sha256 = Sha256::digest(&manifest_bytes);
    writer.rewind()?;
    writer.write_all(MAGIC)?;
    writer.write_all(&FORMAT_VERSION.to_le_bytes())?;
    writer.write_all(&CODEC_GZIP.to_le_bytes())?;
    writer.write_all(&0u32.to_le_bytes())?;
    writer.write_all(&manifest_sha256)?;
    writer.write_all(&(manifest_bytes.len() as u32).to_le_bytes())?;
    writer.write_all(&manifest_bytes)?;
    writer.flush()?;
    drop(writer);
    pending.publish(out_path)?;

    let compression_ratio = if raw_offset > 0 {
        compressed_payload_bytes as f64 / raw_offset as f64
    } else {
        1.0
    };

    Ok(BuildReport {
        output_path: out_path.display().to_string(),
        package_bytes,
        manifest_bytes: manifest_bytes.len(),
        compressed_payload_bytes,
        compression_ratio,
        elapsed_ms: start.elapsed().as_secs_f64() * 1000.0,
        manifest,
    })
}

// One ordered compression worker overlaps SHA/CRC and reads with deflate.
// Recycle two chunks, packing small files together to amortize handoffs.
fn write_payload(
    writer: &mut BufWriter<File>,
    entries: &mut [BundleEntry],
    paths: impl Iterator<Item = PathBuf>,
    level: u32,
) -> Result<()> {
    use std::sync::mpsc::sync_channel;
    let (ready, chunks) = sync_channel::<(Vec<u8>, usize)>(2);
    let (recycle, free) = sync_channel(2);
    for _ in 0..2 {
        recycle.send(vec![0; IO_SIZE])?;
    }
    std::thread::scope(|scope| {
        let compressor = scope.spawn(move || -> io::Result<()> {
            let mut gz = GzBuilder::new()
                .mtime(0)
                .operating_system(3)
                .write(writer, Compression::new(level.min(9)));
            for (buf, n) in chunks {
                gz.write_all(&buf[..n])?;
                let _ = recycle.send(buf);
            }
            gz.finish()?;
            Ok(())
        });
        let produce = (move || -> Result<()> {
            let mut buf = free.recv()?;
            let mut used = 0;
            for (entry, path) in entries.iter_mut().zip(paths) {
                let mut file =
                    File::open(&path).with_context(|| format!("opening {}", path.display()))?;
                let mut sha = Sha256::new();
                let mut crc = u32::MAX;
                let mut remaining = entry.size;
                while remaining > 0 {
                    let n = remaining.min((IO_SIZE - used) as u64) as usize;
                    let chunk = &mut buf[used..used + n];
                    file.read_exact(chunk)
                        .with_context(|| format!("reading {}", path.display()))?;
                    sha.update(&*chunk);
                    if entry.byond_crc32.is_some() {
                        crc = update_crc(crc, chunk);
                    }
                    remaining -= n as u64;
                    used += n;
                    if used == IO_SIZE {
                        ready.send((buf, used))?;
                        buf = free.recv()?;
                        used = 0;
                    }
                }
                ensure!(
                    file.metadata()?.len() == entry.size,
                    "input size changed: {}",
                    entry.path
                );
                entry.sha256 = hex_lower(&sha.finalize());
                if entry.byond_crc32.is_some() {
                    entry.byond_crc32 = Some(format!("{crc:08x}"));
                }
            }
            if used != 0 {
                ready.send((buf, used))?;
            }
            Ok(())
        })();
        compressor
            .join()
            .map_err(|_| anyhow::anyhow!("compression worker panicked"))??;
        produce
    })
}

fn validate_entries(manifest: &BundleManifest) -> Result<()> {
    let mut seen = HashSet::with_capacity(manifest.entries.len());
    let mut offset = 0u64;
    let mut found_dme = false;
    for entry in &manifest.entries {
        validate_path(&entry.path)?;
        ensure!(
            seen.insert(entry.path.to_lowercase()),
            "duplicate or case-colliding entry: {}",
            entry.path
        );
        ensure!(
            entry.sha256.len() == 64 && entry.sha256.bytes().all(|c| c.is_ascii_hexdigit()),
            "invalid SHA-256 for {}",
            entry.path
        );
        ensure!(
            entry.offset == offset,
            "entry {} offset mismatch",
            entry.path
        );
        offset = offset
            .checked_add(entry.size)
            .context("bundle size overflow")?;
        found_dme |= entry.kind == EntryKind::Dme && entry.path == manifest.entry_dme;
    }
    for path in &seen {
        for (i, _) in path.match_indices('/') {
            ensure!(
                !seen.contains(&path[..i]),
                "archive file conflicts with directory: {path}"
            );
        }
    }
    ensure!(found_dme, "invalid entry DME");
    ensure!(
        manifest.stats.total_files == seen.len()
            && manifest.stats.total_uncompressed_bytes == offset,
        "invalid bundle totals"
    );
    Ok(())
}

struct ParsedHeader {
    format_version: u16,
    codec: u16,
    manifest_len: usize,
    manifest_sha256: [u8; 32],
    manifest: BundleManifest,
}

fn read_and_validate_header<R: Read>(reader: &mut R, package_bytes: u64) -> Result<ParsedHeader> {
    ensure!(
        package_bytes >= HEADER_SIZE as u64,
        "file is smaller than .dmrunpkg header ({package_bytes} < {HEADER_SIZE} bytes)"
    );
    let mut header = [0u8; HEADER_SIZE];
    reader
        .read_exact(&mut header)
        .context("failed to read .dmrunpkg header")?;
    ensure!(&header[0..8] == MAGIC, "invalid .dmrunpkg magic bytes");

    let format_version = u16::from_le_bytes([header[8], header[9]]);
    ensure!(
        format_version == FORMAT_VERSION,
        "unsupported .dmrunpkg format version {format_version} (expected {FORMAT_VERSION})"
    );
    let codec = u16::from_le_bytes([header[10], header[11]]);
    ensure!(
        codec == CODEC_GZIP,
        "unsupported .dmrunpkg compression codec {codec}"
    );
    let flags = u32::from_le_bytes(header[12..16].try_into().unwrap());
    ensure!(flags == 0, "unsupported .dmrunpkg header flags: {flags:#x}");

    let mut manifest_sha256 = [0u8; 32];
    manifest_sha256.copy_from_slice(&header[16..48]);
    let manifest_len = u32::from_le_bytes(header[48..52].try_into().unwrap()) as usize;
    ensure!(
        manifest_len > 0 && manifest_len <= MAX_MANIFEST_BYTES,
        "invalid manifest length: {manifest_len}"
    );
    ensure!(
        HEADER_SIZE as u64 + manifest_len as u64 <= package_bytes,
        "truncated .dmrunpkg manifest"
    );

    let mut manifest_bytes = vec![0u8; manifest_len];
    reader
        .read_exact(&mut manifest_bytes)
        .context("failed to read .dmrunpkg manifest JSON")?;
    let actual_manifest_sha: [u8; 32] = Sha256::digest(&manifest_bytes).into();
    ensure!(
        actual_manifest_sha == manifest_sha256,
        "manifest SHA-256 mismatch (header={}, actual={})",
        hex_lower(&manifest_sha256),
        hex_lower(&actual_manifest_sha)
    );

    let manifest: BundleManifest =
        serde_json::from_slice(&manifest_bytes).context("corrupt manifest.json")?;
    ensure!(
        manifest.format_version == format_version,
        "manifest format_version ({}) disagrees with header ({format_version})",
        manifest.format_version
    );

    validate_entries(&manifest)?;
    let expected_root = compute_root_sha256(&manifest.entries);
    ensure!(
        manifest.root_sha256 == expected_root,
        "root SHA-256 mismatch (manifest={}, computed={expected_root})",
        manifest.root_sha256
    );

    Ok(ParsedHeader {
        format_version,
        codec,
        manifest_len,
        manifest_sha256,
        manifest,
    })
}

/// Inspect a `.dmrunpkg` header & manifest in O(1) without decompressing assets.
pub fn inspect_bundle(pkg_path: &Path) -> Result<InspectReport> {
    let file = File::open(pkg_path)
        .with_context(|| format!("failed to open bundle {}", pkg_path.display()))?;
    let package_bytes = file.metadata()?.len();
    let mut reader = BufReader::with_capacity(IO_SIZE, file);
    let parsed = read_and_validate_header(&mut reader, package_bytes)?;
    let compressed_payload_bytes = package_bytes - HEADER_SIZE as u64 - parsed.manifest_len as u64;
    let raw = parsed.manifest.stats.total_uncompressed_bytes;
    let compression_ratio = if raw > 0 {
        compressed_payload_bytes as f64 / raw as f64
    } else {
        1.0
    };

    Ok(InspectReport {
        package_path: pkg_path.display().to_string(),
        package_bytes,
        format_version: parsed.format_version,
        codec: parsed.codec,
        manifest_bytes: parsed.manifest_len,
        manifest_sha256: hex_lower(&parsed.manifest_sha256),
        compressed_payload_bytes,
        compression_ratio,
        manifest: parsed.manifest,
    })
}

/// Fully verify header, manifest hash, root hash, gzip stream integrity, and
/// every single entry's SHA-256 checksum.
pub fn verify_bundle(pkg_path: &Path) -> Result<VerifyReport> {
    let start = Instant::now();
    let file = File::open(pkg_path)
        .with_context(|| format!("failed to open bundle {}", pkg_path.display()))?;
    let package_bytes = file.metadata()?.len();
    let mut reader = BufReader::with_capacity(IO_SIZE, file);
    let parsed = read_and_validate_header(&mut reader, package_bytes)?;
    let manifest_sha256 = hex_lower(&parsed.manifest_sha256);

    let (verified_entries, verified_bytes) = stream_verify_entries(reader, &parsed.manifest, None)?;

    Ok(VerifyReport {
        package_path: pkg_path.display().to_string(),
        verified_entries,
        verified_bytes,
        root_sha256: parsed.manifest.root_sha256,
        manifest_sha256,
        elapsed_ms: start.elapsed().as_secs_f64() * 1000.0,
    })
}

/// Verify and unpack a `.dmrunpkg` bundle into a runnable self-contained directory.
pub fn unpack_bundle(pkg_path: &Path, out_dir: &Path) -> Result<UnpackReport> {
    let start = Instant::now();
    let file = File::open(pkg_path)
        .with_context(|| format!("failed to open bundle {}", pkg_path.display()))?;
    let package_bytes = file.metadata()?.len();
    let mut reader = BufReader::with_capacity(IO_SIZE, file);
    let parsed = read_and_validate_header(&mut reader, package_bytes)?;

    fs::create_dir_all(out_dir)
        .with_context(|| format!("failed to create output directory {}", out_dir.display()))?;

    let (extracted_files, extracted_bytes) =
        stream_verify_entries(reader, &parsed.manifest, Some(out_dir))?;

    Ok(UnpackReport {
        package_path: pkg_path.display().to_string(),
        output_dir: out_dir.display().to_string(),
        entry_dme: parsed.manifest.entry_dme,
        extracted_files,
        extracted_bytes,
        root_sha256: parsed.manifest.root_sha256,
        elapsed_ms: start.elapsed().as_secs_f64() * 1000.0,
    })
}

fn stream_verify_entries(
    mut reader: BufReader<File>,
    manifest: &BundleManifest,
    extract_dir: Option<&Path>,
) -> Result<(usize, u64)> {
    let mut gz = GzDecoder::new(&mut reader);
    let mut expected_offset = 0u64;
    let mut buf = vec![0u8; IO_SIZE];

    for entry in &manifest.entries {
        let mut out_file = if let Some(dir) = extract_dir {
            let dest = extraction_path(dir, &entry.path)?;
            let (pending, file) = PendingFile::create(&dest)?;
            Some((dest, pending, file))
        } else {
            None
        };

        let mut remaining = entry.size;
        let mut hasher = Sha256::new();
        while remaining > 0 {
            let chunk = remaining.min(buf.len() as u64) as usize;
            gz.read_exact(&mut buf[..chunk]).with_context(|| {
                format!(
                    "corrupt or truncated gzip stream while reading {}",
                    entry.path
                )
            })?;
            hasher.update(&buf[..chunk]);
            if let Some((_, _, w)) = &mut out_file {
                w.write_all(&buf[..chunk])?;
            }
            remaining -= chunk as u64;
        }

        let actual_sha = hex_lower(&hasher.finalize());
        ensure!(
            actual_sha == entry.sha256,
            "SHA-256 mismatch for entry `{}` (expected={}, actual={actual_sha})",
            entry.path,
            entry.sha256
        );
        if let Some((dest, pending, file)) = out_file {
            drop(file);
            pending.publish(&dest)?;
        }
        expected_offset += entry.size;
    }

    // Consume gzip trailer (validates CRC32 & ISIZE) and reject any trailing bytes.
    let mut trailer_probe = [0u8; 1];
    let extra_uncompressed = gz
        .read(&mut trailer_probe)
        .context("gzip stream CRC/trailer verification failed")?;
    ensure!(
        extra_uncompressed == 0,
        "unexpected trailing uncompressed bytes in payload stream"
    );

    drop(gz);
    let mut trailing_raw = [0u8; 1];
    let extra_raw = reader.read(&mut trailing_raw)?;
    ensure!(
        extra_raw == 0,
        "unexpected trailing garbage bytes after gzip stream"
    );

    Ok((manifest.entries.len(), expected_offset))
}

pub fn compute_root_sha256(entries: &[BundleEntry]) -> String {
    let mut hasher = Sha256::new();
    for e in entries {
        hasher.update(e.path.as_bytes());
        hasher.update(b"\0");
        hasher.update(e.kind.as_str().as_bytes());
        hasher.update(b"\0");
        hasher.update(e.size.to_string().as_bytes());
        hasher.update(b"\0");
        hasher.update(e.sha256.as_bytes());
        hasher.update(b"\n");
    }
    hex_lower(&hasher.finalize())
}

pub fn parse_define_spec(spec: &str) -> (String, String) {
    match spec.split_once('=') {
        Some((k, v)) => (k.trim().to_owned(), v.to_owned()),
        None => (spec.trim().to_owned(), String::new()),
    }
}

fn relative_posix_path(env_dir: &Path, file: &Path) -> Result<String> {
    let rel = file.strip_prefix(env_dir).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "file {} escapes world root directory {}",
                file.display(),
                env_dir.display()
            ),
        )
    })?;
    // Strip the native root (including Windows verbatim/UNC prefix) before
    // normalizing separators. Never alias non-UTF8 or literal Unix backslashes.
    let name = rel.to_str().context("archive path must be UTF-8")?;
    #[cfg(unix)]
    ensure!(
        !name.contains('\\'),
        "literal backslash in Unix filename: {name}"
    );
    let posix = name.replace('\\', "/");
    validate_path(&posix)?;
    Ok(posix)
}

fn resolve_asset_file(env_dir: &Path, file_dirs: &[PathBuf], rel: &str) -> Result<Option<PathBuf>> {
    for dir in std::iter::once(env_dir).chain(file_dirs.iter().rev().map(PathBuf::as_path)) {
        let joined = dir.join(rel);
        let candidate = dm::fix_case(&joined);
        if candidate.is_file() {
            return Ok(Some(candidate.canonicalize()?));
        }
    }
    Ok(None)
}

fn classify_included_file(path: &Path) -> EntryKind {
    match path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("dme") => EntryKind::Dme,
        Some("dm") => EntryKind::Source,
        Some("dmm") => EntryKind::Map,
        Some("dmf") => EntryKind::Skin,
        Some("dms") => EntryKind::Script,
        _ => EntryKind::Asset,
    }
}

fn classify_resource_file(path: &Path) -> EntryKind {
    match path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("dmi" | "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "ico") => {
            EntryKind::Icon
        }
        Some(
            "ogg" | "wav" | "mp3" | "mid" | "midi" | "mod" | "xm" | "s3m" | "it" | "raw" | "flac",
        ) => EntryKind::Sound,
        Some("ttf" | "otf" | "woff" | "woff2") => EntryKind::Font,
        Some("dmm") => EntryKind::Map,
        Some("dmf") => EntryKind::Skin,
        Some("dms") => EntryKind::Script,
        _ => EntryKind::Asset,
    }
}
