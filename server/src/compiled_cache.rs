//! Persistent frontend images. Manifests describe the filesystem seen by the
//! preprocessor. Validate the small manifest before reading the object tree.
use std::io::{BufWriter, Read, Seek, Write};
use std::path::{Path, PathBuf};

use anyhow::{ensure, Context, Result};
use bincode::Options;
use dm::{dependencies::Dependencies, objtree::ObjectTree, preprocessor::{MacroHistory, Outputs}};
use rayon::prelude::*;
use sha2::{Digest, Sha256};

const MAGIC: &[u8; 8] = b"DMRUNC\0\x06";
const HASH_CHUNK: usize = 1024 * 1024;
const MAX_MANIFEST: usize = 64 << 20;
const MAX_TREE: usize = 512 << 20;

pub(crate) struct Cache {
    path: PathBuf,
    key: [u8; 32],
    with_history: bool,
}

pub(crate) struct Hit {
    pub dependencies:std::sync::Arc<Dependencies>,
    pub tree: ObjectTree,
    pub outputs: Outputs,
    pub resources: Vec<String>,
    pub history: Option<BootHistory>,
}

/// On a warm start keep the boot image open at the journal section. A new
/// compile can replace the cache path without changing this world's defines.
pub(crate) enum BootHistory {
    Ready(std::sync::Arc<MacroHistory>),
    Cached {
        file: std::fs::File,
        offset: u64,
        key: [u8; 32],
        changes: std::collections::HashMap<PathBuf, dm::dependencies::FileStamp>,
    },
}

impl BootHistory {
    pub fn get(&mut self) -> Result<std::sync::Arc<MacroHistory>> {
        if let Self::Cached { file, offset, key, changes } = self {
            let file_len = file.metadata()?.len();
            file.seek(std::io::SeekFrom::Start(*offset))?;
            let (bytes, _) = read_section(file, file_len, MAX_MANIFEST, key)?;
            let mut journal: MacroHistory = bincode::DefaultOptions::new().with_limit(MAX_MANIFEST as u64).deserialize(&bytes)?;
            journal.refresh_stamps(changes);
            *self = Self::Ready(std::sync::Arc::new(journal));
        }
        match self { Self::Ready(history) => Ok(history.clone()), Self::Cached { .. } => unreachable!() }
    }
}

pub(crate) fn enabled() -> bool {
    crate::settings::env_var_os("DMRUN_CACHE").as_deref() != Some(std::ffi::OsStr::new("0"))
        && !std::env::args().any(|arg| arg == "--no-cache")
}

pub(crate) fn directory(game: &Path) -> PathBuf {
    crate::settings::env_var_os("DMRUN_CACHE_DIR").map(PathBuf::from)
        .unwrap_or_else(|| game.join("data/dmrun-cache"))
}

