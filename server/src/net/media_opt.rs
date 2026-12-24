//! Content-negotiated on-disk & in-memory WebP optimization cache for `.dmi`
//! sprite sheets and `.png` game resources.
//!
//! - `.dmi` sprite sheets and `<= 512 KiB` pixel-art `.png` files are ALWAYS
//!   encoded **100% pixel-exact lossless WebP** (`VP8L`), preserving any BYOND
//!   `zTXt`/`tEXt` `"Description"` chunk inside an RFC-compliant Extended WebP
//!   (`VP8X + VP8L + DMId`) container so browsers decode the pixels natively
//!   while `dmrun-client` extracts DMI state metadata in O(1) without an extra
//!   `/meta/` round-trip.
//! - Non-DMI `.png` illustrations/banners larger than `512 KiB` (e.g. multi-MB
//!   lobby title screens) use high-quality WebP (`cwebp -q 88 -m 4`) when
//!   `cwebp` is installed, falling back to pure-Rust lossless `image-webp`.
//! - Transcoded outputs are cached atomically on disk under
//!   `<dmrun-cache>/media-opt/<sha256>.webp` (and `.skip` negative sentinels
//!   when WebP does not beat raw PNG by >= 5%) plus a bounded 32 MiB RAM LRU.
//! - Concurrent cold transcodes are capped at 4 so burst joins never stall
//!   asset workers; excess cold requests immediately fall back to original PNG.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

use tiny_http::Request;

use super::http_asset::{self, ByteCache};

fn media_command(bin: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(bin);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x08000000);
    cmd
}

const MIN_OPTIMIZE_BYTES: usize = 4 * 1024;
const MAX_OPTIMIZE_BYTES: usize = 40 * 1024 * 1024;
const LARGE_BANNER_THRESHOLD: usize = 512 * 1024;
const MIN_AUDIO_OGG_BYTES: usize = 48 * 1024;
const MIN_AUDIO_WAV_BYTES: usize = 8 * 1024;
const MAX_AUDIO_BYTES: usize = 32 * 1024 * 1024;
const LARGE_MUSIC_THRESHOLD: usize = 768 * 1024;
const MAX_CONCURRENT_TRANSCODES: usize = 4;
const MAX_WEBP_DIM: u32 = 16_383;

/// In-memory LRU of optimized WebP blobs (keyed by content SHA-256).
/// An empty slice `b""` serves as a negative sentinel ("original PNG is smaller").
static WEBP_CACHE: LazyLock<Mutex<ByteCache>> =
    LazyLock::new(|| Mutex::new(ByteCache::new(2048, 32 * 1024 * 1024)));

/// In-memory LRU of optimized audio blobs (Opus for browsers, compact Vorbis for native/fallback).
static AUDIO_CACHE: LazyLock<Mutex<ByteCache>> =
    LazyLock::new(|| Mutex::new(ByteCache::new(512, 32 * 1024 * 1024)));

static ACTIVE_TRANSCODES: AtomicUsize = AtomicUsize::new(0);

struct TranscodeGuard;
impl Drop for TranscodeGuard {
    fn drop(&mut self) {
        ACTIVE_TRANSCODES.fetch_sub(1, Ordering::Release);
    }
}

fn try_acquire_transcode_slot() -> Option<TranscodeGuard> {
    let mut cur = ACTIVE_TRANSCODES.load(Ordering::Acquire);
    while cur < MAX_CONCURRENT_TRANSCODES {
        match ACTIVE_TRANSCODES.compare_exchange_weak(
            cur,
            cur + 1,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => return Some(TranscodeGuard),
            Err(observed) => cur = observed,
        }
    }
    None
}

type SourceCache = lru::LruCache<String, String>;
static SOURCES: LazyLock<Mutex<SourceCache>> = LazyLock::new(||
    Mutex::new(SourceCache::new(std::num::NonZeroUsize::new(4096).unwrap())));

/// The opened descriptor's volume/inode and change stamp also identify aliases.
/// Never reopen a pathname between validation, hashing and the raw fallback.
fn optimize_file(
    file: &mut File, len: u64, prefix: &str, cache: &Mutex<ByteCache>,
    encode: impl FnOnce(&[u8], String) -> Option<Arc<[u8]>>,
) -> Option<Arc<[u8]>> {
    use std::io::Seek;
    let stamp = http_asset::file_version(file, 0, len).ok()?;
    let lookup = || {
        let sha = SOURCES.lock().unwrap().get(&stamp).cloned()?;
        cache.lock().unwrap().get(&format!("{prefix}:{sha}"))
    };
    if let Some(hit) = lookup() { return (!hit.is_empty()).then_some(hit); }
    http_asset::singleflight(&format!("source:{stamp}"), || {
        if let Some(hit) = lookup() { return (!hit.is_empty()).then_some(hit); }
        let mut raw = Vec::with_capacity(len as usize);
        let read = file.take(len).read_to_end(&mut raw);
        file.rewind().ok()?;
        if read.ok()? as u64 != len || http_asset::file_version(file, 0, len).ok()? != stamp {
            return None;
        }
        let sha = http_asset::digest(&raw);
        SOURCES.lock().unwrap().put(stamp.clone(), sha.clone());
        encode(&raw, sha)
    })
}

pub(super) fn invalidate() {
    SOURCES.lock().unwrap().clear();
    WEBP_CACHE.lock().unwrap().clear();
    AUDIO_CACHE.lock().unwrap().clear();
}

pub(super) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        !crate::settings::env_var_os("DMRUN_MEDIA_WEBP").is_some_and(|v| {
            let s = v.to_string_lossy();
            matches!(s.trim().to_ascii_lowercase().as_str(), "0" | "false" | "off" | "no")
        })
    })
}

