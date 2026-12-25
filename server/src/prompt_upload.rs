//! One-time authenticated file upload store for `input(...) as file | sound | icon`.
//!
//! Each file/sound/icon prompt registers a cryptographically random 32-byte hex
//! token bound to its `prompt_id`. The client uploads raw file bytes to
//! `POST /api/prompt-upload?id=<id>&token=<token>&name=<filename>`, which validates
//! the token in constant time and writes the sanitized file under
//! `<rsc_root>/tmp/dmrun-prompt/<run_id>/<prompt_id>-<short_tok>/<sanitized_name>`.
//! The WS `prompt_reply` then presents that same token to claim the uploaded
//! relative path — raw user-supplied file paths are never accepted.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime};
use subtle::ConstantTimeEq;

/// Relative path prefix under `rsc_root` for uploaded prompt files.
/// `top == "tmp"` is excluded from CDN redirects and served directly by `/rsc/`
/// for allowed media extensions.
pub(crate) const PROMPT_UPLOAD_PREFIX: &str = "tmp/dmrun-prompt/";
pub(crate) const DEFAULT_MAX_BYTES: usize = 16 * 1024 * 1024;
pub(crate) const MIN_MAX_BYTES: usize = 64 * 1024;
pub(crate) const MAX_MAX_BYTES: usize = 64 * 1024 * 1024;
const STALE_RUN_MAX_AGE: Duration = Duration::from_secs(6 * 3600);
const MAX_STEM_CHARS: usize = 80;
const MAX_EXT_CHARS: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UploadMeta {
    pub name: String,
    pub size: usize,
}

#[derive(Debug)]
pub(crate) enum UploadError {
    Unauthorized,
    Conflict,
    Empty,
    TooLarge(usize),
    Io(io::Error),
}

enum SlotState {
    Pending,
    Uploading,
    Uploaded {
        rel_path: String,
        disk_path: PathBuf,
    },
    Consumed,
}

struct UploadSlot {
    token: String,
    kind: String,
    max_bytes: usize,
    state: SlotState,
    #[allow(dead_code)]
    created_at: Instant,
}

struct UploadStore {
    run_id: String,
    slots: HashMap<u64, Vec<UploadSlot>>,
    cleaned_roots: HashSet<PathBuf>,
}

impl UploadStore {
    fn new() -> Self {
        let bytes: [u8; 8] = rand::random();
        let run_id = format!("{}-{}", std::process::id(), hex_encode(&bytes));
        Self {
            run_id,
            slots: HashMap::new(),
            cleaned_roots: HashSet::new(),
        }
    }
}

static STORE: LazyLock<Mutex<UploadStore>> = LazyLock::new(|| Mutex::new(UploadStore::new()));

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Constant-time string comparison for upload tokens.
pub(crate) fn tokens_eq(expected: &str, candidate: &str) -> bool {
    !expected.is_empty() && bool::from(expected.as_bytes().ct_eq(candidate.as_bytes()))
}

pub(crate) fn parse_max_bytes(raw: Option<&str>) -> usize {
    raw.and_then(|s| s.trim().parse::<usize>().ok())
        .map(|n| n.clamp(MIN_MAX_BYTES, MAX_MAX_BYTES))
        .unwrap_or(DEFAULT_MAX_BYTES)
}

pub(crate) fn configured_max_bytes() -> usize {
    let raw = std::env::var("DMRUN_PROMPT_UPLOAD_MAX_BYTES").ok();
    parse_max_bytes(raw.as_deref())
}

fn fallback_filename(kind: &str) -> &'static str {
    match kind {
        "sound" => "upload.ogg",
        "icon" => "upload.dmi",
        _ => "upload.bin",
    }
}

/// Sanitize an untrusted client filename into a safe single path segment.
pub(crate) fn sanitize_filename(raw: &str, kind: &str) -> String {
    let basename = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let mut cleaned = String::with_capacity(basename.len());
    for ch in basename.chars() {
        if ch.is_control()
            || matches!(
                ch,
                '\0' | ':' | '?' | '#' | '"' | '<' | '>' | '|' | '*' | '/' | '\\'
            )
        {
            continue;
        }
        cleaned.push(ch);
    }
    while cleaned.contains("..") {
        cleaned = cleaned.replace("..", ".");
    }
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        return fallback_filename(kind).to_string();
    }

    let (raw_stem, raw_ext) = match trimmed.rsplit_once('.') {
        Some((s, e)) if !e.is_empty() => (s, Some(e)),
        _ => (trimmed, None),
    };

    let ext: String = raw_ext
        .map(|e| {
            e.chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .take(MAX_EXT_CHARS)
                .map(|c| c.to_ascii_lowercase())
                .collect()
        })
        .unwrap_or_default();

    let stem: String = raw_stem
        .trim()
        .trim_matches('.')
        .chars()
        .take(MAX_STEM_CHARS)
        .collect::<String>()
        .trim()
        .trim_end_matches('.')
        .to_string();

    if stem.is_empty() {
        if !ext.is_empty() {
            return format!("upload.{ext}");
        }
        return fallback_filename(kind).to_string();
    }
    if ext.is_empty() {
        stem
    } else {
        format!("{stem}.{ext}")
    }
}