impl Cache {
    pub fn new(dme: &Path, defines: &[(String, String)], allow_errors: bool, lenient: bool, with_history: bool) -> Option<Self> {
        if !enabled() { return None; }
        // Stable sort preserves the stack of repeated definitions (#undef).
        let mut defines = defines.to_vec();
        defines.sort_by(|a, b| a.0.cmp(&b.0));
        let canonical = dme.canonicalize().ok()?;
        // The supplied spelling is observable via __FILE__. Also distinguish
        // two symlink worlds with the same DME but different include roots.
        let parent = dme.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let game = parent.canonicalize().ok()?;
        let identity = (MAGIC, dm::COMPILER_SCHEMA, usize::BITS, std::env::consts::OS,
            canonical, &game, dme, defines, allow_errors, lenient, with_history);
        let key = Sha256::digest(bincode::serialize(&identity).ok()?);
        Some(Self { path: directory(&game).join(format!("{key:x}.dmrunc")), key: key.into(), with_history })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn read(&self, ctx: &dm::Context) -> Result<Hit> {
        // A held Studio launch can supply an image built at the same absolute
        // path, but in a private namespace. Never write the normal cache there
        // and never install diagnostics/tree state from a rejected image.
        #[cfg(target_os = "linux")]
        if std::env::var_os(dmrun_core::deployment::WORLD_LEASE).is_some() {
            if let Some(dir) = std::env::var_os(dmrun_core::deployment::PREPARED_CACHE) {
                let path = PathBuf::from(dir).join(self.path.file_name().context("missing image name")?);
                if path.is_absolute() && path != self.path && path.symlink_metadata().is_ok_and(|m| m.is_file()) {
                    match self.read_image(ctx, &path) {
                        Ok(hit) => {
                            eprintln!("[cache] prepared image accepted");
                            return Ok(hit);
                        }
                        Err(err) => eprintln!("[cache] prepared image rejected: {err:#}"),
                    }
                }
            }
        }
        self.read_image(ctx, &self.path)
    }

    fn read_image(&self, ctx: &dm::Context, path: &Path) -> Result<Hit> {
        let trace = crate::settings::env_var_os("DMRUN_STARTUP_PROFILE").is_some();
        let start = std::time::Instant::now();
        let mut file = std::fs::File::open(path)?;
        let file_len = file.metadata()?.len();
        ensure!(file_len >= 40, "truncated image");
        let mut prefix = [0; 40];
        file.read_exact(&mut prefix)?;
        ensure!(&prefix[..8] == MAGIC && prefix[8..] == self.key, "obsolete image");
        let (bytes, world_key) = read_section(&mut file, file_len, MAX_MANIFEST, &self.key)?;
        type Manifest = (Dependencies, Vec<PathBuf>, Vec<dm::DMError>, Outputs, Vec<String>);
        // The manifest's checksum is already verified. For larger manifests
        // decode it and verify the sources while reading the separately
        // bounded, checksummed tree. Neither path publishes anything here.
        let overlap = bytes.len() >= 8 * 1024 && rayon::current_num_threads() > 1;
        let validate = move || {
            let (deps, files, diagnostics, outputs, resources): Manifest =
                bincode::DefaultOptions::new().with_limit(MAX_MANIFEST as u64).deserialize(&bytes)?;
            drop(bytes);
            ensure!(files.len() < u16::MAX as usize, "invalid file registry");
            let changes = deps.validate_cache().map_err(|reason| anyhow::anyhow!("inputs changed: {reason}"))?;

            Ok::<_, anyhow::Error>((files, diagnostics, outputs, resources, changes, start.elapsed(),std::sync::Arc::new(deps)))
        };
        let mut image = || {
            let since = std::time::Instant::now();
            let (bytes, _) = read_section(&mut file, file_len, MAX_TREE, &world_key)?;
            Ok::<_, anyhow::Error>((bytes, since.elapsed()))
        };
        let ((files, diagnostics, outputs, resources, changes, validated,dependencies), (bytes, hash_time)) = if overlap {
            let (tree, manifest) = rayon::join(image, validate);
            (manifest?, tree?)
        } else {
            (validate()?, image()?)
        };
        let read = start.elapsed();
        // Compiled images are stored with unused doc/return_type/body_range metadata already stripped.
        let mut tree = ObjectTree::from_compiled_image(&bytes)?;
        // Release the serialized image buffer before validating history or
        // registering diagnostics so peak warm-boot RSS stays lower.
        drop(bytes);
        let history = if self.with_history {
            let offset = file.stream_position()?;
            // Validate the complete image on boot in streaming chunks (zero multi-MiB
            // throwaway allocation). Deserialize its macro definitions only on a reload.
            verify_section_streaming(&mut file, file_len, MAX_MANIFEST, &world_key)?;
            ensure!(file.stream_position()? == file_len, "trailing image data");
            Some(BootHistory::Cached { file, offset, key: world_key, changes })
        } else {
            ensure!(file.stream_position()? == file_len, "trailing image data");
            None
        };
        // Install registry entries only after the entire image was accepted.
        for path in files { ctx.register_file(&path); }
        for error in diagnostics { ctx.register_error(error); }
        register_prunable_tree(&mut tree);
        if trace {
            eprintln!("[cache-profile] manifest={validated:.2?} read_hash={hash_time:.2?} restore={:.2?} overlap={overlap} before_restore={read:.2?}",
                start.elapsed() - read);
        }
        Ok(Hit { dependencies,tree, outputs, resources, history })
    }

    pub fn write(&self, deps: &Dependencies, ctx: &dm::Context, tree: &ObjectTree,
                 outputs: &Outputs, resources: &[String], history: Option<&MacroHistory>) -> Result<Option<BootHistory>> {
        let trace = crate::settings::env_var_os("DMRUN_STARTUP_PROFILE").is_some();
        let t0 = std::time::Instant::now();
        let dir = self.path.parent().context("missing cache directory")?;
        std::fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        let mut files = Vec::new();
        ctx.clone_file_list().for_each(|p| files.push(p.to_owned()));
        let errors = ctx.errors();
        // I/O diagnostics may carry an OS error cause that cannot be serialized.
        ensure!(errors.iter().all(|e| std::error::Error::source(e).is_none()), "transient input error");
        let manifest = bincode::DefaultOptions::new().with_limit(MAX_MANIFEST as u64)
            .serialize(&(deps, files, &errors[..], outputs, resources))?;
        // The filename is a stable lookup slot. Bind the compiled image to
        // the full world key, including the observed dependency manifest.
        let world_key = checksum(&self.key, &manifest);
        let t_manifest = t0.elapsed();

        let parallel = rayon::current_num_threads() > 1;
        let encode_sections = || -> Result<((dm::body_store::CompiledImageParts, [u8; 32]), Option<(Vec<u8>, [u8; 32])>, std::time::Duration)> {
            let te0 = std::time::Instant::now();
            let tree_parts = tree.compiled_image_parts()?;
            ensure!(tree_parts.total_len() <= MAX_TREE, "compiled tree too large");
            let (tree_sum, hist) = if let Some(h) = history {
                if parallel {
                    let (sum, hist) = rayon::join(
                        || checksum_segments(&world_key, &tree_parts.segments()),
                        || -> Result<(Vec<u8>, [u8; 32])> {
                            let hbytes = bincode::DefaultOptions::new().with_limit(MAX_MANIFEST as u64).serialize(h)?;
                            let hsum = checksum(&world_key, &hbytes);
                            Ok((hbytes, hsum))
                        },
                    );
                    (sum, Some(hist?))
                } else {
                    let sum = checksum_segments(&world_key, &tree_parts.segments());
                    let hbytes = bincode::DefaultOptions::new().with_limit(MAX_MANIFEST as u64).serialize(h)?;
                    let hsum = checksum(&world_key, &hbytes);
                    (sum, Some((hbytes, hsum)))
                }
            } else {
                (checksum_segments(&world_key, &tree_parts.segments()), None)
            };
            Ok(((tree_parts, tree_sum), hist, te0.elapsed()))
        };
        let verify_deps = || {
            let tv0 = std::time::Instant::now();
            let reason = deps.first_changed_reason();
            (reason, tv0.elapsed())
        };
        let (encoded, (changed_reason, verify_dur)) = if parallel {
            rayon::join(encode_sections, verify_deps)
        } else {
            (encode_sections(), verify_deps())
        };
        if let Some(reason) = changed_reason {
            anyhow::bail!("inputs changed during compilation: {reason}");
        }
        let ((tree_parts, tree_sum), hist_section, encode_dur) = encoded?;
        let tw0 = std::time::Instant::now();
        let offset = {
            let mut out = BufWriter::with_capacity(256 * 1024, &mut tmp);
            out.write_all(MAGIC)?;
            out.write_all(&self.key)?;
            write_section_prehashed(&mut out, &manifest, &world_key)?;
            drop(manifest);
            write_section_parts_prehashed(&mut out, &tree_parts, &tree_sum)?;
            drop(tree_parts);
            out.flush()?;
            let offset = out.get_mut().stream_position()?;
            if let Some((hbytes, hsum)) = hist_section {
                write_section_prehashed(&mut out, &hbytes, &hsum)?;
            }
            out.flush()?;
            offset
        };
        let file = tmp.persist(&self.path)?;
        prune_stale_dmrunc(dir, &self.path, 2);
        if trace {
            eprintln!("[cache-write-profile] manifest={t_manifest:.2?} encode_hash={encode_dur:.2?} verify_deps={verify_dur:.2?} io={:.2?} total={:.2?}",
                tw0.elapsed(), t0.elapsed());
        }
        Ok(history.map(|_| BootHistory::Cached { file, offset, key: world_key, changes: Default::default() }))
    }
}

/// Keep only the newest `keep` `.dmrunc` files (always retaining `active_path`) so
/// repeated deploys and branch switches never accumulate hundreds of MiB of stale images.
fn prune_stale_dmrunc(dir: &Path, active_path: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut candidates: Vec<(std::time::SystemTime, PathBuf)> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p != active_path
                && p.extension().and_then(|s| s.to_str()) == Some("dmrunc")
                && p.is_file()
        })
        .filter_map(|p| {
            let mtime = std::fs::metadata(&p).ok()?.modified().ok()?;
            Some((mtime, p))
        })
        .collect();
    let keep_others = keep.saturating_sub(1);
    if candidates.len() <= keep_others {
        return;
    }
    candidates.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, stale) in candidates.into_iter().skip(keep_others) {
        let _ = std::fs::remove_file(stale);
    }
}