pub(super) fn audio_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        !crate::settings::env_var_os("DMRUN_MEDIA_AUDIO").is_some_and(|v| {
            let s = v.to_string_lossy();
            matches!(s.trim().to_ascii_lowercase().as_str(), "0" | "false" | "off" | "no")
        })
    })
}

fn tool_available(bin: &str, flag: &str) -> bool {
    media_command(bin)
        .arg(flag)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn oggdec_available() -> bool {
    static OK: OnceLock<bool> = OnceLock::new();
    *OK.get_or_init(|| tool_available("oggdec", "--version"))
}

fn opusenc_available() -> bool {
    static OK: OnceLock<bool> = OnceLock::new();
    *OK.get_or_init(|| tool_available("opusenc", "--version"))
}

fn oggenc_available() -> bool {
    static OK: OnceLock<bool> = OnceLock::new();
    *OK.get_or_init(|| tool_available("oggenc", "--version"))
}

/// Some ffmpeg builds, such as Homebrew's, have no libvorbis
fn ffmpeg_can_encode(target: AudioTarget) -> bool {
    static ENCODERS: OnceLock<(bool, bool)> = OnceLock::new();
    let &(opus, vorbis) = ENCODERS.get_or_init(|| {
        let Some(out) = media_command("ffmpeg")
            .args(["-hide_banner", "-encoders"])
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|out| out.status.success())
        else {
            return (false, false);
        };
        let stdout = String::from_utf8_lossy(&out.stdout);
        (
            lists_encoder(&stdout, AudioTarget::Opus.ffmpeg_encoder()),
            lists_encoder(&stdout, AudioTarget::Vorbis.ffmpeg_encoder()),
        )
    });
    match target {
        AudioTarget::Opus => opus,
        AudioTarget::Vorbis => vorbis,
    }
}

fn lists_encoder(encoders: &str, name: &str) -> bool {
    encoders.lines().any(|line| line.split_whitespace().nth(1) == Some(name))
}

fn can_transcode_audio(ext: &str, target: AudioTarget) -> bool {
    if ffmpeg_can_encode(target) {
        return true;
    }
    let enc_ok = match target {
        AudioTarget::Opus => opusenc_available(),
        AudioTarget::Vorbis => oggenc_available(),
    };
    if !enc_ok {
        return false;
    }
    if ext.eq_ignore_ascii_case("wav") {
        true
    } else if ext.eq_ignore_ascii_case("ogg") {
        oggdec_available()
    } else {
        false
    }
}

/// Target codec negotiated via HTTP `Accept` for game audio optimization.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AudioTarget {
    /// Ogg Opus (`audio/ogg; codecs=opus`): 48–64 kbps VBR (~42% smaller on SPLURT-zh OGGs,
    /// ~93% smaller on WAV) for modern browsers advertising `codecs=opus`.
    Opus,
    /// Compact Ogg Vorbis (`audio/ogg`, quality 2 ~96 kbps VBR): ~28% smaller on high-bitrate
    /// OGGs and ~90% smaller on WAV, 100% compatible with `dmrun-client` (`symphonia`) and
    /// fallback browsers without Opus.
    Vorbis,
}

impl AudioTarget {
    pub(super) fn mime(self) -> &'static str {
        match self {
            Self::Opus => "audio/ogg; codecs=opus",
            Self::Vorbis => "audio/ogg",
        }
    }

    pub(super) fn suffix(self) -> &'static str {
        match self {
            Self::Opus => "opus",
            Self::Vorbis => "vorbis",
        }
    }

    fn ffmpeg_encoder(self) -> &'static str {
        match self {
            Self::Opus => "libopus",
            Self::Vorbis => "libvorbis",
        }
    }
}

pub(super) fn is_optimizable_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("ogg")
                || ext.eq_ignore_ascii_case("wav")
                || ext.eq_ignore_ascii_case("mp3")
        })
}

/// Negotiate an optimized audio codec from the client's `Accept` header.
/// Requires an explicit codec parameter (`audio/ogg;codecs=opus`, `audio/opus`, or
/// `audio/ogg;codecs=vorbis`) with `q > 0`; bare `*/*` or plain `audio/ogg` stays
/// untouched so legacy clients, curl, and DreamSeeker receive exact source bytes.
pub(super) fn negotiate_audio(req: &Request) -> Option<AudioTarget> {
    if !audio_enabled() {
        return None;
    }
    negotiate_audio_headers(
        req.headers()
            .iter()
            .filter(|h| h.field.equiv("Accept"))
            .map(|h| h.value.as_str()),
    )
}

fn negotiate_audio_headers<'a>(headers: impl IntoIterator<Item = &'a str>) -> Option<AudioTarget> {
    let mut opus_q: f32 = 0.0;
    let mut vorbis_q: f32 = 0.0;

    for entry in headers.into_iter().flat_map(|v| v.split(',')) {
        let mut parts = entry.split(';').map(str::trim);
        let media = parts.next().unwrap_or("");
        let mut q = 1.0f32;
        let mut codecs: Option<String> = None;
        for param in parts {
            let Some((k, v)) = param.split_once('=') else { continue };
            let key = k.trim();
            let val = v.trim().trim_matches('"').trim_matches('\'');
            if key.eq_ignore_ascii_case("q") {
                q = val
                    .parse::<f32>()
                    .ok()
                    .filter(|n| (0.0..=1.0).contains(n))
                    .unwrap_or(0.0);
            } else if key.eq_ignore_ascii_case("codecs") {
                codecs = Some(val.to_ascii_lowercase());
            }
        }
        if q <= 0.0 {
            continue;
        }
        if media.eq_ignore_ascii_case("audio/opus") {
            opus_q = opus_q.max(q);
        } else if media.eq_ignore_ascii_case("audio/ogg") {
            if let Some(c) = codecs.as_deref() {
                if c.split('+').any(|tok| tok.trim() == "opus") || c == "opus" {
                    opus_q = opus_q.max(q);
                } else if c.split('+').any(|tok| tok.trim() == "vorbis") || c == "vorbis" {
                    vorbis_q = vorbis_q.max(q);
                }
            }
        }
    }

    if opus_q > 0.0 && opus_q >= vorbis_q {
        Some(AudioTarget::Opus)
    } else if vorbis_q > 0.0 {
        Some(AudioTarget::Vorbis)
    } else {
        None
    }
}