/// Returns true if `rel` is a traversal-free relative path strictly inside
/// `PROMPT_UPLOAD_PREFIX` (`tmp/dmrun-prompt/<...>`).
pub(crate) fn is_safe_prompt_rel_path(rel: &str) -> bool {
    if !rel.starts_with(PROMPT_UPLOAD_PREFIX) || rel.contains('\\') {
        return false;
    }
    let mut count = 0usize;
    for c in Path::new(rel).components() {
        if !matches!(c, std::path::Component::Normal(_)) {
            return false;
        }
        count += 1;
    }
    count >= 3
}

/// Returns true if `rel` targets `PROMPT_UPLOAD_PREFIX` while attempting path
/// traversal (`..`, `.`, root/prefix, or backslashes).
pub(crate) fn is_prompt_traversal(rel: &str) -> bool {
    rel.starts_with(PROMPT_UPLOAD_PREFIX) && !is_safe_prompt_rel_path(rel)
}

pub(crate) fn cleanup_unconsumed_file(disk_path: &Path) {
    let _ = std::fs::remove_file(disk_path);
    if let Some(parent) = disk_path.parent() {
        let _ = std::fs::remove_dir(parent);
    }
}

fn cleanup_stale_sibling_runs(rsc_root: &Path, current_run_id: &str) {
    let base = rsc_root.join("tmp").join("dmrun-prompt");
    let Ok(entries) = std::fs::read_dir(&base) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name.to_str() == Some(current_run_id) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if !meta.file_type().is_dir() {
            continue;
        }
        let Ok(modified) = meta.modified() else {
            continue;
        };
        if now
            .duration_since(modified)
            .is_ok_and(|age| age >= STALE_RUN_MAX_AGE)
        {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Register a pending one-time upload slot for `prompt_id` and return its
/// cryptographically random 32-byte hex `upload_token`.
pub(crate) fn register(prompt_id: u64, kind: &str, max_bytes: usize) -> String {
    let raw: [u8; 32] = rand::random();
    let token = hex_encode(&raw);
    let mut store = STORE.lock().unwrap();
    store.slots.entry(prompt_id).or_default().push(UploadSlot {
        token: token.clone(),
        kind: kind.to_string(),
        max_bytes: max_bytes.clamp(MIN_MAX_BYTES, MAX_MAX_BYTES),
        state: SlotState::Pending,
        created_at: Instant::now(),
    });
    token
}

/// Validate `prompt_id` + `token` before reading an HTTP request body.
/// Returns the slot's configured `max_bytes` if the slot is active and pending.
pub(crate) fn preflight_upload(prompt_id: u64, token: &str) -> Result<usize, UploadError> {
    if token.is_empty() {
        return Err(UploadError::Unauthorized);
    }
    let store = STORE.lock().unwrap();
    let Some(list) = store.slots.get(&prompt_id) else {
        return Err(UploadError::Unauthorized);
    };
    let Some(slot) = list.iter().find(|s| tokens_eq(&s.token, token)) else {
        return Err(UploadError::Unauthorized);
    };
    match slot.state {
        SlotState::Pending => Ok(slot.max_bytes),
        SlotState::Uploading | SlotState::Uploaded { .. } | SlotState::Consumed => {
            Err(UploadError::Conflict)
        }
    }
}

/// Validate token, write uploaded bytes into `<rsc_root>/tmp/dmrun-prompt/...`,
/// and record the resulting relative resource path in the active slot.
pub(crate) fn store_upload(
    rsc_root: &Path,
    prompt_id: u64,
    token: &str,
    raw_name: &str,
    bytes: &[u8],
) -> Result<UploadMeta, UploadError> {
    if token.is_empty() {
        return Err(UploadError::Unauthorized);
    }

    let (run_id, kind, should_cleanup_stale) = {
        let mut store = STORE.lock().unwrap();
        let run_id = store.run_id.clone();
        let Some(list) = store.slots.get_mut(&prompt_id) else {
            return Err(UploadError::Unauthorized);
        };
        let Some(slot) = list.iter_mut().find(|s| tokens_eq(&s.token, token)) else {
            return Err(UploadError::Unauthorized);
        };
        match slot.state {
            SlotState::Pending => {}
            SlotState::Uploading | SlotState::Uploaded { .. } | SlotState::Consumed => {
                return Err(UploadError::Conflict);
            }
        }
        if bytes.is_empty() {
            return Err(UploadError::Empty);
        }
        if bytes.len() > slot.max_bytes {
            return Err(UploadError::TooLarge(slot.max_bytes));
        }
        let kind = slot.kind.clone();
        slot.state = SlotState::Uploading;
        let should_cleanup = store.cleaned_roots.insert(rsc_root.to_path_buf());
        (run_id, kind, should_cleanup)
    };

    if should_cleanup_stale {
        cleanup_stale_sibling_runs(rsc_root, &run_id);
    }

    let sanitized_name = sanitize_filename(raw_name, &kind);
    let short_tok: String = token.chars().take(8).collect();
    let rel_path = format!("{PROMPT_UPLOAD_PREFIX}{run_id}/{prompt_id}-{short_tok}/{sanitized_name}");
    let disk_path = rsc_root.join(&rel_path);

    let write_res = (|| -> io::Result<()> {
        if let Some(parent) = disk_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&disk_path, bytes)
    })();

    if let Err(err) = write_res {
        cleanup_unconsumed_file(&disk_path);
        let mut store = STORE.lock().unwrap();
        if let Some(list) = store.slots.get_mut(&prompt_id) {
            if let Some(slot) = list.iter_mut().find(|s| tokens_eq(&s.token, token)) {
                if matches!(slot.state, SlotState::Uploading) {
                    slot.state = SlotState::Pending;
                }
            }
        }
        return Err(UploadError::Io(err));
    }

    let mut store = STORE.lock().unwrap();
    let slot_active = store
        .slots
        .get_mut(&prompt_id)
        .and_then(|list| list.iter_mut().find(|s| tokens_eq(&s.token, token)))
        .filter(|s| matches!(s.state, SlotState::Uploading));

    if let Some(slot) = slot_active {
        slot.state = SlotState::Uploaded {
            rel_path,
            disk_path,
        };
        Ok(UploadMeta {
            name: sanitized_name,
            size: bytes.len(),
        })
    } else {
        drop(store);
        cleanup_unconsumed_file(&disk_path);
        Err(UploadError::Unauthorized)
    }
}

/// Consume the uploaded relative path for `(prompt_id, token)` in constant time.
pub(crate) fn take_uploaded(prompt_id: u64, token: &str) -> Option<String> {
    if token.is_empty() {
        return None;
    }
    let mut store = STORE.lock().unwrap();
    let list = store.slots.get_mut(&prompt_id)?;
    let slot = list.iter_mut().find(|s| tokens_eq(&s.token, token))?;
    match std::mem::replace(&mut slot.state, SlotState::Consumed) {
        SlotState::Uploaded { rel_path, .. } => Some(rel_path),
        other => {
            slot.state = other;
            None
        }
    }
}

/// Unregister all slots for `prompt_id`, removing any unconsumed uploaded files.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn unregister(prompt_id: u64) {
    let removed = {
        let mut store = STORE.lock().unwrap();
        store.slots.remove(&prompt_id)
    };
    if let Some(list) = removed {
        for slot in list {
            if let SlotState::Uploaded { disk_path, .. } = slot.state {
                cleanup_unconsumed_file(&disk_path);
            }
        }
    }
}