struct SendCodePtr(*mut Option<dm::ast::Block>);
// SAFETY: Registered `ProcValue` buffers belong to single-owner leaked world trees
// loaded via `compiled_cache` (never shared across concurrent VMs or hot-reload).
// Access is synchronized by removing each entry once from `PRUNABLE_PROCS`.
unsafe impl Send for SendCodePtr {}

static PRUNABLE_PROCS: std::sync::OnceLock<std::sync::Mutex<crate::fast::HashMap<usize, SendCodePtr>>> =
    std::sync::OnceLock::new();
static PRUNED_PROCS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static PRUNED_STMTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(test)]
thread_local! {
    static KEEP_AST_TEST_OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn with_ast_pruning_override<R>(keep_ast: bool, f: impl FnOnce() -> R) -> R {
    struct Reset(Option<bool>);
    impl Drop for Reset {
        fn drop(&mut self) {
            KEEP_AST_TEST_OVERRIDE.with(|c| c.set(self.0));
        }
    }
    let prev = KEEP_AST_TEST_OVERRIDE.with(|c| c.replace(Some(keep_ast)));
    let _reset = Reset(prev);
    f()
}

/// Whether post-compile AST body pruning is active for this process.
/// Disabled when `DMRUN_KEEP_AST=1`, `DMRUN_VM=off|0`, or `--watch`/`--hot-reload` is set.
pub(crate) fn ast_pruning_enabled() -> bool {
    #[cfg(test)]
    if let Some(keep) = KEEP_AST_TEST_OVERRIDE.with(|c| c.get()) {
        return !keep;
    }
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        let keep_ast = crate::settings::env_var_os("DMRUN_KEEP_AST")
            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        let vm_off = crate::settings::env_var_os("DMRUN_VM")
            .is_some_and(|v| v == "off" || v == "0");
        let hot_reload = std::env::args().any(|a| matches!(a.as_str(), "--watch" | "--hot-reload"));
        !crate::standby::enabled() && !keep_ast && !vm_off && !hot_reload
    })
}