/// Optimize an already-opened `.ogg`/`.wav`/`.mp3` file into cached Opus or compact Vorbis.
/// Returns `None` if no encoder is available, original is already compact, or workers are busy.
pub(super) fn optimize_audio_file(
    rsc_root: &Path,
    file: &mut File,
    len: u64,
    ext: &str,
    target: AudioTarget,
) -> Option<Arc<[u8]>> {
    let min_bytes = if ext.eq_ignore_ascii_case("wav") {
        MIN_AUDIO_WAV_BYTES
    } else {
        MIN_AUDIO_OGG_BYTES
    };
    if !audio_enabled()
        || !can_transcode_audio(ext, target)
        || (len as usize) < min_bytes
        || (len as usize) > MAX_AUDIO_BYTES
    {
        return None;
    }
    optimize_file(file, len, &format!("a:{}", target.suffix()), &AUDIO_CACHE, |raw, sha| {
        optimize_audio_digest(rsc_root, raw, ext, target, sha)
    })
}

fn optimize_audio_digest(rsc_root: &Path, raw_audio: &[u8], ext: &str, target: AudioTarget, sha: String) -> Option<Arc<[u8]>> {
    let tag = target.suffix();
    let mem_key = format!("a:{tag}:{sha}");

    if let Some(hit) = AUDIO_CACHE.lock().unwrap().get(&mem_key) {
        return (!hit.is_empty()).then_some(hit);
    }
    http_asset::singleflight(&format!("media:{mem_key}"), || {
        if let Some(hit) = AUDIO_CACHE.lock().unwrap().get(&mem_key) {
            return (!hit.is_empty()).then_some(hit);
        }

        let disk_dir = cache_dir_for(rsc_root);
        let disk_stem = format!("{sha}.{tag}");
        if let Some(dir) = &disk_dir {
            let opt_path = dir.join(format!("{disk_stem}.ogg"));
            if let Ok(bytes) = std::fs::read(&opt_path) {
                if bytes.starts_with(b"OggS") {
                    let arc: Arc<[u8]> = bytes.into();
                    AUDIO_CACHE.lock().unwrap().insert(mem_key, arc.clone());
                    return Some(arc);
                }
            }
            if dir.join(format!("{disk_stem}.skip")).exists() {
                AUDIO_CACHE.lock().unwrap().insert(mem_key, Arc::from(&b""[..]));
                return None;
            }
        }

        if !can_transcode_audio(ext, target) {
            return None;
        }

        let _guard = try_acquire_transcode_slot()?;
        let encoded = transcode_audio_bytes(raw_audio, ext, target);

        if let Some(bytes) = encoded {
            if let Some(dir) = &disk_dir {
                if std::fs::create_dir_all(dir).is_ok() {
                    if let Ok(mut tmp) = tempfile::NamedTempFile::new_in(dir) {
                        use std::io::Write;
                        if tmp.write_all(&bytes).is_ok() {
                            let _ = tmp.persist(dir.join(format!("{disk_stem}.ogg")));
                        }
                    }
                }
            }
            let arc: Arc<[u8]> = bytes.into();
            AUDIO_CACHE.lock().unwrap().insert(mem_key, arc.clone());
            Some(arc)
        } else {
            if let Some(dir) = &disk_dir {
                if std::fs::create_dir_all(dir).is_ok() {
                    let _ = std::fs::write(dir.join(format!("{disk_stem}.skip")), b"");
                }
            }
            AUDIO_CACHE.lock().unwrap().insert(mem_key, Arc::from(&b""[..]));
            None
        }
    })
}