/// Unregister a specific `(prompt_id, token)` slot, removing its unconsumed file
/// if it was uploaded and never claimed via `take_uploaded`.
pub(crate) fn unregister_token(prompt_id: u64, token: &str) {
    let mut to_clean: Option<PathBuf> = None;
    {
        let mut store = STORE.lock().unwrap();
        if let Some(list) = store.slots.get_mut(&prompt_id) {
            if let Some(pos) = list.iter().position(|s| tokens_eq(&s.token, token)) {
                let slot = list.swap_remove(pos);
                if let SlotState::Uploaded { disk_path, .. } = slot.state {
                    to_clean = Some(disk_path);
                }
            }
            if list.is_empty() {
                store.slots.remove(&prompt_id);
            }
        }
    }
    if let Some(disk_path) = to_clean {
        cleanup_unconsumed_file(&disk_path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_PROMPT_ID: AtomicU64 = AtomicU64::new(900_000);

    fn next_id() -> u64 {
        TEST_PROMPT_ID.fetch_add(1, Ordering::Relaxed)
    }

    #[test]
    fn sanitize_filename_strips_traversal_controls_and_preserves_safe_ext() {
        assert_eq!(sanitize_filename("../../etc/passwd", "file"), "passwd");
        assert_eq!(
            sanitize_filename(r"C:\Users\alice\Music\My Track (1).OGG", "sound"),
            "My Track (1).ogg"
        );
        assert_eq!(sanitize_filename("a..b..c.DMI", "icon"), "a.b.c.dmi");
        assert_eq!(sanitize_filename("bad:name?#\"<>|*\0\n.mp3", "sound"), "badname.mp3");
        assert_eq!(sanitize_filename("...", "sound"), "upload.ogg");
        assert_eq!(sanitize_filename("", "icon"), "upload.dmi");
        assert_eq!(sanitize_filename("   /\\:*?   ", "file"), "upload.bin");
        assert_eq!(sanitize_filename(".hidden.txt", "file"), "hidden.txt");

        let long_stem = "a".repeat(120);
        let sanitized = sanitize_filename(&format!("{long_stem}.wav"), "sound");
        assert_eq!(sanitized, format!("{}.wav", "a".repeat(MAX_STEM_CHARS)));
    }

    #[test]
    fn parse_max_bytes_clamps_to_safe_bounds() {
        assert_eq!(parse_max_bytes(None), DEFAULT_MAX_BYTES);
        assert_eq!(parse_max_bytes(Some("not-a-number")), DEFAULT_MAX_BYTES);
        assert_eq!(parse_max_bytes(Some("1024")), MIN_MAX_BYTES);
        assert_eq!(parse_max_bytes(Some("99999999999")), MAX_MAX_BYTES);
        assert_eq!(parse_max_bytes(Some(" 2097152 ")), 2 * 1024 * 1024);
    }

    #[test]
    fn upload_lifecycle_enforces_token_conflict_size_and_cancel_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let id = next_id();
        let tok = register(id, "sound", MIN_MAX_BYTES);
        assert_eq!(tok.len(), 64);
        assert!(tok.bytes().all(|b| b.is_ascii_hexdigit()));

        // Wrong token and unknown prompt id are rejected.
        let wrong_tok = "0".repeat(64);
        assert!(matches!(
            store_upload(dir.path(), id, &wrong_tok, "song.ogg", b"OggS"),
            Err(UploadError::Unauthorized)
        ));
        assert!(matches!(
            store_upload(dir.path(), id + 99999, &tok, "song.ogg", b"OggS"),
            Err(UploadError::Unauthorized)
        ));

        // Empty body and oversized body are rejected without burning the slot.
        assert!(matches!(
            store_upload(dir.path(), id, &tok, "song.ogg", b""),
            Err(UploadError::Empty)
        ));
        let oversized = vec![0x42u8; MIN_MAX_BYTES + 1];
        assert!(matches!(
            store_upload(dir.path(), id, &tok, "song.ogg", &oversized),
            Err(UploadError::TooLarge(MIN_MAX_BYTES))
        ));

        // Valid upload writes file under tmp/dmrun-prompt/...
        let payload = b"OggS-test-audio-bytes";
        let meta = store_upload(dir.path(), id, &tok, "../music/Track 01.OGG", payload).unwrap();
        assert_eq!(meta.name, "Track 01.ogg");
        assert_eq!(meta.size, payload.len());

        // Duplicate upload to the same slot returns 409 Conflict.
        assert!(matches!(
            store_upload(dir.path(), id, &tok, "again.ogg", payload),
            Err(UploadError::Conflict)
        ));

        // Wrong token cannot claim; right token claims once.
        assert!(take_uploaded(id, &wrong_tok).is_none());
        let rel = take_uploaded(id, &tok).expect("expected uploaded rel path");
        assert!(rel.starts_with(PROMPT_UPLOAD_PREFIX));
        assert!(rel.ends_with("/Track 01.ogg"));
        assert_eq!(std::fs::read(dir.path().join(&rel)).unwrap(), payload);
        assert!(take_uploaded(id, &tok).is_none());

        // Unregistering after consumption keeps the claimed file intact.
        unregister(id);
        assert!(dir.path().join(&rel).is_file());

        // Unregistering an unconsumed upload removes its unused file and folder.
        let id2 = next_id();
        let tok2 = register(id2, "file", MIN_MAX_BYTES);
        store_upload(dir.path(), id2, &tok2, "cancel.txt", b"bye").unwrap();
        let expected_parent = {
            let store = STORE.lock().unwrap();
            let slot = &store.slots[&id2][0];
            match &slot.state {
                SlotState::Uploaded { disk_path, .. } => disk_path.clone(),
                _ => panic!("expected Uploaded"),
            }
        };
        assert!(expected_parent.is_file());
        unregister(id2);
        assert!(!expected_parent.exists());
        assert!(!expected_parent.parent().unwrap().exists());
    }
}