pub(crate) fn register_prunable_tree(tree: &mut ObjectTree) {
    if !ast_pruning_enabled() {
        return;
    }
    use dm::ast::Statement;
    use dm::objtree::NodeIndex;
    let map = PRUNABLE_PROCS.get_or_init(|| std::sync::Mutex::new(crate::fast::HashMap::default()));
    let mut guard = map.lock().unwrap();
    for i in 0..tree.type_count() {
        let ty = &mut tree[NodeIndex::new(i)];
        for proc in ty.procs.values_mut() {
            for pv in &mut proc.value {
                let has_non_setting = pv
                    .code
                    .as_ref()
                    .is_some_and(|blk| blk.iter().any(|s| !matches!(s.elem, Statement::Setting { .. })));
                if has_non_setting {
                    let key = pv as *const dm::objtree::ProcValue as usize;
                    guard.insert(key, SendCodePtr(&mut pv.code as *mut Option<dm::ast::Block>));
                }
            }
        }
    }
}

fn count_block_stmts(block: &[dm::ast::Spanned<dm::ast::Statement>]) -> usize {
    use dm::ast::Statement;
    let mut count = 0usize;
    for sp in block {
        count += 1;
        match &sp.elem {
            Statement::While { block, .. }
            | Statement::DoWhile { block, .. }
            | Statement::ForInfinite { block }
            | Statement::Spawn { block, .. }
            | Statement::Label { block, .. }
            | Statement::Block(block) => count += count_block_stmts(block),
            Statement::ForLoop { init, inc, block, .. } => {
                if let Some(Statement::Block(b)) = init.as_deref() {
                    count += count_block_stmts(b);
                }
                if let Some(Statement::Block(b)) = inc.as_deref() {
                    count += count_block_stmts(b);
                }
                count += count_block_stmts(block);
            }
            Statement::ForList(fl) => count += count_block_stmts(&fl.block),
            Statement::ForKeyValue(kv) => count += count_block_stmts(&kv.block),
            Statement::ForRange(fr) => count += count_block_stmts(&fr.block),
            Statement::If { arms, else_arm } => {
                for (_, b) in arms.iter() {
                    count += count_block_stmts(b);
                }
                if let Some(b) = else_arm {
                    count += count_block_stmts(b);
                }
            }
            Statement::Switch { cases, default, .. } => {
                for (_, b) in cases.iter() {
                    count += count_block_stmts(b);
                }
                if let Some(b) = default {
                    count += count_block_stmts(b);
                }
            }
            Statement::TryCatch { try_block, catch_block, .. } => {
                count += count_block_stmts(try_block) + count_block_stmts(catch_block);
            }
            _ => {}
        }
    }
    count
}