pub(crate) fn transcode_audio_bytes(
    raw_audio: &[u8],
    ext: &str,
    target: AudioTarget,
) -> Option<Vec<u8>> {
    if !can_transcode_audio(ext, target) {
        return None;
    }
    let clean_ext = match ext.to_ascii_lowercase().as_str() {
        "wav" => ".wav",
        "mp3" => ".mp3",
        _ => ".ogg",
    };
    let tmp_dir = std::env::temp_dir();
    let mut in_file = tempfile::Builder::new()
        .suffix(clean_ext)
        .tempfile_in(&tmp_dir)
        .ok()?;
    let out_file = tempfile::Builder::new()
        .suffix(".ogg")
        .tempfile_in(&tmp_dir)
        .ok()?;
    {
        use std::io::Write;
        in_file.write_all(raw_audio).ok()?;
        in_file.flush().ok()?;
    }

    let opus_kbps = crate::settings::env_var_os("DMRUN_AUDIO_OPUS_KBPS")
        .and_then(|v| v.to_string_lossy().trim().parse::<u32>().ok())
        .filter(|&k| (24..=160).contains(&k))
        .unwrap_or(if raw_audio.len() >= LARGE_MUSIC_THRESHOLD {
            64
        } else {
            48
        });
    let max_ratio_pct: usize = match target {
        AudioTarget::Opus => 90,
        AudioTarget::Vorbis => 88,
    };

    let ok = if ffmpeg_can_encode(target) {
        let mut cmd = media_command("ffmpeg");
        cmd.args(["-y", "-loglevel", "error", "-i"])
            .arg(in_file.path())
            .args(["-vn", "-c:a", target.ffmpeg_encoder()]);
        match target {
            AudioTarget::Opus => {
                cmd.args([
                    "-b:a",
                    &format!("{opus_kbps}k"),
                    "-vbr",
                    "on",
                    "-application",
                    "audio",
                ]);
            }
            AudioTarget::Vorbis => {
                cmd.args(["-q:a", "2"]);
            }
        }
        cmd.args(["-f", "ogg"])
            .arg(out_file.path())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    } else {
        // Lightweight native pipeline: `oggdec` (if OGG input) -> `opusenc` / `oggenc`.
        let wav_tmp = if clean_ext == ".ogg" {
            let wav = tempfile::Builder::new()
                .suffix(".wav")
                .tempfile_in(&tmp_dir)
                .ok()?;
            let dec_ok = media_command("oggdec")
                .args(["-Q", "-o"])
                .arg(wav.path())
                .arg(in_file.path())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if !dec_ok {
                return None;
            }
            Some(wav)
        } else {
            None
        };
        let wav_src = wav_tmp.as_ref().map_or(in_file.path(), |w| w.path());
        match target {
            AudioTarget::Opus => media_command("opusenc")
                .args(["--quiet", "--bitrate", &opus_kbps.to_string(), "--vbr"])
                .arg(wav_src)
                .arg(out_file.path())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success()),
            AudioTarget::Vorbis => media_command("oggenc")
                .args(["-Q", "-q", "2", "-o"])
                .arg(out_file.path())
                .arg(wav_src)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success()),
        }
    };

    if !ok {
        return None;
    }
    let out = std::fs::read(out_file.path()).ok()?;
    if out.starts_with(b"OggS") && out.len() < raw_audio.len().saturating_mul(max_ratio_pct) / 100 {
        Some(out)
    } else {
        None
    }
}

fn cwebp_path() -> Option<&'static Path> {
    static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| {
        if crate::settings::env_var_os("DMRUN_MEDIA_PURE_RUST")
            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        {
            return None;
        }
        let ok = media_command("cwebp")
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        ok.then(|| PathBuf::from("cwebp"))
    })
    .as_deref()
}

/// Returns `true` when the client explicitly advertises `image/webp` in `Accept`
/// with a positive quality weight (`q > 0`). Bare `*/*` does NOT opt in so
/// legacy scripts and stock BYOND tooling continue receiving original PNG/DMI.
pub(super) fn accepts_webp(req: &Request) -> bool {
    if !enabled() {
        return false;
    }
    let mut found = false;
    let mut weight = 0.0f32;
    for entry in req
        .headers()
        .iter()
        .filter(|h| h.field.equiv("Accept"))
        .flat_map(|h| h.value.as_str().split(','))
    {
        let mut parts = entry.split(';').map(str::trim);
        let media = parts.next().unwrap_or("");
        if !media.eq_ignore_ascii_case("image/webp") {
            continue;
        }
        let mut q = 1.0f32;
        for param in parts {
            if let Some((k, v)) = param.split_once('=') {
                if k.trim().eq_ignore_ascii_case("q") {
                    q = v.trim().parse::<f32>().ok().filter(|v| (0.0..=1.0).contains(v)).unwrap_or(0.0);
                }
            }
        }
        found = true;
        weight = q;
    }
    found && weight > 0.0
}

fn cache_dir_for(rsc_root: &Path) -> Option<PathBuf> {
    if !crate::compiled_cache::enabled() {
        return None;
    }
    Some(crate::compiled_cache::directory(rsc_root).join("media-opt"))
}

/// Optimize an already-opened PNG/DMI file on disk into WebP (using RAM LRU ->
/// disk cache -> bounded lazy transcode). Returns `None` if raw PNG should be served.
pub(super) fn optimize_atlas_file(
    rsc_root: &Path,
    file: &mut File,
    len: u64,
    is_dmi: bool,
) -> Option<Arc<[u8]>> {
    if !enabled() || (len as usize) < MIN_OPTIMIZE_BYTES || (len as usize) > MAX_OPTIMIZE_BYTES {
        return None;
    }
    optimize_file(file, len, if is_dmi { "d" } else { "p" }, &WEBP_CACHE, |raw, sha| {
        if !raw.starts_with(b"\x89PNG\r\n\x1a\n") { return None; }
        optimize_atlas_digest(rsc_root, raw, is_dmi, sha)
    })
}

/// Optimize raw PNG/DMI bytes into cached WebP. Returns `None` if original PNG
/// is smaller or transcode concurrency is saturated.
pub(super) fn optimize_atlas_bytes(
    rsc_root: &Path,
    raw_png: &[u8],
    is_dmi: bool,
) -> Option<Arc<[u8]>> {
    if !enabled()
        || raw_png.len() < MIN_OPTIMIZE_BYTES
        || raw_png.len() > MAX_OPTIMIZE_BYTES
        || !raw_png.starts_with(b"\x89PNG\r\n\x1a\n")
    {
        return None;
    }

    optimize_atlas_digest(rsc_root, raw_png, is_dmi, http_asset::digest(raw_png))
}

fn optimize_atlas_digest(rsc_root: &Path, raw_png: &[u8], is_dmi: bool, sha: String) -> Option<Arc<[u8]>> {
    let mem_key = if is_dmi { format!("d:{sha}") } else { format!("p:{sha}") };

    // 1. Hot RAM LRU check (including negative sentinel b"").
    if let Some(hit) = WEBP_CACHE.lock().unwrap().get(&mem_key) {
        return (!hit.is_empty()).then_some(hit);
    }
    http_asset::singleflight(&format!("media:{mem_key}"), || {
        if let Some(hit) = WEBP_CACHE.lock().unwrap().get(&mem_key) {
            return (!hit.is_empty()).then_some(hit);
        }

        // 2. Persistent on-disk cache check.
        let disk_dir = cache_dir_for(rsc_root);
        let disk_stem = if is_dmi { format!("{sha}.dmi") } else { sha.clone() };
        if let Some(dir) = &disk_dir {
            let webp_path = dir.join(format!("{disk_stem}.webp"));
            if let Ok(bytes) = std::fs::read(&webp_path) {
                if bytes.starts_with(b"RIFF") && bytes.len() >= 12 && &bytes[8..12] == b"WEBP" {
                    let arc: Arc<[u8]> = bytes.into();
                    WEBP_CACHE.lock().unwrap().insert(mem_key, arc.clone());
                    return Some(arc);
                }
            }
            let skip_path = dir.join(format!("{disk_stem}.skip"));
            if skip_path.exists() {
                WEBP_CACHE.lock().unwrap().insert(mem_key, Arc::from(&b""[..]));
                return None;
            }
        }

        // 3. Cold lazy transcode (bounded concurrency so cold spikes never block workers).
        let _guard = try_acquire_transcode_slot()?;
        let encoded = transcode_png_to_webp(raw_png, is_dmi);

        if let Some(bytes) = encoded {
            if let Some(dir) = &disk_dir {
                if std::fs::create_dir_all(dir).is_ok() {
                    if let Ok(mut tmp) = tempfile::NamedTempFile::new_in(dir) {
                        use std::io::Write;
                        if tmp.write_all(&bytes).is_ok() {
                            let _ = tmp.persist(dir.join(format!("{disk_stem}.webp")));
                        }
                    }
                }
            }
            let arc: Arc<[u8]> = bytes.into();
            WEBP_CACHE.lock().unwrap().insert(mem_key, arc.clone());
            Some(arc)
        } else {
            if let Some(dir) = &disk_dir {
                if std::fs::create_dir_all(dir).is_ok() {
                    let _ = std::fs::write(dir.join(format!("{disk_stem}.skip")), b"");
                }
            }
            WEBP_CACHE.lock().unwrap().insert(mem_key, Arc::from(&b""[..]));
            None
        }
    })
}