/// Drop executable AST statement bodies (and their hydrated `BodyExpr` expression arenas)
/// for a compiled `ProcValue`, retaining only `Statement::Setting` metadata (`waitfor`,
/// verb `name`/`category`/`desc`/`hidden`/`src`) and preserving `pv.code.is_some() == true`.
pub(crate) fn prune_proc_body(pv: &dm::objtree::ProcValue) -> (bool, usize) {
    if !ast_pruning_enabled() {
        return (false, 0);
    }
    let Some(map) = PRUNABLE_PROCS.get() else {
        return (false, 0);
    };
    let key = pv as *const dm::objtree::ProcValue as usize;
    let Some(SendCodePtr(code_ptr)) = map.lock().unwrap().remove(&key) else {
        return (false, 0);
    };
    // SAFETY: `code_ptr` was captured from `&mut pv.code` inside a uniquely owned
    // heap `Vec<ProcValue>` buffer that never reallocates or moves after load.
    // The entry was atomically removed above so it can never be pruned twice,
    // and callers ensure `CProc` retains zero AST references into `pv.code`.
    unsafe {
        let slot = &mut *code_ptr;
        let Some(block) = slot.take() else {
            return (false, 0);
        };
        let total_stmts = count_block_stmts(&block);
        let mut settings = Vec::new();
        for stmt in block.into_vec() {
            if matches!(stmt.elem, dm::ast::Statement::Setting { .. }) {
                settings.push(stmt);
            }
        }
        let dropped = total_stmts.saturating_sub(settings.len());
        *slot = Some(settings.into_boxed_slice());
        PRUNED_PROCS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        PRUNED_STMTS.fetch_add(dropped, std::sync::atomic::Ordering::Relaxed);
        (true, dropped)
    }
}

pub(crate) fn pruning_stats() -> (usize, usize) {
    (
        PRUNED_PROCS.load(std::sync::atomic::Ordering::Relaxed),
        PRUNED_STMTS.load(std::sync::atomic::Ordering::Relaxed),
    )
}

pub(crate) fn strip_unused_tree_metadata(tree: &mut ObjectTree) {
    tree.strip_unused_metadata();
    register_prunable_tree(tree);
}

fn merkle_root(key: &[u8; 32], total_len: u64, leaves: &[[u8; 32]]) -> [u8; 32] {
    let mut root = Sha256::new_with_prefix(key);
    root.update(total_len.to_le_bytes());
    for leaf in leaves {
        root.update(leaf);
    }
    root.finalize().into()
}

/// Parallel 1 MiB chunked Merkle SHA-256 over a contiguous byte slice.
fn checksum(key: &[u8; 32], bytes: &[u8]) -> [u8; 32] {
    if bytes.is_empty() {
        return merkle_root(key, 0, &[]);
    }
    let leaves: Vec<[u8; 32]> = if bytes.len() <= HASH_CHUNK || rayon::current_num_threads() <= 1 {
        bytes.chunks(HASH_CHUNK).map(|c| Sha256::digest(c).into()).collect()
    } else {
        bytes.par_chunks(HASH_CHUNK).map(|c| Sha256::digest(c).into()).collect()
    };
    merkle_root(key, bytes.len() as u64, &leaves)
}

/// Parallel 1 MiB chunked Merkle SHA-256 over a segmented logical byte stream,
/// producing the exact same digest as `checksum` on the concatenated bytes
/// without allocating a second contiguous buffer.
fn checksum_segments(key: &[u8; 32], segments: &[&[u8]]) -> [u8; 32] {
    let mut ends = Vec::with_capacity(segments.len());
    let mut total = 0usize;
    for seg in segments {
        total += seg.len();
        ends.push(total);
    }
    if total == 0 {
        return merkle_root(key, 0, &[]);
    }
    let num_blocks = total.div_ceil(HASH_CHUNK);
    let hash_block = |block_idx: usize| -> [u8; 32] {
        let block_start = block_idx * HASH_CHUNK;
        let block_end = (block_start + HASH_CHUNK).min(total);
        let mut h = Sha256::new();
        let mut pos = block_start;
        let mut seg_idx = ends.partition_point(|&e| e <= block_start);
        while pos < block_end {
            let seg_end = ends[seg_idx];
            let seg = segments[seg_idx];
            let seg_start = seg_end - seg.len();
            let lo = pos - seg_start;
            let hi = block_end.min(seg_end) - seg_start;
            h.update(&seg[lo..hi]);
            pos += hi - lo;
            seg_idx += 1;
        }
        h.finalize().into()
    };
    let leaves: Vec<[u8; 32]> = if num_blocks <= 1 || rayon::current_num_threads() <= 1 {
        (0..num_blocks).map(hash_block).collect()
    } else {
        (0..num_blocks).into_par_iter().map(hash_block).collect()
    };
    merkle_root(key, total as u64, &leaves)
}

fn write_section_prehashed(out: &mut impl Write, bytes: &[u8], sum: &[u8; 32]) -> Result<()> {
    out.write_all(&(bytes.len() as u64).to_le_bytes())?;
    out.write_all(sum)?;
    out.write_all(bytes)?;
    Ok(())
}

fn write_section_parts_prehashed(
    out: &mut impl Write,
    parts: &dm::body_store::CompiledImageParts,
    sum: &[u8; 32],
) -> Result<()> {
    out.write_all(&(parts.total_len() as u64).to_le_bytes())?;
    out.write_all(sum)?;
    parts.write_to(out)?;
    Ok(())
}

fn read_section_header(input: &mut std::fs::File, file_len: u64, limit: usize) -> Result<(usize, [u8; 32])> {
    let mut header = [0u8; 40];
    input.read_exact(&mut header)?;
    let len = usize::try_from(u64::from_le_bytes(header[..8].try_into().unwrap()))?;
    ensure!(len <= limit, "oversized image section");
    let expected: [u8; 32] = header[8..40].try_into().unwrap();
    ensure!(file_len.saturating_sub(input.stream_position()?) >= len as u64, "truncated image");
    Ok((len, expected))
}

fn read_section(input: &mut std::fs::File, file_len: u64, limit: usize, key: &[u8; 32]) -> Result<(Vec<u8>, [u8; 32])> {
    let (len, expected) = read_section_header(input, file_len, limit)?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(len)?;
    bytes.resize(len, 0);
    input.read_exact(&mut bytes)?;
    ensure!(checksum(key, &bytes) == expected, "damaged image section");
    Ok((bytes, expected))
}