/// Extract BYOND DMI `"Description"` payload from raw PNG bytes.
/// Returns `Some((compression_flag, payload))` where `1` = zlib-compressed (`zTXt`)
/// and `0` = raw UTF-8 (`tEXt`).
fn extract_png_dmi_description(png: &[u8]) -> Option<(u8, &[u8])> {
    if png.len() < 8 || &png[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let mut pos = 8usize;
    while pos + 12 <= png.len() {
        let len = u32::from_be_bytes(png[pos..pos + 4].try_into().ok()?) as usize;
        let ctype = &png[pos + 4..pos + 8];
        let start = pos + 8;
        let end = start.checked_add(len)?;
        if end + 4 > png.len() {
            break;
        }
        let data = &png[start..end];
        if ctype == b"zTXt" {
            if let Some(nul) = data.iter().position(|&b| b == 0) {
                if &data[..nul] == b"Description" && nul + 2 <= data.len() && data[nul + 1] == 0 {
                    return Some((1, &data[nul + 2..]));
                }
            }
        } else if ctype == b"tEXt" {
            if let Some(nul) = data.iter().position(|&b| b == 0) {
                if &data[..nul] == b"Description" {
                    return Some((0, &data[nul + 1..]));
                }
            }
        } else if ctype == b"IEND" {
            break;
        }
        pos = end + 4;
    }
    None
}

fn png_dimensions(png: &[u8]) -> Option<(u32, u32)> {
    if png.len() < 24 || &png[..8] != b"\x89PNG\r\n\x1a\n" || &png[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes(png[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(png[20..24].try_into().ok()?);
    (w > 0 && h > 0 && w <= MAX_WEBP_DIM && h <= MAX_WEBP_DIM).then_some((w, h))
}

fn encode_with_cwebp(raw_png: &[u8], lossless: bool) -> Option<Vec<u8>> {
    let bin = cwebp_path()?;
    let tmp_dir = std::env::temp_dir();
    let mut in_file = tempfile::Builder::new().suffix(".png").tempfile_in(&tmp_dir).ok()?;
    let out_file = tempfile::Builder::new().suffix(".webp").tempfile_in(&tmp_dir).ok()?;
    {
        use std::io::Write;
        in_file.write_all(raw_png).ok()?;
        in_file.flush().ok()?;
    }
    let mut cmd = media_command(bin);
    cmd.arg("-quiet");
    if lossless {
        cmd.args(["-lossless", "-z", "6"]);
    } else {
        cmd.args(["-q", "88", "-m", "4"]);
    }
    cmd.arg(in_file.path())
        .arg("-o")
        .arg(out_file.path())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let status = cmd.status().ok()?;
    if !status.success() {
        return None;
    }
    let out = std::fs::read(out_file.path()).ok()?;
    (out.len() >= 12 && &out[..4] == b"RIFF" && &out[8..12] == b"WEBP").then_some(out)
}

fn encode_lossless_pure_rust(raw_png: &[u8]) -> Option<Vec<u8>> {
    let decoded = lodepng::decode32(raw_png).ok()?;
    let w = u32::try_from(decoded.width).ok()?;
    let h = u32::try_from(decoded.height).ok()?;
    if w == 0 || h == 0 || w > MAX_WEBP_DIM || h > MAX_WEBP_DIM {
        return None;
    }
    let mut rgba = Vec::with_capacity(decoded.buffer.len() * 4);
    for px in &decoded.buffer {
        rgba.extend_from_slice(&[px.r, px.g, px.b, px.a]);
    }
    let mut out = Vec::with_capacity(raw_png.len() / 2);
    let encoder = image_webp::WebPEncoder::new(&mut out);
    encoder
        .encode(&rgba, w, h, image_webp::ColorType::Rgba8)
        .ok()?;
    Some(out)
}

/// Append a custom `DMId` chunk (`[compression_flag: u8][payload...]`) to a WebP
/// buffer, upgrading Simple format (`VP8L`/`VP8 `) to RFC-compliant Extended WebP
/// (`VP8X` + image chunks + `DMId`) so Chrome, Firefox, Safari, WebKitGTK, and
/// `image-webp` all decode the image natively while `dmrun-client` reads `DMId`.
pub(crate) fn embed_dmi_chunk_in_webp(
    webp: &[u8],
    width: u32,
    height: u32,
    compression_flag: u8,
    dmi_payload: &[u8],
) -> Option<Vec<u8>> {
    if webp.len() < 20 || &webp[..4] != b"RIFF" || &webp[8..12] != b"WEBP" {
        return None;
    }
    if width == 0 || height == 0 || width > MAX_WEBP_DIM || height > MAX_WEBP_DIM {
        return None;
    }

    let first_fourcc = &webp[12..16];
    let existing_chunks = &webp[12..];
    let dmid_len = 1usize.checked_add(dmi_payload.len())?;
    let dmid_padded = dmid_len + (dmid_len & 1);

    let mut body = Vec::with_capacity(4 + 18 + existing_chunks.len() + 8 + dmid_padded);
    body.extend_from_slice(b"WEBP");

    if first_fourcc != b"VP8X" {
        // Prepend standard VP8X extended header (bit 4 = alpha flag, 24-bit LE width-1 & height-1).
        let w1 = width - 1;
        let h1 = height - 1;
        body.extend_from_slice(b"VP8X");
        body.extend_from_slice(&10u32.to_le_bytes());
        body.push(0x10); // Alpha flag (safe for all RGBA VP8L spritesheets)
        body.extend_from_slice(&[0, 0, 0]);
        body.extend_from_slice(&[
            (w1 & 0xFF) as u8,
            ((w1 >> 8) & 0xFF) as u8,
            ((w1 >> 16) & 0xFF) as u8,
        ]);
        body.extend_from_slice(&[
            (h1 & 0xFF) as u8,
            ((h1 >> 8) & 0xFF) as u8,
            ((h1 >> 16) & 0xFF) as u8,
        ]);
    }

    // Copy existing chunks (ensure even byte alignment before appending DMId).
    body.extend_from_slice(existing_chunks);
    if (body.len() & 1) == 1 {
        body.push(0);
    }

    // Append custom DMId chunk.
    body.extend_from_slice(b"DMId");
    body.extend_from_slice(&(dmid_len as u32).to_le_bytes());
    body.push(compression_flag);
    body.extend_from_slice(dmi_payload);
    if (dmid_len & 1) == 1 {
        body.push(0);
    }

    let riff_size = u32::try_from(body.len()).ok()?;
    let mut out = Vec::with_capacity(8 + body.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(&body);
    Some(out)
}

/// Transcode PNG/DMI bytes into WebP if it achieves >= 5% size reduction.
pub(crate) fn transcode_png_to_webp(raw_png: &[u8], is_dmi: bool) -> Option<Vec<u8>> {
    let (w, h) = png_dimensions(raw_png)?;
    let dmi_meta = extract_png_dmi_description(raw_png);
    let treat_as_dmi = is_dmi || dmi_meta.is_some();
    let lossless = treat_as_dmi || raw_png.len() <= LARGE_BANNER_THRESHOLD;

    let base_webp = encode_with_cwebp(raw_png, lossless)
        .or_else(|| encode_lossless_pure_rust(raw_png))?;

    let final_webp = if let Some((flag, payload)) = dmi_meta {
        embed_dmi_chunk_in_webp(&base_webp, w, h, flag, payload)?
    } else {
        base_webp
    };

    // Only keep WebP when it beats raw PNG by at least 5%.
    if final_webp.len() < raw_png.len().saturating_mul(95) / 100 {
        Some(final_webp)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{write::ZlibEncoder, Compression};
    use std::io::Write;

    #[test]
    fn file_cache_coalesces_misses_skips_reads_and_tracks_replacements() {
        use std::io::{Seek, SeekFrom};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample");
        std::fs::write(&path, b"first").unwrap();
        let cache = Mutex::new(ByteCache::new(8, 1024));
        let calls = AtomicUsize::new(0);
        let load = |file: &mut File| {
            optimize_file(file, 5, "test", &cache, |raw, sha| {
                calls.fetch_add(1, Ordering::Relaxed);
                let data: Arc<[u8]> = raw.into();
                cache.lock().unwrap().insert(format!("test:{sha}"), data.clone());
                Some(data)
            }).unwrap()
        };
        let barrier = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    let mut file = File::open(&path).unwrap();
                    barrier.wait();
                    assert_eq!(&*load(&mut file), b"first");
                });
            }
        });
        let mut file = File::open(&path).unwrap();
        file.seek(SeekFrom::End(0)).unwrap();
        assert_eq!(&*load(&mut file), b"first");
        assert_eq!(file.stream_position().unwrap(), 5);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        let replacement = dir.path().join("replacement");
        std::fs::write(&replacement, b"other").unwrap();
        std::fs::rename(replacement, &path).unwrap();
        assert_eq!(&*load(&mut File::open(&path).unwrap()), b"other");
        assert_eq!(calls.load(Ordering::Relaxed), 2);
    }

    fn make_synthetic_dmi_png(w: usize, h: usize, description: &str) -> Vec<u8> {
        // Multi-tone 2D gradient + alpha sprite pattern: lossless WebP predictor beats
        // raw PNG cleanly in both pure-Rust `image-webp` and `cwebp`.
        let mut rgba = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 4;
                let lx = (x % 32) as i32 - 16;
                let ly = (y % 32) as i32 - 16;
                if lx * lx + ly * ly > 210 {
                    continue;
                }
                rgba[i] = ((x * 2 + y) & 0xFF) as u8;
                rgba[i + 1] = ((x + y * 3) & 0xFF) as u8;
                rgba[i + 2] = (((x ^ y) * 2) & 0xFF) as u8;
                rgba[i + 3] = 255;
            }
        }
        let mut png = lodepng::encode32(&rgba, w, h).expect("encode synthetic PNG");
        // Splice a standard BYOND zTXt "Description" chunk right before IEND (last 12 bytes).
        let iend_pos = png.len() - 12;
        let mut z = ZlibEncoder::new(Vec::new(), Compression::default());
        z.write_all(description.as_bytes()).unwrap();
        let compressed = z.finish().unwrap();

        let mut chunk_data = Vec::new();
        chunk_data.extend_from_slice(b"Description\0");
        chunk_data.push(0); // zlib
        chunk_data.extend_from_slice(&compressed);

        let mut crc_hasher = crc32fast::Hasher::new();
        crc_hasher.update(b"zTXt");
        crc_hasher.update(&chunk_data);
        let crc = crc_hasher.finalize();

        let mut ztxt = Vec::new();
        ztxt.extend_from_slice(&(chunk_data.len() as u32).to_be_bytes());
        ztxt.extend_from_slice(b"zTXt");
        ztxt.extend_from_slice(&chunk_data);
        ztxt.extend_from_slice(&crc.to_be_bytes());

        png.splice(iend_pos..iend_pos, ztxt);
        png
    }

    #[test]
    fn lossless_webp_dmi_preserves_exact_pixels_and_dmid_metadata() {
        let desc = "# BEGIN DMI\nversion = 4.0\n\twidth = 32\n\theight = 32\nstate = \"floor\"\n\tdirs = 1\n\tframes = 1\n# END DMI\n";
        let raw_png = make_synthetic_dmi_png(256, 256, desc);
        let orig = lodepng::decode32(&raw_png).unwrap();

        // Always verify pure-Rust lossless WebP + VP8X + DMId container round-trip deterministically.
        let (flag, payload) = extract_png_dmi_description(&raw_png).expect("extract PNG zTXt Description");
        assert_eq!(flag, 1);
        let base_webp = encode_lossless_pure_rust(&raw_png).expect("pure-Rust lossless WebP encode");
        let webp = embed_dmi_chunk_in_webp(&base_webp, 256, 256, flag, payload)
            .expect("embed DMId in Extended WebP");
        assert_eq!(&webp[..4], b"RIFF");
        assert_eq!(&webp[8..12], b"WEBP");
        assert_eq!(&webp[12..16], b"VP8X");

        // Verify standard WebP decoder decodes 100% bit-exact pixels despite trailing DMId chunk.
        let mut decoder = image_webp::WebPDecoder::new(std::io::Cursor::new(&webp)).unwrap();
        assert_eq!(decoder.dimensions(), (256, 256));
        let mut decoded_rgba = vec![0u8; decoder.output_buffer_size().unwrap()];
        decoder.read_image(&mut decoded_rgba).unwrap();
        for (i, px) in orig.buffer.iter().enumerate() {
            assert_eq!(
                &decoded_rgba[i * 4..i * 4 + 4],
                &[px.r, px.g, px.b, px.a],
                "pixel {i} mismatch — lossless WebP must be bit-exact"
            );
        }

        // Verify DMId chunk is present and decompresses back to exact DMI description.
        let mut pos = 12usize;
        let mut found_desc = None;
        while pos + 8 <= webp.len() {
            let fourcc = &webp[pos..pos + 4];
            let clen = u32::from_le_bytes(webp[pos + 4..pos + 8].try_into().unwrap()) as usize;
            let data = &webp[pos + 8..pos + 8 + clen];
            if fourcc == b"DMId" {
                assert_eq!(data[0], 1);
                let mut dec = flate2::read::ZlibDecoder::new(&data[1..]);
                let mut text = String::new();
                dec.read_to_string(&mut text).unwrap();
                found_desc = Some(text);
                break;
            }
            pos += 8 + clen + (clen & 1);
        }
        assert_eq!(found_desc.as_deref(), Some(desc));

        // Also verify full transcode_png_to_webp size gate works cleanly (returns smaller WebP when profitable).
        if let Some(opt) = transcode_png_to_webp(&raw_png, true) {
            assert!(opt.len() < raw_png.len());
        }
    }

    #[test]
    fn accepts_webp_honors_explicit_opt_in_and_q_zero() {
        let server = Arc::new(tiny_http::Server::http("127.0.0.1:0").unwrap());
        let addr = server.server_addr().to_ip().unwrap();
        let probe = |accept: &str| -> bool {
            let srv = server.clone();
            let h = std::thread::spawn(move || {
                let req = srv.recv().unwrap();
                let ok = accepts_webp(&req);
                let _ = req.respond(tiny_http::Response::empty(200));
                ok
            });
            let mut s = std::net::TcpStream::connect(addr).unwrap();
            write!(s, "GET /rsc/a.dmi HTTP/1.1\r\nHost: localhost\r\nAccept: {accept}\r\nConnection: close\r\n\r\n").unwrap();
            let mut sink = Vec::new();
            let _ = s.read_to_end(&mut sink);
            h.join().unwrap()
        };
        assert!(probe("image/avif,image/webp,image/png,*/*;q=0.8"));
        assert!(probe("application/vnd.dmrun.atlas-batch, image/webp"));
        assert!(!probe("*/*"));
        assert!(!probe("image/png, image/webp;q=0"));
        assert!(!probe("application/vnd.dmrun.atlas-batch"));
    }

    #[test]
    fn negotiate_audio_distinguishes_opus_vorbis_and_legacy_clients() {
        assert_eq!(
            negotiate_audio_headers(["audio/ogg;codecs=opus, audio/ogg;codecs=vorbis;q=0.9, audio/*;q=0.8"]),
            Some(AudioTarget::Opus)
        );
        assert_eq!(
            negotiate_audio_headers(["audio/ogg; codecs=\"opus\""]),
            Some(AudioTarget::Opus)
        );
        assert_eq!(
            negotiate_audio_headers(["audio/opus;q=0.9, audio/ogg;codecs=vorbis;q=0.5"]),
            Some(AudioTarget::Opus)
        );
        // Native client advertises Vorbis only (no Opus decoder in symphonia 0.5)
        assert_eq!(
            negotiate_audio_headers(["audio/ogg;codecs=vorbis, audio/mpeg;q=0.9, audio/*;q=0.8"]),
            Some(AudioTarget::Vorbis)
        );
        // Explicit Opus opt-out falls back to Vorbis
        assert_eq!(
            negotiate_audio_headers(["audio/ogg;codecs=opus;q=0, audio/ogg;codecs=vorbis;q=0.8"]),
            Some(AudioTarget::Vorbis)
        );
        // Legacy curl / DreamSeeker / plain audio/ogg stay raw
        assert_eq!(negotiate_audio_headers(["*/*"]), None);
        assert_eq!(negotiate_audio_headers(["audio/ogg, audio/*;q=0.8"]), None);
        assert_eq!(negotiate_audio_headers(["audio/ogg;codecs=opus;q=0"]), None);
    }

    #[test]
    fn ffmpeg_encoder_list_is_matched_by_exact_name() {
        let header = "Encoders:\n A..... = Audio\n ------\n";
        let opus_only = format!(
            "{header} A..X.D opus                 Opus\n \
             A....D libopus              libopus Opus (codec opus)\n \
             A..X.D vorbis               Vorbis\n"
        );
        assert!(lists_encoder(&opus_only, "libopus"));
        assert!(!lists_encoder(&opus_only, "libvorbis"));

        let experimental_only = format!(
            "{header} A..X.D opus                 Opus\n \
             A..X.D vorbis               Vorbis\n"
        );
        assert!(!lists_encoder(&experimental_only, "libopus"));
        assert!(!lists_encoder(&experimental_only, "libvorbis"));

        let crlf_both = "Encoders:\r\n A..... = Audio\r\n ------\r\n \
             A..X.D opus                 Opus\r\n \
             A....D libopus              libopus Opus (codec opus)\r\n \
             A..X.D vorbis               Vorbis\r\n \
             A....D libvorbis            libvorbis (codec vorbis)\r\n";
        assert!(lists_encoder(crlf_both, "libopus"));
        assert!(lists_encoder(crlf_both, "libvorbis"));
        assert!(!lists_encoder(crlf_both, "Audio"));
        assert!(!lists_encoder(crlf_both, "Encoders:"));
        assert!(!lists_encoder(crlf_both, "------"));
        assert!(!lists_encoder("", "libopus"));
        assert!(!lists_encoder("", "libvorbis"));
    }

    #[test]
    fn transcode_audio_shrinks_pcm_wav_when_encoder_is_available() {
        // Build a valid 1-second 48 kHz mono 16-bit PCM WAV (~96 KiB).
        let sample_rate = 48_000u32;
        let samples = sample_rate as usize;
        let data_bytes = (samples * 2) as u32;
        let mut wav = Vec::with_capacity(44 + data_bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1u16.to_le_bytes()); // mono
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());
        for i in 0..samples {
            let t = i as f32 / sample_rate as f32;
            let s = ((2.0 * std::f32::consts::PI * 440.0 * t).sin() * 12000.0) as i16;
            wav.extend_from_slice(&s.to_le_bytes());
        }

        if can_transcode_audio("wav", AudioTarget::Opus) {
            let opus = transcode_audio_bytes(&wav, "wav", AudioTarget::Opus)
                .expect("Opus encoder must shrink 96 KiB PCM WAV");
            assert!(opus.starts_with(b"OggS"));
            assert!(opus.windows(8).any(|w| w == b"OpusHead"));
            assert!(opus.len() * 4 < wav.len(), "expected >75% shrink, got {} vs {}", opus.len(), wav.len());
        }
        if can_transcode_audio("wav", AudioTarget::Vorbis) {
            let vorbis = transcode_audio_bytes(&wav, "wav", AudioTarget::Vorbis)
                .expect("Vorbis encoder must shrink 96 KiB PCM WAV");
            assert!(vorbis.starts_with(b"OggS"));
            assert!(vorbis.windows(6).any(|w| w == b"vorbis"));
            assert!(vorbis.len() * 4 < wav.len(), "expected >75% shrink, got {} vs {}", vorbis.len(), wav.len());
        }
    }
}