fn verify_section_streaming(input: &mut std::fs::File, file_len: u64, limit: usize, key: &[u8; 32]) -> Result<[u8; 32]> {
    let (total_len, expected) = read_section_header(input, file_len, limit)?;
    let mut remaining = total_len;
    let mut leaves = Vec::with_capacity(total_len.div_ceil(HASH_CHUNK));
    let batch_chunks = rayon::current_num_threads().clamp(1, 16);
    let mut batch = Vec::new();
    while remaining > 0 {
        let want = remaining.min(batch_chunks * HASH_CHUNK);
        batch.resize(want, 0);
        input.read_exact(&mut batch)?;
        remaining -= want;
        if want <= HASH_CHUNK || batch_chunks == 1 {
            for chunk in batch.chunks(HASH_CHUNK) {
                leaves.push(Sha256::digest(chunk).into());
            }
        } else {
            leaves.par_extend(batch.par_chunks(HASH_CHUNK).map(|c| -> [u8; 32] { Sha256::digest(c).into() }));
        }
    }
    let actual = merkle_root(key, total_len as u64, &leaves);
    ensure!(actual == expected, "damaged image section");
    Ok(expected)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlays_and_edits_during_compilation_are_not_publishable() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("game.dme");
        let inc = dir.path().join("body.dm");
        std::fs::write(&dme, "#include \"body.dm\"\n").unwrap();
        std::fs::write(&inc, "/world/name = \"old\"\n").unwrap();
        let ctx = dm::Context::default();
        let observe = |overlays| {
            let mut pp = dm::preprocessor::Preprocessor::with_overlays(
                &ctx, dme.clone(), true, overlays,
            ).unwrap();
            pp.by_ref().for_each(drop);
            pp.take_dependencies().unwrap()
        };
        for path in [&dme, &inc] {
            let observed = observe([(path.clone(), std::fs::read(path).unwrap())].into());
            assert!(!observed.current());
            assert!(observed.validate_cache().is_err());
        }
        let deps = observe(Default::default());
        assert!(deps.current());
        let stamp = inc.metadata().unwrap().modified().unwrap();
        std::fs::write(&inc, "/world/name = \"new\"\n").unwrap();
        std::fs::File::options().write(true).open(&inc).unwrap().set_modified(stamp).unwrap();
        assert!(!deps.current());
        assert!(deps.validate_cache().unwrap_err().contains("source content changed"));
    }

    #[test]
    fn cache_round_trips_diagnostics_with_and_without_warning_name_and_reports_changed_file() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("game");
        let cache_dir = dir.path().join("cache");
        std::fs::create_dir_all(&game).unwrap();
        let dme = game.join("world.dme");
        let inc = game.join("body.dm");
        std::fs::write(&dme, "#include \"body.dm\"\n").unwrap();
        std::fs::write(&inc, "/world/New()\n    world.log << 1\n").unwrap();

        let mut ctx = dm::Context::default();
        ctx.set_print_severity(None);
        let mut pp = dm::preprocessor::Preprocessor::with_dependencies(&ctx, dme.clone(), true).unwrap();
        pp.record_history();
        let tokens: Vec<_> = pp.by_ref().collect();
        let deps = pp.take_dependencies().unwrap();
        let journal = pp.take_history();
        let outputs = pp.take_outputs();
        let indents = dm::indents::IndentProcessor::new(&ctx, tokens);
        let mut parser = dm::parser::Parser::new(&ctx, indents);
        parser.enable_procs();
        let (fatal, mut tree) = parser.parse_object_tree_2();
        assert!(!fatal);
        tree.compact_runtime_initializers();
        strip_unused_tree_metadata(&mut tree);

        // Register diagnostics exercising both `warning_name: None` (previously broke bincode!)
        // and `warning_name: Some(...)`, plus notes.
        let file_id = ctx.register_file(&inc);
        let loc = dm::Location { file: file_id, line: 1, column: 1 };
        dm::DMError::new(loc, "plain warning without name")
            .set_severity(dm::Severity::Warning)
            .with_note(loc, "extra context note")
            .register(&ctx);
        dm::DMError::new(loc, "named warning")
            .set_severity(dm::Severity::Warning)
            .with_warning_name("unused_var")
            .register(&ctx);

        let key = [0x42u8; 32];
        let cache = Cache {
            path: cache_dir.join("test.dmrunc"),
            key,
            with_history: true,
        };
        cache
            .write(&deps, &ctx, &tree, &outputs, &[], journal.as_ref())
            .expect("cache write with diagnostics should succeed");

        let mut read_ctx = dm::Context::default();
        read_ctx.set_print_severity(None);
        let hit = cache
            .read(&read_ctx)
            .expect("cache read with DMError(warning_name=None/Some) must succeed");
        assert!(hit.history.is_some());
        assert_eq!(read_ctx.errors().len(), 2);
        assert_eq!(read_ctx.errors()[0].warning_name(), None);
        assert_eq!(read_ctx.errors()[0].notes().len(), 1);
        assert_eq!(read_ctx.errors()[1].warning_name(), Some("unused_var"));

        // Even a complete, checksummed image with the old schema marker is stale.
        let mut bytes = std::fs::read(&cache.path).unwrap();
        bytes[7] = 4;
        std::fs::write(&cache.path, &bytes).unwrap();
        let err = cache.read(&dm::Context::default()).err().unwrap();
        assert!(err.to_string().contains("obsolete image"));
        bytes[7] = MAGIC[7];
        std::fs::write(&cache.path, bytes).unwrap();

        // Modifying an included file must report its exact path in the miss error.
        std::fs::write(&inc, "/world/New()\n    world.log << 2\n").unwrap();
        let err = cache
            .read(&dm::Context::default())
            .err()
            .expect("modified input must miss cache");
        let msg = format!("{err:#}");
        assert!(msg.contains("inputs changed:"), "unexpected miss error: {msg}");
        assert!(msg.contains("body.dm"), "miss error should name changed file: {msg}");
    }

    #[test]
    fn merkle_checksum_matches_across_chunk_boundaries_and_segments() {
        let key = [0xA5u8; 32];
        let dir = tempfile::tempdir().unwrap();
        let sizes = [
            0usize,
            1,
            17,
            HASH_CHUNK - 1,
            HASH_CHUNK,
            HASH_CHUNK + 1,
            2 * HASH_CHUNK + 12_345,
        ];
        for size in sizes {
            let data: Vec<u8> = (0..size).map(|i| ((i * 31 + 7) & 0xff) as u8).collect();
            let direct = checksum(&key, &data);

            // Split into arbitrary misaligned segments that cross 1 MiB boundaries.
            let mut segs: Vec<&[u8]> = Vec::new();
            let mut pos = 0;
            let mut step = 13usize;
            while pos < data.len() {
                let end = (pos + step).min(data.len());
                segs.push(&data[pos..end]);
                pos = end;
                step = (step * 7 + 97) % (HASH_CHUNK / 3 + 17) + 1;
            }
            let segmented = checksum_segments(&key, &segs);
            assert_eq!(direct, segmented, "segment mismatch for size={size}");

            // Round-trip through write_section_prehashed + verify_section_streaming.
            let path = dir.path().join(format!("sec_{size}.bin"));
            {
                let mut f = std::fs::File::create(&path).unwrap();
                write_section_prehashed(&mut f, &data, &direct).unwrap();
            }
            let mut f = std::fs::File::open(&path).unwrap();
            let file_len = f.metadata().unwrap().len();
            let verified = verify_section_streaming(&mut f, file_len, size + 64, &key).unwrap();
            assert_eq!(verified, direct, "streaming mismatch for size={size}");

            // Single-byte corruption must fail streaming verification.
            if size > 0 {
                let mut raw = std::fs::read(&path).unwrap();
                let mid = 40 + size / 2;
                raw[mid] ^= 0x01;
                std::fs::write(&path, &raw).unwrap();
                let mut f = std::fs::File::open(&path).unwrap();
                let file_len = f.metadata().unwrap().len();
                assert!(verify_section_streaming(&mut f, file_len, size + 64, &key).is_err());
            }
        }
    }
}
