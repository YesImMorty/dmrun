//! Native Client Auto-Updater (`dmrun-client`).
//!
//! Queries DMRun release endpoints (configured directory mirrors with automatic
//! fallback to `https://dmrun.org/api/v1/releases`), compares SemVer versions against
//! `env!("CARGO_PKG_VERSION")`,
//! stream-downloads platform installers with throttled progress callbacks, enforces
//! mandatory SHA-256 verification via `ring::digest::SHA256`, and launches a detached
//! self-update helper before requesting clean application exit.

use ring::digest::{Context as Sha256Context, SHA256};
use ring::signature::{ED25519, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Default Global release manifest endpoint (unified single domain).
pub const DEFAULT_GLOBAL_RELEASES_URL: &str = "https://dmrun.org/api/v1/releases";
/// Canonical Ed25519 public key for `https://dmrun.org` (`GET /api/v1/pubkey`).
pub const DMRUN_CANONICAL_PUBKEY_HEX: &str =
    "c2be3012cb076715cbfbbaf049889462990f4986a9b1a3da4de3f46b90a004b1";
/// Canonical release manifest issuer for `https://dmrun.org`.
pub const DMRUN_CANONICAL_ISSUER: &str = "https://dmrun.org";

/// HTTP timeout for checking `/api/v1/releases` manifests.
pub const RELEASE_CHECK_TIMEOUT: Duration = Duration::from_secs(5);
/// Maximum size of a `/api/v1/releases` JSON manifest (2 MiB).
pub const MAX_MANIFEST_BYTES: usize = 2 * 1024 * 1024;
/// Maximum size of a `.sha256` / `SHA256SUMS` text file (256 KiB).
pub const MAX_CHECKSUM_BYTES: usize = 256 * 1024;
/// Maximum installer binary download size (512 MiB).
pub const MAX_INSTALLER_BYTES: u64 = 512 * 1024 * 1024;
/// Startup delay before background auto-check so native Launcher startup stays instant.
pub const STARTUP_CHECK_DELAY: Duration = Duration::from_secs(2);
/// Minimum interval between `downloading` progress callbacks (unless >= 1% jump).
const PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(120);

/// Expected Windows x86_64 NSIS installer filename.
pub const WINDOWS_X86_64_ASSET: &str = "DMRun-Client-Setup-x86_64.exe";
/// Expected Linux x86_64 universal self-extracting installer filename.
pub const LINUX_X86_64_ASSET: &str = "dmrun-client-linux-x86_64-installer.run";

/// Target OS/architecture descriptor used for deterministic artifact matching and tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetPlatform {
    pub os: &'static str,
    pub arch: &'static str,
}

impl TargetPlatform {
    pub const fn current() -> Self {
        Self {
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
        }
    }

    pub const fn windows_x86_64() -> Self {
        Self {
            os: "windows",
            arch: "x86_64",
        }
    }

    pub const fn linux_x86_64() -> Self {
        Self {
            os: "linux",
            arch: "x86_64",
        }
    }

    pub fn expected_asset_name(self) -> Option<&'static str> {
        match (self.os, self.arch) {
            ("windows", "x86_64") => Some(WINDOWS_X86_64_ASSET),
            ("linux", "x86_64") => Some(LINUX_X86_64_ASSET),
            _ => None,
        }
    }
}

/// Lifecycle state reported over `UiBridge` as `{"t": "updater_state", ...}`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdaterStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    Verifying,
    Installing,
    Error,
}

/// Outbound `updater_state` JSON wire payload synchronized with `client/src/native-bridge.ts`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdaterStatePayload {
    pub t: String,
    pub status: UpdaterStatus,
    pub current_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_notes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress_pct: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub downloaded_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_delta: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub full_total_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl UpdaterStatePayload {
    pub fn idle(current_version: impl Into<String>) -> Self {
        Self {
            t: "updater_state".to_string(),
            status: UpdaterStatus::Idle,
            current_version: current_version.into(),
            latest_version: None,
            release_notes: None,
            download_url: None,
            asset_name: None,
            progress_pct: None,
            downloaded_bytes: None,
            total_bytes: None,
            is_delta: None,
            full_total_bytes: None,
            update_mode: None,
            error: None,
        }
    }

    pub fn checking(current_version: impl Into<String>) -> Self {
        Self {
            status: UpdaterStatus::Checking,
            ..Self::idle(current_version)
        }
    }

    pub fn up_to_date(
        current_version: impl Into<String>,
        latest_version: impl Into<String>,
        release_notes: Option<String>,
    ) -> Self {
        Self {
            status: UpdaterStatus::UpToDate,
            latest_version: Some(latest_version.into()),
            release_notes,
            ..Self::idle(current_version)
        }
    }

    pub fn available(current_version: impl Into<String>, candidate: &UpdateCandidate) -> Self {
        let (download_url, asset_name, total_bytes, is_delta, full_total_bytes, update_mode) =
            candidate_transfer_fields(candidate, candidate.delta.is_some());
        Self {
            status: UpdaterStatus::Available,
            latest_version: Some(candidate.version.clone()),
            release_notes: candidate.release_notes.clone(),
            download_url: Some(download_url),
            asset_name: Some(asset_name),
            total_bytes,
            is_delta,
            full_total_bytes,
            update_mode,
            ..Self::idle(current_version)
        }
    }

    pub fn downloading(
        current_version: impl Into<String>,
        candidate: &UpdateCandidate,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    ) -> Self {
        Self::downloading_for_mode(
            current_version,
            candidate,
            downloaded_bytes,
            total_bytes,
            candidate.delta.is_some(),
        )
    }

    pub fn downloading_for_mode(
        current_version: impl Into<String>,
        candidate: &UpdateCandidate,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
        use_delta: bool,
    ) -> Self {
        let (download_url, asset_name, default_total, is_delta, full_total_bytes, update_mode) =
            candidate_transfer_fields(candidate, use_delta);
        let resolved_total = total_bytes.filter(|&n| n > 0).or(default_total);
        let pct = match resolved_total {
            Some(total) if total > 0 => {
                let raw = ((downloaded_bytes as f64) / (total as f64) * 100.0).clamp(0.0, 100.0);
                ((raw * 10.0).round() / 10.0) as f32
            }
            _ => 0.0,
        };
        Self {
            status: UpdaterStatus::Downloading,
            latest_version: Some(candidate.version.clone()),
            release_notes: candidate.release_notes.clone(),
            download_url: Some(download_url),
            asset_name: Some(asset_name),
            progress_pct: Some(pct),
            downloaded_bytes: Some(downloaded_bytes),
            total_bytes: resolved_total,
            is_delta,
            full_total_bytes,
            update_mode,
            ..Self::idle(current_version)
        }
    }

    pub fn verifying(
        current_version: impl Into<String>,
        candidate: &UpdateCandidate,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    ) -> Self {
        Self::verifying_for_mode(
            current_version,
            candidate,
            downloaded_bytes,
            total_bytes,
            candidate.delta.is_some(),
        )
    }

    pub fn verifying_for_mode(
        current_version: impl Into<String>,
        candidate: &UpdateCandidate,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
        use_delta: bool,
    ) -> Self {
        let (download_url, asset_name, default_total, is_delta, full_total_bytes, update_mode) =
            candidate_transfer_fields(candidate, use_delta);
        let resolved_total = total_bytes
            .filter(|&n| n > 0)
            .or(default_total)
            .or(Some(downloaded_bytes));
        Self {
            status: UpdaterStatus::Verifying,
            latest_version: Some(candidate.version.clone()),
            release_notes: candidate.release_notes.clone(),
            download_url: Some(download_url),
            asset_name: Some(asset_name),
            progress_pct: Some(100.0),
            downloaded_bytes: Some(downloaded_bytes),
            total_bytes: resolved_total,
            is_delta,
            full_total_bytes,
            update_mode,
            ..Self::idle(current_version)
        }
    }

    pub fn installing(current_version: impl Into<String>, candidate: &UpdateCandidate) -> Self {
        Self::installing_for_mode(current_version, candidate, candidate.delta.is_some())
    }

    pub fn installing_for_mode(
        current_version: impl Into<String>,
        candidate: &UpdateCandidate,
        use_delta: bool,
    ) -> Self {
        let (download_url, asset_name, total_bytes, is_delta, full_total_bytes, update_mode) =
            candidate_transfer_fields(candidate, use_delta);
        Self {
            status: UpdaterStatus::Installing,
            latest_version: Some(candidate.version.clone()),
            release_notes: candidate.release_notes.clone(),
            download_url: Some(download_url),
            asset_name: Some(asset_name),
            progress_pct: Some(100.0),
            total_bytes,
            is_delta,
            full_total_bytes,
            update_mode,
            ..Self::idle(current_version)
        }
    }

    pub fn error(
        current_version: impl Into<String>,
        candidate: Option<&UpdateCandidate>,
        message: impl Into<String>,
    ) -> Self {
        let mut base = Self::idle(current_version);
        base.status = UpdaterStatus::Error;
        base.error = Some(message.into());
        if let Some(c) = candidate {
            let (download_url, asset_name, total_bytes, is_delta, full_total_bytes, update_mode) =
                candidate_transfer_fields(c, c.delta.is_some());
            base.latest_version = Some(c.version.clone());
            base.release_notes = c.release_notes.clone();
            base.download_url = Some(download_url);
            base.asset_name = Some(asset_name);
            base.total_bytes = total_bytes;
            base.is_delta = is_delta;
            base.full_total_bytes = full_total_bytes;
            base.update_mode = update_mode;
        }
        base
    }
}

fn candidate_transfer_fields(
    candidate: &UpdateCandidate,
    use_delta: bool,
) -> (
    String,
    String,
    Option<u64>,
    Option<bool>,
    Option<u64>,
    Option<String>,
) {
    if use_delta {
        if let Some(delta) = candidate.delta.as_ref() {
            return (
                delta.download_url.clone(),
                delta.filename.clone(),
                (delta.size_bytes > 0).then_some(delta.size_bytes),
                Some(true),
                (candidate.total_bytes > 0).then_some(candidate.total_bytes),
                Some("delta".to_string()),
            );
        }
    }
    (
        candidate.download_url.clone(),
        candidate.asset_name.clone(),
        (candidate.total_bytes > 0).then_some(candidate.total_bytes),
        None,
        None,
        None,
    )
}

/// Parsed Semantic Version (`major.minor.patch[-prerelease]`, build metadata ignored for ordering).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Vec<PreIdent>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreIdent {
    Numeric(u64),
    AlphaNum(String),
}

impl Ord for PreIdent {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Numeric(a), Self::Numeric(b)) => a.cmp(b),
            // SemVer 2.0.0 §11.4.3: numeric identifiers always have lower precedence than non-numeric.
            (Self::Numeric(_), Self::AlphaNum(_)) => Ordering::Less,
            (Self::AlphaNum(_), Self::Numeric(_)) => Ordering::Greater,
            (Self::AlphaNum(a), Self::AlphaNum(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PreIdent {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                // SemVer 2.0.0 §11.3: a pre-release version has lower precedence than a normal version.
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => {
                    for (a, b) in self.pre.iter().zip(other.pre.iter()) {
                        let ord = a.cmp(b);
                        if ord != Ordering::Equal {
                            return ord;
                        }
                    }
                    self.pre.len().cmp(&other.pre.len())
                }
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Parse a SemVer string (ignoring leading `v`/`V` and ignoring `+build` metadata).
pub fn parse_semver(raw: &str) -> Result<SemVer, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Empty version string".to_string());
    }
    let no_v = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    // Strip build metadata (`+...`) per SemVer 2.0.0.
    let without_build = no_v.split_once('+').map_or(no_v, |(before, _)| before);
    let (core_str, pre_str) = match without_build.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (without_build, None),
    };

    let parts: Vec<&str> = core_str.split('.').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return Err(format!("Invalid semver '{raw}': expected major.minor[.patch]"));
    }
    let major = parts[0]
        .parse::<u64>()
        .map_err(|_| format!("Invalid major version in '{raw}'"))?;
    let minor = parts[1]
        .parse::<u64>()
        .map_err(|_| format!("Invalid minor version in '{raw}'"))?;
    let patch = if parts.len() == 3 {
        parts[2]
            .parse::<u64>()
            .map_err(|_| format!("Invalid patch version in '{raw}'"))?
    } else {
        0
    };

    let mut pre = Vec::new();
    if let Some(pre_raw) = pre_str {
        if pre_raw.is_empty() {
            return Err(format!("Empty prerelease tag in '{raw}'"));
        }
        for ident in pre_raw.split('.') {
            if ident.is_empty() {
                return Err(format!("Empty prerelease identifier in '{raw}'"));
            }
            if ident.bytes().all(|b| b.is_ascii_digit()) {
                let n = ident
                    .parse::<u64>()
                    .map_err(|_| format!("Overflow in prerelease number '{ident}'"))?;
                pre.push(PreIdent::Numeric(n));
            } else {
                pre.push(PreIdent::AlphaNum(ident.to_string()));
            }
        }
    }

    Ok(SemVer {
        major,
        minor,
        patch,
        pre,
    })
}

/// Returns `true` strictly when `latest` is a newer SemVer than `current`.
pub fn is_newer_version(current: &str, latest: &str) -> Result<bool, String> {
    let cur = parse_semver(current)?;
    let lat = parse_semver(latest)?;
    Ok(lat > cur)
}

/// Normalized release artifact parsed from `/api/v1/releases`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseArtifact {
    pub id: String,
    pub platform: String,
    pub arch: String,
    pub format: String,
    pub filename: String,
    pub sha256: Option<String>,
    pub size_bytes: u64,
    pub url: Option<String>,
    pub cn_url: Option<String>,
    pub global_url: Option<String>,
}

/// Normalized incremental binary delta entry parsed from `/api/v1/releases`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseDelta {
    pub platform: String,
    pub arch: String,
    pub from_version: String,
    pub from_sha256: String,
    pub to_sha256: String,
    pub patch_sha256: String,
    pub size_bytes: u64,
    pub filename: String,
    pub url: Option<String>,
    pub cn_url: Option<String>,
    pub global_url: Option<String>,
    pub format: String,
}

/// Detached Ed25519 `dmrrel1` signature block embedded in `/api/v1/releases` manifests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestSignature {
    pub alg: String,
    pub schema: String,
    pub iss: String,
    pub kid: String,
    pub sig: String,
}

/// Normalized release manifest parsed from `/api/v1/releases`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseManifest {
    pub version: String,
    pub published_at: Option<String>,
    pub release_notes: Option<String>,
    pub default_mirror: Option<String>,
    pub cn_base_url: Option<String>,
    pub global_base_url: Option<String>,
    pub artifacts: Vec<ReleaseArtifact>,
    pub deltas: Vec<ReleaseDelta>,
    pub checksums_urls: Vec<String>,
    pub signature: Option<ManifestSignature>,
}

/// Resolved incremental delta candidate verified against the currently running executable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeltaCandidate {
    pub from_version: String,
    pub from_sha256: String,
    pub to_sha256: String,
    pub patch_sha256: String,
    pub filename: String,
    pub download_url: String,
    pub fallback_urls: Vec<String>,
    pub size_bytes: u64,
    pub format: String,
}

/// Resolved update candidate ready for streaming download, SHA-256 verification, and install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateCandidate {
    pub version: String,
    pub asset_name: String,
    pub download_url: String,
    pub fallback_urls: Vec<String>,
    pub sha256: Option<String>,
    pub checksums_urls: Vec<String>,
    pub total_bytes: u64,
    pub release_notes: Option<String>,
    pub delta: Option<DeltaCandidate>,
}

/// Outcome of checking `/api/v1/releases`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckOutcome {
    UpToDate {
        current_version: String,
        latest_version: String,
        release_notes: Option<String>,
    },
    Available(UpdateCandidate),
}

/// Derive ordered `/api/v1/releases` endpoints from configured `directory_mirrors`.
///
/// Maps configured directory mirrors (including legacy `hub.dmrun.org`) onto
/// unified `/api/v1/releases` endpoints, always keeping the canonical global
/// endpoint as a deduplicated fallback.
pub fn derive_release_endpoints(directory_mirrors: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut push_unique = |candidate: String| {
        if !candidate.is_empty()
            && !out
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(&candidate))
        {
            out.push(candidate);
        }
    };

    if let Ok(env_url) = std::env::var("DMRUN_RELEASES_URL") {
        let trimmed = env_url.trim();
        if is_allowed_http_url(trimmed) {
            push_unique(trimmed.to_string());
        }
    }

    for raw in directory_mirrors {
        if let Some(derived) = mirror_to_releases_url(raw) {
            push_unique(derived);
        }
    }

    push_unique(DEFAULT_GLOBAL_RELEASES_URL.to_string());
    out
}

fn mirror_to_releases_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    let parsed = url::Url::parse(&with_scheme).ok()?;
    if parsed.scheme() != "https" && parsed.scheme() != "http" {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    if host == "hub.dmrun.org" || host == "dl.dmrun.org" {
        return Some(DEFAULT_GLOBAL_RELEASES_URL.to_string());
    }
    let mut origin = format!("{}://{host}", parsed.scheme());
    if let Some(port) = parsed.port() {
        origin.push_str(&format!(":{port}"));
    }
    Some(format!("{origin}/api/v1/releases"))
}

fn is_loopback_host(host: Option<&str>) -> bool {
    host.is_some_and(|h| {
        h.eq_ignore_ascii_case("localhost") || h == "127.0.0.1" || h == "[::1]" || h == "::1"
    })
}

/// Validate that a URL is HTTPS (or loopback HTTP for local testing/dev).
pub fn is_allowed_http_url(raw: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw.trim()) else {
        return false;
    };
    match parsed.scheme() {
        "https" => parsed.host_str().is_some(),
        "http" => is_loopback_host(parsed.host_str()),
        _ => false,
    }
}

/// Returns `true` for the first-party DMRun release host (`dmrun.org`) and loopback
/// test hosts (`127.0.0.1`, `localhost`, `[::1]`, `::1`).
///
/// Third-party community mirrors return `false` and must present a valid Ed25519 `dmrrel1`
/// manifest signature unless `DMRUN_UPDATER_ALLOW_UNSIGNED_COMMUNITY_MIRRORS=1` is set.
pub fn is_first_party_release_endpoint(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url.trim()) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    host.eq_ignore_ascii_case("dmrun.org") || is_loopback_host(Some(host))
}

/// Convert a release endpoint URL (e.g. `https://mirror.example.com/api/v1/releases`)
/// into its origin's `/releases` binary download base (`https://mirror.example.com/releases`).
pub fn endpoint_to_releases_base(endpoint: &str) -> Option<String> {
    let trimmed = endpoint.trim();
    if !is_allowed_http_url(trimmed) {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    let mut origin = format!("{}://{host}", parsed.scheme());
    if let Some(port) = parsed.port() {
        origin.push_str(&format!(":{port}"));
    }
    Some(format!("{origin}/releases"))
}

fn hex_nibble(b: u8) -> Result<u8, String> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(format!("invalid hex character 0x{b:02x}")),
    }
}

/// Parse a 64-character hexadecimal Ed25519 public key into 32 raw bytes.
pub fn parse_ed25519_pubkey_hex(raw: &str) -> Result<[u8; 32], String> {
    let trimmed = raw.trim();
    if trimmed.len() != 64 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Ed25519 public key must be 64 hexadecimal characters".to_string());
    }
    let mut out = [0u8; 32];
    let bytes = trimmed.as_bytes();
    for i in 0..32 {
        let hi = hex_nibble(bytes[i * 2])?;
        let lo = hex_nibble(bytes[i * 2 + 1])?;
        out[i] = (hi << 4) | lo;
    }
    Ok(out)
}

/// Return the active 32-byte Ed25519 release-manifest verification key.
///
/// Reads optional `DMRUN_UPDATER_PUBKEY_HEX` for deterministic tests or self-hosted deployments,
/// defaulting to [`DMRUN_CANONICAL_PUBKEY_HEX`].
pub fn active_release_pubkey_bytes() -> Result<[u8; 32], String> {
    if let Ok(override_hex) = std::env::var("DMRUN_UPDATER_PUBKEY_HEX") {
        let trimmed = override_hex.trim();
        if !trimmed.is_empty() {
            return parse_ed25519_pubkey_hex(trimmed)
                .map_err(|e| format!("Invalid DMRUN_UPDATER_PUBKEY_HEX: {e}"));
        }
    }
    parse_ed25519_pubkey_hex(DMRUN_CANONICAL_PUBKEY_HEX)
}

/// Strict RFC 4648 §5 unpadded base64url decoder (`[A-Za-z0-9\-_]`).
/// Rejects padding characters, non-canonical trailing bits, and invalid lengths.
fn decode_base64url_nopad(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let rem = bytes.len() % 4;
    if rem == 1 {
        return None;
    }
    let val = |b: u8| -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'-' => Some(62),
            b'_' => Some(63),
            _ => None,
        }
    };
    let full_groups = bytes.len() / 4;
    let out_len = full_groups * 3
        + match rem {
            0 => 0,
            2 => 1,
            3 => 2,
            _ => unreachable!(),
        };
    let mut out = Vec::with_capacity(out_len);
    for chunk in bytes[..full_groups * 4].chunks_exact(4) {
        let (a, b, c, d) = (
            val(chunk[0])?,
            val(chunk[1])?,
            val(chunk[2])?,
            val(chunk[3])?,
        );
        out.push((a << 2) | (b >> 4));
        out.push((b << 4) | (c >> 2));
        out.push((c << 6) | d);
    }
    let tail = &bytes[full_groups * 4..];
    match rem {
        0 => {}
        2 => {
            let (a, b) = (val(tail[0])?, val(tail[1])?);
            if b & 0x0f != 0 {
                return None;
            }
            out.push((a << 2) | (b >> 4));
        }
        3 => {
            let (a, b, c) = (val(tail[0])?, val(tail[1])?, val(tail[2])?);
            if c & 0x03 != 0 {
                return None;
            }
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
        }
        _ => unreachable!(),
    }
    Some(out)
}

fn exact_sha256_hex_lower(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(trimmed.to_ascii_lowercase())
    } else {
        None
    }
}

/// Build the canonical `dmrrel1` Ed25519 signing input for a [`ReleaseManifest`].
///
/// Format (matches `services/cf-hub/src/crypto.ts` byte-for-byte):
/// - Line 1: `dmrrel1`
/// - Line 2: `iss={iss}`
/// - Line 3: `version={manifest.version}`
/// - Next lines: all `manifest.artifacts` with a valid 64-char hex `sha256` (lowercase),
///   sorted lexicographically by ASCII byte order of `filename` (`a.filename.cmp(&b.filename)`):
///   `artifact={filename}|{sha256}|{size_bytes}`
/// - Next lines: all `manifest.deltas` with a valid 64-char hex `patch_sha256` (lowercase),
///   sorted lexicographically by ASCII byte order of `filename` (`a.filename.cmp(&b.filename)`):
///   `delta={filename}|{from_sha256}|{to_sha256}|{patch_sha256}|{size_bytes}`
/// - Joined with `"\n"` (no trailing newline).
pub fn build_canonical_release_signing_input(manifest: &ReleaseManifest, iss: &str) -> String {
    let mut lines = Vec::with_capacity(3 + manifest.artifacts.len() + manifest.deltas.len());
    lines.push("dmrrel1".to_string());
    lines.push(format!("iss={}", iss.trim()));
    lines.push(format!("version={}", manifest.version.trim()));

    let mut artifacts: Vec<(&str, String, u64)> = manifest
        .artifacts
        .iter()
        .filter_map(|a| {
            let filename = a.filename.trim();
            if filename.is_empty() {
                return None;
            }
            let sha = a.sha256.as_deref().and_then(exact_sha256_hex_lower)?;
            Some((filename, sha, a.size_bytes))
        })
        .collect();
    artifacts.sort_by(|a, b| a.0.cmp(b.0));
    for (filename, sha256, size_bytes) in artifacts {
        lines.push(format!("artifact={filename}|{sha256}|{size_bytes}"));
    }

    let mut seen_deltas = std::collections::HashSet::new();
    let mut deltas: Vec<(&str, String, String, String, u64)> = manifest
        .deltas
        .iter()
        .filter_map(|d| {
            let filename = d.filename.trim();
            if filename.is_empty() {
                return None;
            }
            let patch_sha = exact_sha256_hex_lower(&d.patch_sha256)?;
            let from_sha = d.from_sha256.trim().to_ascii_lowercase();
            let to_sha = d.to_sha256.trim().to_ascii_lowercase();
            let dedupe_key = format!("{filename}|{from_sha}|{to_sha}|{patch_sha}|{}", d.size_bytes);
            if !seen_deltas.insert(dedupe_key) {
                return None;
            }
            Some((filename, from_sha, to_sha, patch_sha, d.size_bytes))
        })
        .collect();
    deltas.sort_by(|a, b| a.0.cmp(b.0));
    for (filename, from_sha256, to_sha256, patch_sha256, size_bytes) in deltas {
        lines.push(format!(
            "delta={filename}|{from_sha256}|{to_sha256}|{patch_sha256}|{size_bytes}"
        ));
    }

    lines.join("\n")
}

/// Verify the detached Ed25519 `dmrrel1` signature attached to a parsed [`ReleaseManifest`].
pub fn verify_manifest_signature(
    manifest: &ReleaseManifest,
    pubkey_bytes: &[u8; 32],
) -> Result<(), String> {
    let sig = manifest
        .signature
        .as_ref()
        .ok_or_else(|| "release manifest has no signature".to_string())?;
    if sig.alg != "Ed25519" {
        return Err(format!(
            "unsupported release manifest signature algorithm '{}'",
            sig.alg
        ));
    }
    if sig.schema != "dmrrel1" {
        return Err(format!(
            "unsupported release manifest signature schema '{}'",
            sig.schema
        ));
    }
    let iss = sig.iss.trim();
    if iss.is_empty() {
        return Err("release manifest signature missing issuer".to_string());
    }
    if sig.kid.trim().is_empty() {
        return Err("release manifest signature missing key id".to_string());
    }
    if parse_ed25519_pubkey_hex(DMRUN_CANONICAL_PUBKEY_HEX)
        .is_ok_and(|canonical| canonical == *pubkey_bytes)
        && iss != DMRUN_CANONICAL_ISSUER
    {
        return Err(format!(
            "release manifest signature issuer mismatch: expected '{DMRUN_CANONICAL_ISSUER}', got '{iss}'"
        ));
    }
    let sig_bytes = decode_base64url_nopad(&sig.sig)
        .ok_or_else(|| "invalid unpadded base64url release manifest signature".to_string())?;
    if sig_bytes.len() != 64 {
        return Err(format!(
            "invalid Ed25519 signature length: expected 64 bytes, got {}",
            sig_bytes.len()
        ));
    }
    let signing_input = build_canonical_release_signing_input(manifest, iss);
    let verifier = UnparsedPublicKey::new(&ED25519, pubkey_bytes);
    verifier
        .verify(signing_input.as_bytes(), &sig_bytes)
        .map_err(|_| "invalid release manifest signature".to_string())
}

/// Enforce Ed25519 manifest signature policy for a release endpoint URL.
///
/// - Any manifest containing a `signature` object must cryptographically verify against
///   `pubkey_bytes`; tampering fails with `"invalid release manifest signature"`.
/// - Unsigned manifests are rejected on third-party community mirrors unless
///   `allow_unsigned_community` is explicitly enabled.
pub fn validate_manifest_for_endpoint(
    endpoint: &str,
    manifest: &ReleaseManifest,
    pubkey_bytes: &[u8; 32],
    allow_unsigned_community: bool,
) -> Result<(), String> {
    if manifest.signature.is_some() {
        verify_manifest_signature(manifest, pubkey_bytes).map_err(|detail| {
            tracing::warn!(
                "Rejecting release manifest from {endpoint}: invalid release manifest signature ({detail})"
            );
            "invalid release manifest signature".to_string()
        })
    } else if !is_first_party_release_endpoint(endpoint) && !allow_unsigned_community {
        tracing::warn!(
            "Rejecting unsigned release manifest from third-party mirror {endpoint}"
        );
        Err("unsigned community mirror release manifest rejected".to_string())
    } else {
        Ok(())
    }
}

/// Validate a 64-character hexadecimal SHA-256 string (with optional `sha256:` prefix)
/// and normalize to lowercase.
pub fn normalize_sha256_hex(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let without_prefix = trimmed
        .strip_prefix("sha256:")
        .or_else(|| trimmed.strip_prefix("SHA256:"))
        .map(str::trim)
        .unwrap_or(trimmed);
    if without_prefix.len() == 64 && without_prefix.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(without_prefix.to_ascii_lowercase())
    } else {
        None
    }
}

/// Validate an artifact filename so path traversal is impossible.
pub fn is_safe_asset_filename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 160
        && name != "."
        && name != ".."
        && !name.contains("..")
        && !name.contains('/')
        && !name.contains('\\')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn extract_mirror_base(mirror_val: Option<&Value>) -> Option<String> {
    let val = mirror_val?;
    if let Some(s) = val.as_str() {
        let trimmed = s.trim().trim_end_matches('/');
        return (!trimmed.is_empty()).then(|| trimmed.to_string());
    }
    let obj = val.as_object()?;
    for key in ["base_url", "baseUrl", "url"] {
        if let Some(s) = obj.get(key).and_then(Value::as_str) {
            let trimmed = s.trim().trim_end_matches('/');
            if !trimmed.is_empty() {
                if key == "baseUrl" && !trimmed.ends_with("/releases") && !trimmed.ends_with("/dl")
                {
                    return Some(format!("{trimmed}/releases"));
                }
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn join_base_and_file(base: &str, filename: &str) -> String {
    format!("{}/{}", base.trim_end_matches('/'), filename.trim_start_matches('/'))
}

/// Parse `/api/v1/releases` JSON payload into a normalized [`ReleaseManifest`].
pub fn parse_release_manifest(body: &Value) -> Result<ReleaseManifest, String> {
    let obj = body
        .as_object()
        .ok_or_else(|| "Release manifest must be a JSON object".to_string())?;

    let version_raw = obj
        .get("version")
        .or_else(|| obj.get("tag"))
        .or_else(|| obj.get("tag_name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Release manifest missing 'version'".to_string())?;
    // Verify the version parses as SemVer cleanly; keep normalized without leading `v`.
    let _ = parse_semver(version_raw)?;
    let version = version_raw
        .strip_prefix('v')
        .or_else(|| version_raw.strip_prefix('V'))
        .unwrap_or(version_raw)
        .to_string();

    let published_at = obj
        .get("published_at")
        .or_else(|| obj.get("publishedAt"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let release_notes = obj
        .get("release_notes")
        .or_else(|| obj.get("releaseNotes"))
        .or_else(|| obj.get("body"))
        .or_else(|| obj.get("notes"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let default_mirror = obj
        .get("default_mirror")
        .or_else(|| obj.get("defaultMirror"))
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| s == "cn" || s == "global");

    let mirrors_obj = obj.get("mirrors").and_then(Value::as_object);
    let cn_base_url = extract_mirror_base(mirrors_obj.and_then(|m| m.get("cn")));
    let global_base_url = extract_mirror_base(mirrors_obj.and_then(|m| m.get("global")));

    // Index any per-mirror `files[]` entries by lowercase filename to enrich/fallback artifacts.
    let mut mirror_files: HashMap<String, (Option<String>, Option<String>, Option<String>, u64, String)> =
        HashMap::new();
    for (mirror_key, is_cn) in [("cn", true), ("global", false)] {
        if let Some(files) = mirrors_obj
            .and_then(|m| m.get(mirror_key))
            .and_then(|v| v.get("files"))
            .and_then(Value::as_array)
        {
            for item in files {
                let Some(rec) = item.as_object() else {
                    continue;
                };
                let Some(fname) = rec
                    .get("filename")
                    .or_else(|| rec.get("name"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| is_safe_asset_filename(s))
                else {
                    continue;
                };
                let url = rec
                    .get("url")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| is_allowed_http_url(s))
                    .map(str::to_string);
                let sha = rec
                    .get("sha256")
                    .and_then(Value::as_str)
                    .and_then(normalize_sha256_hex);
                let size = rec
                    .get("size_bytes")
                    .or_else(|| rec.get("sizeBytes"))
                    .or_else(|| rec.get("size"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let os = rec
                    .get("os")
                    .or_else(|| rec.get("platform"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();

                let entry = mirror_files
                    .entry(fname.to_ascii_lowercase())
                    .or_insert_with(|| (None, None, None, 0, os.clone()));
                if is_cn {
                    if url.is_some() {
                        entry.0 = url;
                    }
                } else if url.is_some() {
                    entry.1 = url;
                }
                if entry.2.is_none() && sha.is_some() {
                    entry.2 = sha;
                }
                if entry.3 == 0 && size > 0 {
                    entry.3 = size;
                }
                if entry.4.is_empty() && !os.is_empty() {
                    entry.4 = os;
                }
            }
        }
    }

    let mut artifacts = Vec::new();
    let mut checksums_urls = Vec::new();
    let mut push_checksum_url = |u: &str| {
        if is_allowed_http_url(u) && !checksums_urls.iter().any(|x: &String| x == u) {
            checksums_urls.push(u.to_string());
        }
    };

    if let Some(arr) = obj.get("artifacts").and_then(Value::as_array) {
        for item in arr {
            let Some(rec) = item.as_object() else {
                continue;
            };
            let Some(filename) = rec
                .get("filename")
                .or_else(|| rec.get("name"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| is_safe_asset_filename(s))
            else {
                continue;
            };
            let urls_obj = rec.get("urls").and_then(Value::as_object);
            let direct_url = rec
                .get("url")
                .or_else(|| rec.get("browser_download_url"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| is_allowed_http_url(s))
                .map(str::to_string);
            let mut cn_url = urls_obj
                .and_then(|u| u.get("cn"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| is_allowed_http_url(s))
                .map(str::to_string);
            let mut global_url = urls_obj
                .and_then(|u| u.get("global"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| is_allowed_http_url(s))
                .map(str::to_string);

            let lower_fname = filename.to_ascii_lowercase();
            let mut sha256 = rec
                .get("sha256")
                .and_then(Value::as_str)
                .and_then(normalize_sha256_hex);
            let mut size_bytes = rec
                .get("size_bytes")
                .or_else(|| rec.get("sizeBytes"))
                .or_else(|| rec.get("size"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let mut platform = rec
                .get("platform")
                .or_else(|| rec.get("os"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();

            if let Some((mf_cn, mf_gl, mf_sha, mf_size, mf_os)) = mirror_files.get(&lower_fname) {
                if cn_url.is_none() {
                    cn_url = mf_cn.clone();
                }
                if global_url.is_none() {
                    global_url = mf_gl.clone();
                }
                if sha256.is_none() {
                    sha256 = mf_sha.clone();
                }
                if size_bytes == 0 {
                    size_bytes = *mf_size;
                }
                if platform.is_empty() {
                    platform = mf_os.clone();
                }
            }

            if cn_url.is_none() {
                if let Some(base) = cn_base_url.as_deref() {
                    let synthesized = join_base_and_file(base, filename);
                    if is_allowed_http_url(&synthesized) {
                        cn_url = Some(synthesized);
                    }
                }
            }
            if global_url.is_none() {
                if let Some(base) = global_base_url.as_deref() {
                    let synthesized = join_base_and_file(base, filename);
                    if is_allowed_http_url(&synthesized) {
                        global_url = Some(synthesized);
                    }
                }
            }

            if lower_fname == "sha256sums"
                || lower_fname == "sha256sums.txt"
                || lower_fname.ends_with(".sha256")
            {
                if let Some(u) = cn_url.as_deref() {
                    push_checksum_url(u);
                }
                if let Some(u) = global_url.as_deref() {
                    push_checksum_url(u);
                }
                if let Some(u) = direct_url.as_deref() {
                    push_checksum_url(u);
                }
            }

            let id = rec
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or(filename)
                .trim()
                .to_string();
            let arch = rec
                .get("arch")
                .and_then(Value::as_str)
                .unwrap_or("x86_64")
                .trim()
                .to_ascii_lowercase();
            let format = rec
                .get("format")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_ascii_lowercase())
                .unwrap_or_else(|| infer_format_from_filename(filename));

            let resolved_platform = if platform.is_empty() {
                infer_platform_from_filename(filename)
            } else {
                platform
            };
            artifacts.push(ReleaseArtifact {
                id,
                platform: resolved_platform.clone(),
                arch: arch.clone(),
                format,
                filename: filename.to_string(),
                sha256,
                size_bytes,
                url: direct_url,
                cn_url,
                global_url,
            });
        }
    }

    // Fallback: if `artifacts[]` was empty, synthesize from `mirrors.{cn,global}.files[]`.
    if artifacts.is_empty() && !mirror_files.is_empty() {
        for (lower_fname, (cn_url, global_url, sha256, size_bytes, os)) in mirror_files {
            // Recover original filename casing from URL leaf when available.
            let filename = cn_url
                .as_deref()
                .or(global_url.as_deref())
                .and_then(|u| u.rsplit('/').next())
                .filter(|s| is_safe_asset_filename(s))
                .map(str::to_string)
                .unwrap_or(lower_fname);
            let platform = if os.is_empty() {
                infer_platform_from_filename(&filename)
            } else {
                os
            };
            artifacts.push(ReleaseArtifact {
                id: filename.clone(),
                platform,
                arch: "x86_64".to_string(),
                format: infer_format_from_filename(&filename),
                filename,
                sha256,
                size_bytes,
                url: cn_url.clone().or_else(|| global_url.clone()),
                cn_url,
                global_url,
            });
        }
    }

    let deltas = parse_manifest_deltas(
        obj,
        cn_base_url.as_deref(),
        global_base_url.as_deref(),
    );

    let signature = match obj.get("signature") {
        None | Some(Value::Null) => None,
        Some(Value::Object(sig_obj)) => Some(ManifestSignature {
            alg: sig_obj
                .get("alg")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("")
                .to_string(),
            schema: sig_obj
                .get("schema")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("")
                .to_string(),
            iss: sig_obj
                .get("iss")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("")
                .to_string(),
            kid: sig_obj
                .get("kid")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("")
                .to_string(),
            sig: sig_obj
                .get("sig")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("")
                .to_string(),
        }),
        Some(_) => {
            return Err("Release manifest 'signature' must be a JSON object".to_string());
        }
    };

    Ok(ReleaseManifest {
        version,
        published_at,
        release_notes,
        default_mirror,
        cn_base_url,
        global_base_url,
        artifacts,
        deltas,
        checksums_urls,
        signature,
    })
}

fn extract_filename_from_url(raw: &str) -> Option<String> {
    let parsed = url::Url::parse(raw.trim()).ok()?;
    let leaf = parsed.path_segments()?.next_back()?;
    is_safe_asset_filename(leaf).then(|| leaf.to_string())
}

fn parse_platform_key_hint(key: &str) -> (Option<String>, Option<String>) {
    let lower = key.trim().to_ascii_lowercase();
    let mut parts = lower.splitn(2, '-');
    let p = parts.next().filter(|s| !s.is_empty()).map(str::to_string);
    let a = parts.next().filter(|s| !s.is_empty()).map(|s| {
        if s == "amd64" {
            "x86_64".to_string()
        } else {
            s.to_string()
        }
    });
    (p, a)
}

fn parse_single_delta(
    rec: &serde_json::Map<String, Value>,
    hint_platform: Option<&str>,
    hint_arch: Option<&str>,
    cn_base_url: Option<&str>,
    global_base_url: Option<&str>,
) -> Option<ReleaseDelta> {
    let urls_obj = rec.get("urls").and_then(Value::as_object);
    let direct_url = rec
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| is_allowed_http_url(s))
        .map(str::to_string);
    let mut cn_url = urls_obj
        .and_then(|u| u.get("cn"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| is_allowed_http_url(s))
        .map(str::to_string);
    let mut global_url = urls_obj
        .and_then(|u| u.get("global"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| is_allowed_http_url(s))
        .map(str::to_string);

    let filename = rec
        .get("filename")
        .or_else(|| rec.get("name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| is_safe_asset_filename(s))
        .map(str::to_string)
        .or_else(|| direct_url.as_deref().and_then(extract_filename_from_url))
        .or_else(|| cn_url.as_deref().and_then(extract_filename_from_url))
        .or_else(|| global_url.as_deref().and_then(extract_filename_from_url))?;

    let from_sha256 = rec
        .get("from_sha256")
        .or_else(|| rec.get("fromSha256"))
        .and_then(Value::as_str)
        .and_then(normalize_sha256_hex)?;
    let to_sha256 = rec
        .get("to_sha256")
        .or_else(|| rec.get("toSha256"))
        .and_then(Value::as_str)
        .and_then(normalize_sha256_hex)?;
    let patch_sha256 = rec
        .get("patch_sha256")
        .or_else(|| rec.get("patchSha256"))
        .and_then(Value::as_str)
        .and_then(normalize_sha256_hex)?;

    let from_version = rec
        .get("from_version")
        .or_else(|| rec.get("fromVersion"))
        .and_then(Value::as_str)
        .map(str::trim)
        .map(|s| s.strip_prefix('v').or_else(|| s.strip_prefix('V')).unwrap_or(s))
        .unwrap_or("")
        .to_string();

    let size_bytes = rec
        .get("size")
        .or_else(|| rec.get("size_bytes"))
        .or_else(|| rec.get("sizeBytes"))
        .and_then(Value::as_u64)
        .unwrap_or(0);

    let format = rec
        .get("format")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(crate::delta_update::PATCH_FORMAT_ID)
        .to_ascii_lowercase();

    let raw_plat = rec
        .get("platform")
        .or_else(|| rec.get("os"))
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .or_else(|| hint_platform.map(|s| s.trim().to_ascii_lowercase()))
        .unwrap_or_else(|| infer_platform_from_filename(&filename));

    let platform = match raw_plat.as_str() {
        "win" | "win32" | "win64" => "windows".to_string(),
        "darwin" => "macos".to_string(),
        other => other.to_string(),
    };

    let arch = rec
        .get("arch")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .or_else(|| hint_arch.map(|s| s.trim().to_ascii_lowercase()))
        .unwrap_or_else(|| {
            let lower = filename.to_ascii_lowercase();
            if lower.contains("arm64") || lower.contains("aarch64") {
                "arm64".to_string()
            } else {
                "x86_64".to_string()
            }
        });

    if cn_url.is_none() {
        if let Some(base) = cn_base_url {
            let synth = join_base_and_file(base, &filename);
            if is_allowed_http_url(&synth) {
                cn_url = Some(synth);
            }
        }
    }
    if global_url.is_none() {
        if let Some(base) = global_base_url {
            let synth = join_base_and_file(base, &filename);
            if is_allowed_http_url(&synth) {
                global_url = Some(synth);
            }
        }
    }

    Some(ReleaseDelta {
        platform,
        arch,
        from_version,
        from_sha256,
        to_sha256,
        patch_sha256,
        size_bytes,
        filename,
        url: direct_url,
        cn_url,
        global_url,
        format,
    })
}

fn parse_manifest_deltas(
    obj: &serde_json::Map<String, Value>,
    cn_base_url: Option<&str>,
    global_base_url: Option<&str>,
) -> Vec<ReleaseDelta> {
    let mut deltas: Vec<ReleaseDelta> = Vec::new();
    let mut push_unique = |d: ReleaseDelta| {
        if !deltas.iter().any(|existing| {
            existing.platform == d.platform
                && existing.arch == d.arch
                && existing.from_sha256 == d.from_sha256
                && existing.to_sha256 == d.to_sha256
                && existing.patch_sha256 == d.patch_sha256
        }) {
            deltas.push(d);
        }
    };

    // 1. `platforms["windows-x86_64"].deltas[]`, `platforms["linux-x86_64"].deltas[]`, etc.
    if let Some(platforms) = obj.get("platforms").and_then(Value::as_object) {
        for (plat_key, plat_val) in platforms {
            let (hint_plat, hint_arch) = parse_platform_key_hint(plat_key);
            if let Some(arr) = plat_val.get("deltas").and_then(Value::as_array) {
                for item in arr {
                    if let Some(rec) = item.as_object() {
                        if let Some(d) = parse_single_delta(
                            rec,
                            hint_plat.as_deref(),
                            hint_arch.as_deref(),
                            cn_base_url,
                            global_base_url,
                        ) {
                            push_unique(d);
                        }
                    }
                }
            }
        }
    }

    // 2. Top-level `deltas[]`
    if let Some(arr) = obj.get("deltas").and_then(Value::as_array) {
        for item in arr {
            if let Some(rec) = item.as_object() {
                if let Some(d) = parse_single_delta(rec, None, None, cn_base_url, global_base_url) {
                    push_unique(d);
                }
            }
        }
    }

    // 3. Per-artifact `artifacts[].deltas[]`
    if let Some(arr) = obj.get("artifacts").and_then(Value::as_array) {
        for art in arr {
            let Some(art_obj) = art.as_object() else {
                continue;
            };
            let hint_plat = art_obj
                .get("platform")
                .or_else(|| art_obj.get("os"))
                .and_then(Value::as_str);
            let hint_arch = art_obj.get("arch").and_then(Value::as_str);
            if let Some(d_arr) = art_obj.get("deltas").and_then(Value::as_array) {
                for item in d_arr {
                    if let Some(rec) = item.as_object() {
                        if let Some(d) = parse_single_delta(
                            rec,
                            hint_plat,
                            hint_arch,
                            cn_base_url,
                            global_base_url,
                        ) {
                            push_unique(d);
                        }
                    }
                }
            }
        }
    }

    deltas
}

fn infer_platform_from_filename(filename: &str) -> String {
    let lower = filename.to_ascii_lowercase();
    if lower.contains("windows") || lower.ends_with(".exe") || lower.ends_with(".msi") {
        "windows".to_string()
    } else if lower.contains("linux")
        || lower.ends_with(".run")
        || lower.ends_with(".deb")
        || lower.ends_with(".rpm")
        || lower.ends_with(".appimage")
    {
        "linux".to_string()
    } else if lower.contains("macos") || lower.contains("darwin") || lower.ends_with(".dmg") {
        "macos".to_string()
    } else {
        "other".to_string()
    }
}

fn infer_format_from_filename(filename: &str) -> String {
    let lower = filename.to_ascii_lowercase();
    if lower.ends_with(".tar.gz") {
        "tar.gz".to_string()
    } else {
        lower.rsplit('.').next().unwrap_or("bin").to_string()
    }
}

/// Match the installer artifact for `platform` from a parsed [`ReleaseManifest`].
pub fn match_platform_artifact(
    manifest: &ReleaseManifest,
    platform: TargetPlatform,
) -> Option<&ReleaseArtifact> {
    let expected = platform.expected_asset_name()?;

    // 1. Exact case-insensitive filename match (preferred).
    if let Some(hit) = manifest
        .artifacts
        .iter()
        .find(|a| a.filename.eq_ignore_ascii_case(expected))
    {
        return Some(hit);
    }

    // 2. Fallback by platform + arch + expected installer extension.
    let expected_ext = match platform.os {
        "windows" => ".exe",
        "linux" => ".run",
        _ => return None,
    };
    manifest.artifacts.iter().find(|a| {
        a.platform.eq_ignore_ascii_case(platform.os)
            && (a.arch.is_empty() || a.arch.eq_ignore_ascii_case(platform.arch))
            && a.filename.to_ascii_lowercase().ends_with(expected_ext)
    })
}

/// Resolve ordered download URLs for an artifact based on preferred mirror (`prefer_cn`).
pub fn resolve_artifact_download_urls(
    artifact: &ReleaseArtifact,
    manifest: &ReleaseManifest,
    prefer_cn: bool,
) -> Vec<String> {
    let mut urls = Vec::new();
    let mut push_unique = |u: Option<&str>| {
        if let Some(raw) = u {
            let trimmed = raw.trim();
            if is_allowed_http_url(trimmed) && !urls.iter().any(|x: &String| x == trimmed) {
                urls.push(trimmed.to_string());
            }
        }
    };

    let cn_synth = manifest
        .cn_base_url
        .as_deref()
        .map(|b| join_base_and_file(b, &artifact.filename));
    let global_synth = manifest
        .global_base_url
        .as_deref()
        .map(|b| join_base_and_file(b, &artifact.filename));

    if prefer_cn {
        push_unique(artifact.cn_url.as_deref());
        push_unique(cn_synth.as_deref());
        push_unique(artifact.url.as_deref());
        push_unique(artifact.global_url.as_deref());
        push_unique(global_synth.as_deref());
    } else {
        push_unique(artifact.global_url.as_deref());
        push_unique(global_synth.as_deref());
        push_unique(artifact.url.as_deref());
        push_unique(artifact.cn_url.as_deref());
        push_unique(cn_synth.as_deref());
    }
    urls
}

/// Resolve ordered download URLs for an incremental delta entry based on `prefer_cn`.
pub fn resolve_delta_download_urls(
    delta: &ReleaseDelta,
    manifest: &ReleaseManifest,
    prefer_cn: bool,
) -> Vec<String> {
    let mut urls = Vec::new();
    let mut push_unique = |u: Option<&str>| {
        if let Some(raw) = u {
            let trimmed = raw.trim();
            if is_allowed_http_url(trimmed) && !urls.iter().any(|x: &String| x == trimmed) {
                urls.push(trimmed.to_string());
            }
        }
    };

    let cn_synth = manifest
        .cn_base_url
        .as_deref()
        .map(|b| join_base_and_file(b, &delta.filename));
    let global_synth = manifest
        .global_base_url
        .as_deref()
        .map(|b| join_base_and_file(b, &delta.filename));

    if prefer_cn {
        push_unique(delta.cn_url.as_deref());
        push_unique(cn_synth.as_deref());
        push_unique(delta.url.as_deref());
        push_unique(delta.global_url.as_deref());
        push_unique(global_synth.as_deref());
    } else {
        push_unique(delta.global_url.as_deref());
        push_unique(global_synth.as_deref());
        push_unique(delta.url.as_deref());
        push_unique(delta.cn_url.as_deref());
        push_unique(cn_synth.as_deref());
    }
    urls
}

fn push_unique_allowed_url(urls: &mut Vec<String>, candidate: String) {
    let trimmed = candidate.trim();
    if is_allowed_http_url(trimmed)
        && !urls
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(trimmed))
    {
        urls.push(trimmed.to_string());
    }
}

fn has_remote_https_url(urls: &[String]) -> bool {
    urls.iter().any(|u| {
        url::Url::parse(u)
            .ok()
            .is_some_and(|p| p.scheme() == "https" && !is_loopback_host(p.host_str()))
    })
}

/// Augment manifest-resolved download URLs with decentralized mirror failover bases.
///
/// Priority order:
/// 1. Responding `source_url`'s `<origin>/releases/<filename>` first (unless `source_url` is
///    the canonical `dmrun.org` endpoint and `prefer_cn` prefers the CN mirror first).
/// 2. `<origin>/releases/<filename>` for all other configured `endpoints` in order.
/// 3. Manifest-resolved `base_urls` (CN / Global / explicit artifact or delta URLs).
/// 4. Final canonical `https://dmrun.org/releases/<filename>` fallback whenever any URL is a
///    non-loopback HTTPS endpoint.
pub fn augment_mirror_download_urls(
    base_urls: Vec<String>,
    filename: &str,
    source_url: &str,
    endpoints: &[String],
    prefer_cn: bool,
) -> Vec<String> {
    let mut urls = Vec::new();

    let source_is_canonical_global = url::Url::parse(source_url.trim())
        .ok()
        .and_then(|u| u.host_str().map(|h| h.eq_ignore_ascii_case("dmrun.org")))
        .unwrap_or(false);

    if source_is_canonical_global && prefer_cn {
        for u in &base_urls {
            push_unique_allowed_url(&mut urls, u.clone());
        }
    } else if let Some(base) = endpoint_to_releases_base(source_url) {
        push_unique_allowed_url(&mut urls, join_base_and_file(&base, filename));
    }

    for ep in endpoints {
        if let Some(base) = endpoint_to_releases_base(ep) {
            push_unique_allowed_url(&mut urls, join_base_and_file(&base, filename));
        }
    }

    for u in &base_urls {
        push_unique_allowed_url(&mut urls, u.clone());
    }

    if has_remote_https_url(&urls) {
        if let Some(global_base) = endpoint_to_releases_base(DEFAULT_GLOBAL_RELEASES_URL) {
            push_unique_allowed_url(&mut urls, join_base_and_file(&global_base, filename));
        }
    }

    urls
}

/// Append `<origin>/releases/SHA256SUMS` from configured mirrors into `checksums_urls`
/// as deduplicated fallbacks.
pub fn augment_mirror_checksum_urls(
    base_checksums: Vec<String>,
    source_url: &str,
    endpoints: &[String],
) -> Vec<String> {
    let mut urls = Vec::new();

    for u in base_checksums {
        push_unique_allowed_url(&mut urls, u);
    }
    if let Some(base) = endpoint_to_releases_base(source_url) {
        push_unique_allowed_url(&mut urls, join_base_and_file(&base, "SHA256SUMS"));
    }
    for ep in endpoints {
        if let Some(base) = endpoint_to_releases_base(ep) {
            push_unique_allowed_url(&mut urls, join_base_and_file(&base, "SHA256SUMS"));
        }
    }
    if has_remote_https_url(&urls) {
        if let Some(global_base) = endpoint_to_releases_base(DEFAULT_GLOBAL_RELEASES_URL) {
            push_unique_allowed_url(&mut urls, join_base_and_file(&global_base, "SHA256SUMS"));
        }
    }
    urls
}

/// Match an applicable `dmrpatch-v1` delta entry whose `from_sha256` strictly matches
/// the currently running executable's SHA-256 digest and saves bandwidth over the full installer.
pub fn match_platform_delta(
    manifest: &ReleaseManifest,
    platform: TargetPlatform,
    current_exe_sha256: &str,
    full_total_bytes: u64,
    prefer_cn: bool,
) -> Option<DeltaCandidate> {
    match_platform_delta_inner(
        manifest,
        platform,
        current_exe_sha256,
        full_total_bytes,
        prefer_cn,
        None,
        &[],
    )
}

fn match_platform_delta_inner(
    manifest: &ReleaseManifest,
    platform: TargetPlatform,
    current_exe_sha256: &str,
    full_total_bytes: u64,
    prefer_cn: bool,
    source_url: Option<&str>,
    endpoints: &[String],
) -> Option<DeltaCandidate> {
    let current_norm = normalize_sha256_hex(current_exe_sha256)?;
    for delta in &manifest.deltas {
        if !delta.platform.eq_ignore_ascii_case(platform.os) {
            continue;
        }
        if !delta.arch.is_empty() && !delta.arch.eq_ignore_ascii_case(platform.arch) {
            continue;
        }
        if !delta
            .format
            .eq_ignore_ascii_case(crate::delta_update::PATCH_FORMAT_ID)
        {
            continue;
        }
        if delta.from_sha256 != current_norm {
            continue;
        }
        if delta.size_bytes == 0 || delta.size_bytes > crate::delta_update::MAX_DELTA_PATCH_BYTES {
            continue;
        }
        if full_total_bytes > 0 && delta.size_bytes >= full_total_bytes {
            continue;
        }
        let base_urls = resolve_delta_download_urls(delta, manifest, prefer_cn);
        let urls = match source_url {
            Some(src) => augment_mirror_download_urls(
                base_urls,
                &delta.filename,
                src,
                endpoints,
                prefer_cn,
            ),
            None => base_urls,
        };
        let Some((primary, rest)) = urls.split_first() else {
            continue;
        };
        return Some(DeltaCandidate {
            from_version: delta.from_version.clone(),
            from_sha256: delta.from_sha256.clone(),
            to_sha256: delta.to_sha256.clone(),
            patch_sha256: delta.patch_sha256.clone(),
            filename: delta.filename.clone(),
            download_url: primary.clone(),
            fallback_urls: rest.to_vec(),
            size_bytes: delta.size_bytes,
            format: delta.format.clone(),
        });
    }
    None
}

/// Check whether `current_exe` lives in a user-writable directory suitable for atomic
/// in-place binary replacement (rejects read-only AppImage mounts, system `/usr/bin`,
/// read-only `Program Files`, etc., so those installations seamlessly use the full installer).
pub fn can_self_replace_executable(current_exe: &Path) -> bool {
    if !current_exe.is_file() {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("APPIMAGE").is_some_and(|v| !v.is_empty()) {
            return false;
        }
        if current_exe.to_string_lossy().starts_with("/tmp/.mount_") {
            return false;
        }
    }
    let Some(parent) = current_exe.parent() else {
        return false;
    };
    let probe = parent.join(format!(
        ".dmrun-update-writecheck-{}.tmp",
        std::process::id()
    ));
    match File::create(&probe) {
        Ok(f) => {
            drop(f);
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// Normalize a URL to its lowercase `scheme://host[:port]` origin key for stale-mirror filtering.
fn url_origin_key(raw: &str) -> Option<String> {
    let parsed = url::Url::parse(raw.trim()).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    let mut origin = format!("{}://{host}", parsed.scheme().to_ascii_lowercase());
    if let Some(port) = parsed.port() {
        origin.push_str(&format!(":{port}"));
    }
    Some(origin)
}

/// Check whether `target_host` matches a comma/semicolon-separated proxy bypass list
/// (`NO_PROXY` or Windows `ProxyOverride`, supporting `<local>`, leading dots, and `*` wildcards).
fn proxy_bypass_matches(target_host: &str, bypass_list: &str) -> bool {
    let host = target_host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    if host.is_empty() {
        return true;
    }
    for raw_rule in bypass_list.split([',', ';']) {
        let rule = raw_rule.trim().to_ascii_lowercase();
        if rule.is_empty() {
            continue;
        }
        if rule == "*" {
            return true;
        }
        if rule == "<local>" {
            if !host.contains('.') {
                return true;
            }
            continue;
        }
        // Strip optional `:port` suffix from rules like `127.0.0.1:8080`.
        let rule_host = rule.split(':').next().unwrap_or(&rule);
        if rule_host == host {
            return true;
        }
        if let Some(suffix) = rule_host.strip_prefix("*.") {
            if host == suffix || host.ends_with(&format!(".{suffix}")) {
                return true;
            }
        } else if let Some(prefix) = rule_host.strip_suffix(".*") {
            if host.starts_with(&format!("{prefix}.")) {
                return true;
            }
        } else if let Some(suffix) = rule_host.strip_prefix('.') {
            if host == suffix || host.ends_with(&format!(".{suffix}")) {
                return true;
            }
        } else if rule_host.contains('*') {
            // Simple glob fallback (e.g. `192.168.*` or `*internal*`).
            let parts: Vec<&str> = rule_host.split('*').collect();
            let mut pos = 0usize;
            let mut ok = true;
            for (i, part) in parts.iter().enumerate() {
                if part.is_empty() {
                    continue;
                }
                if i == 0 {
                    if !host.starts_with(part) {
                        ok = false;
                        break;
                    }
                    pos = part.len();
                } else if i + 1 == parts.len() {
                    if !host[pos..].ends_with(part) {
                        ok = false;
                        break;
                    }
                } else if let Some(found) = host[pos..].find(part) {
                    pos += found + part.len();
                } else {
                    ok = false;
                    break;
                }
            }
            if ok {
                return true;
            }
        }
    }
    false
}

/// Normalize a single proxy host/URL entry (e.g. `"127.0.0.1:7890"` or `"http://127.0.0.1:7890"`)
/// into an HTTP proxy URL accepted by `ureq::Proxy::new`.
fn normalize_http_proxy_value(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some((scheme, _)) = trimmed.split_once("://") {
        let lower = scheme.to_ascii_lowercase();
        if lower == "http" || lower == "https" {
            return Some(trimmed.to_string());
        }
        // `ureq` is built without `socks-proxy`; skip pure socks:// entries cleanly.
        return None;
    }
    Some(format!("http://{trimmed}"))
}

/// Parse Windows `Internet Settings\ProxyServer` strings into an HTTP/HTTPS proxy URL for `scheme`.
///
/// Supports both:
/// - Bare shared proxy: `"127.0.0.1:7890"` (Clash / Mihomo / v2rayN mixed HTTP port)
/// - Per-protocol pairs: `"http=127.0.0.1:7890;https=127.0.0.1:7891;socks=127.0.0.1:7892"`
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_windows_proxy_server(proxy_server: &str, scheme: &str) -> Option<String> {
    let trimmed = proxy_server.trim();
    if trimmed.is_empty() {
        return None;
    }
    if !trimmed.contains('=') {
        return normalize_http_proxy_value(trimmed);
    }
    let want_https = scheme.eq_ignore_ascii_case("https");
    let mut https_val: Option<String> = None;
    let mut http_val: Option<String> = None;
    for entry in trimmed.split(';') {
        let entry = entry.trim();
        let Some((proto, addr)) = entry.split_once('=') else {
            continue;
        };
        let proto = proto.trim().to_ascii_lowercase();
        let addr = addr.trim();
        if addr.is_empty() {
            continue;
        }
        if proto == "https" {
            https_val = normalize_http_proxy_value(addr);
        } else if proto == "http" {
            http_val = normalize_http_proxy_value(addr);
        }
    }
    if want_https {
        https_val.or(http_val)
    } else {
        http_val.or(https_val)
    }
}

#[cfg(windows)]
fn read_windows_system_proxy() -> Option<(String, String)> {
    // Raw Win32 Registry FFI against `advapi32.dll` (zero extra crates).
    type Hkey = isize;
    const HKEY_CURRENT_USER: Hkey = 0x8000_0001u32 as isize;
    const KEY_READ: u32 = 0x20019;
    const REG_SZ: u32 = 1;
    const REG_EXPAND_SZ: u32 = 2;
    const REG_DWORD: u32 = 4;

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegOpenKeyExW(
            hkey: Hkey,
            subkey: *const u16,
            options: u32,
            sam_desired: u32,
            result: *mut Hkey,
        ) -> i32;
        fn RegQueryValueExW(
            hkey: Hkey,
            value_name: *const u16,
            reserved: *mut u32,
            value_type: *mut u32,
            data: *mut u8,
            data_len: *mut u32,
        ) -> i32;
        fn RegCloseKey(hkey: Hkey) -> i32;
    }

    fn to_wide_nul(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe fn query_dword(hkey: Hkey, name: &str) -> Option<u32> {
        let wide = to_wide_nul(name);
        let mut ty: u32 = 0;
        let mut val: u32 = 0;
        let mut len: u32 = std::mem::size_of::<u32>() as u32;
        let rc = unsafe {
            RegQueryValueExW(
                hkey,
                wide.as_ptr(),
                std::ptr::null_mut(),
                &mut ty,
                (&mut val as *mut u32).cast::<u8>(),
                &mut len,
            )
        };
        if rc == 0 && ty == REG_DWORD && len == 4 {
            Some(val)
        } else {
            None
        }
    }

    unsafe fn query_string(hkey: Hkey, name: &str) -> Option<String> {
        let wide = to_wide_nul(name);
        let mut ty: u32 = 0;
        let mut len: u32 = 0;
        let rc = unsafe {
            RegQueryValueExW(
                hkey,
                wide.as_ptr(),
                std::ptr::null_mut(),
                &mut ty,
                std::ptr::null_mut(),
                &mut len,
            )
        };
        if rc != 0 || (ty != REG_SZ && ty != REG_EXPAND_SZ) || len == 0 || len > 16384 {
            return None;
        }
        let mut buf = vec![0u16; (len as usize).div_ceil(2)];
        let mut buf_bytes = (buf.len() * 2) as u32;
        let rc2 = unsafe {
            RegQueryValueExW(
                hkey,
                wide.as_ptr(),
                std::ptr::null_mut(),
                &mut ty,
                buf.as_mut_ptr().cast::<u8>(),
                &mut buf_bytes,
            )
        };
        if rc2 != 0 {
            return None;
        }
        let words = (buf_bytes as usize) / 2;
        let slice = &buf[..words.min(buf.len())];
        let trimmed = match slice.iter().position(|&c| c == 0) {
            Some(pos) => &slice[..pos],
            None => slice,
        };
        Some(String::from_utf16_lossy(trimmed))
    }

    let subkey = to_wide_nul("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings");
    let mut hkey: Hkey = 0;
    let rc = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_READ,
            &mut hkey,
        )
    };
    if rc != 0 {
        return None;
    }
    let result = unsafe {
        let enabled = query_dword(hkey, "ProxyEnable").unwrap_or(0);
        if enabled == 0 {
            None
        } else {
            let server = query_string(hkey, "ProxyServer").unwrap_or_default();
            let override_list = query_string(hkey, "ProxyOverride").unwrap_or_default();
            if server.trim().is_empty() {
                None
            } else {
                Some((server, override_list))
            }
        }
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    result
}

/// Detect an HTTP proxy URL for `target_url` from environment variables (`HTTPS_PROXY` /
/// `HTTP_PROXY` / `ALL_PROXY`) or Windows System Proxy settings (`Internet Settings`).
///
/// Loopback hosts (`127.0.0.1`, `localhost`, `::1`) and `NO_PROXY` / `ProxyOverride`
/// exclusions always return `None` (direct connection).
fn detect_http_proxy_for_url(target_url: &str) -> Option<String> {
    let parsed = url::Url::parse(target_url.trim()).ok()?;
    let host = parsed.host_str()?;
    if is_loopback_host(Some(host)) {
        return None;
    }
    let scheme = parsed.scheme();

    // 1. Standard environment proxy variables (honoring NO_PROXY / no_proxy).
    let no_proxy = std::env::var("NO_PROXY")
        .or_else(|_| std::env::var("no_proxy"))
        .unwrap_or_default();
    if no_proxy.trim().is_empty() || !proxy_bypass_matches(host, &no_proxy) {
        let env_keys: &[&str] = if scheme.eq_ignore_ascii_case("https") {
            &[
                "HTTPS_PROXY",
                "https_proxy",
                "ALL_PROXY",
                "all_proxy",
                "HTTP_PROXY",
                "http_proxy",
            ]
        } else {
            &["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"]
        };
        for key in env_keys {
            if let Ok(val) = std::env::var(key) {
                if let Some(proxy) = normalize_http_proxy_value(&val) {
                    return Some(proxy);
                }
            }
        }
    }

    // 2. Windows System Proxy (Clash / Mihomo / v2rayN / OS VPN system-proxy mode).
    #[cfg(windows)]
    {
        if let Some((proxy_server, proxy_override)) = read_windows_system_proxy() {
            if proxy_override.trim().is_empty() || !proxy_bypass_matches(host, &proxy_override) {
                if let Some(proxy) = parse_windows_proxy_server(&proxy_server, scheme) {
                    return Some(proxy);
                }
            }
        }
    }

    None
}

/// Build ordered `ureq::Agent` candidates for `target_url`:
/// `[proxied_agent, direct_agent]` when a system/env HTTP proxy applies, or `[direct_agent]`
/// otherwise. Trying the detected proxy first and falling back to direct ensures VPN system
/// proxies reach `dmrun.org` while stale/dead proxy settings never break direct access.
fn build_http_agents_for_url(
    target_url: &str,
    timeout_connect: Duration,
    timeout_read: Duration,
    timeout_write: Duration,
    total_timeout: Option<Duration>,
    user_agent: &str,
) -> Vec<ureq::Agent> {
    let make_builder = || {
        let mut b = ureq::AgentBuilder::new()
            .timeout_connect(timeout_connect)
            .timeout_read(timeout_read)
            .timeout_write(timeout_write)
            .user_agent(user_agent);
        if let Some(t) = total_timeout {
            b = b.timeout(t);
        }
        b
    };

    let mut agents = Vec::with_capacity(2);
    if let Some(proxy_url) = detect_http_proxy_for_url(target_url) {
        if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
            agents.push(make_builder().proxy(proxy).build());
        }
    }
    agents.push(make_builder().build());
    agents
}

/// Query `/api/v1/releases` across configured mirrors with 5s timeout and determine whether
/// a newer release is available for `platform`.
pub fn check_for_updates(
    current_version: &str,
    directory_mirrors: &[String],
    platform: TargetPlatform,
) -> Result<UpdateCheckOutcome, String> {
    let endpoints = derive_release_endpoints(directory_mirrors);
    check_for_updates_from_endpoints(current_version, &endpoints, platform)
}

/// Lower-level check entrypoint accepting explicit release endpoint URLs (used by unit tests).
pub fn check_for_updates_from_endpoints(
    current_version: &str,
    endpoints: &[String],
    platform: TargetPlatform,
) -> Result<UpdateCheckOutcome, String> {
    let current_exe = std::env::current_exe().ok();
    check_for_updates_with_exe(current_version, endpoints, platform, current_exe.as_deref())
}

/// Fully injectable check entrypoint accepting explicit endpoints and an explicit running executable
/// path for deterministic delta-matching tests.
///
/// Probes all configured endpoints in parallel (honoring env + Windows System Proxy with automatic
/// direct fallback), picks the strictly newest valid semver release across all reachable mirrors
/// (breaking version ties by configured mirror priority), and excludes mirrors that reported an
/// older version from the resulting download URL list so lagging mirrors never mask fresh releases
/// on `dmrun.org` or waste bandwidth on stale installers.
pub fn check_for_updates_with_exe(
    current_version: &str,
    endpoints: &[String],
    platform: TargetPlatform,
    current_exe: Option<&Path>,
) -> Result<UpdateCheckOutcome, String> {
    if endpoints.is_empty() {
        return Err("No release endpoints configured".to_string());
    }

    let allow_unsigned_community =
        std::env::var("DMRUN_UPDATER_ALLOW_UNSIGNED_COMMUNITY_MIRRORS").as_deref() == Ok("1");
    let active_pubkey = active_release_pubkey_bytes();
    let ua = format!("DMRun-NativeClient/{current_version}");

    // Probe all endpoints concurrently (capped at 8) so a lagging or unreachable mirror never
    // masks a newer release on another mirror (e.g. `dmrun.org`) and total latency stays <= 5s.
    let probe_slice = &endpoints[..endpoints.len().min(8)];
    let probe_results: Vec<Result<(usize, String, ReleaseManifest), String>> =
        std::thread::scope(|scope| {
            let handles: Vec<_> = probe_slice
                .iter()
                .enumerate()
                .map(|(idx, ep)| {
                    let pubkey_ref = &active_pubkey;
                    let ua_ref = &ua;
                    scope.spawn(move || {
                        if !is_allowed_http_url(ep) {
                            return Err(format!("{ep}: unsupported URL scheme"));
                        }
                        let agents = build_http_agents_for_url(
                            ep,
                            RELEASE_CHECK_TIMEOUT,
                            RELEASE_CHECK_TIMEOUT,
                            RELEASE_CHECK_TIMEOUT,
                            Some(RELEASE_CHECK_TIMEOUT),
                            ua_ref,
                        );
                        let mut last_err = String::new();
                        let mut manifest_opt = None;
                        for agent in &agents {
                            match fetch_manifest_from_url(agent, ep) {
                                Ok(m) => {
                                    manifest_opt = Some(m);
                                    break;
                                }
                                Err(err) => {
                                    tracing::debug!("Updater manifest probe failed for {ep}: {err}");
                                    last_err = err;
                                }
                            }
                        }
                        let Some(manifest) = manifest_opt else {
                            return Err(format!("{ep}: {last_err}"));
                        };
                        let validation = match pubkey_ref {
                            Ok(pubkey) => validate_manifest_for_endpoint(
                                ep,
                                &manifest,
                                pubkey,
                                allow_unsigned_community,
                            ),
                            Err(key_err) => {
                                if manifest.signature.is_some() {
                                    tracing::warn!(
                                        "Updater pubkey configuration error while verifying {ep}: {key_err}"
                                    );
                                    Err("invalid release manifest signature".to_string())
                                } else if !is_first_party_release_endpoint(ep)
                                    && !allow_unsigned_community
                                {
                                    Err("unsigned community mirror release manifest rejected"
                                        .to_string())
                                } else {
                                    Ok(())
                                }
                            }
                        };
                        match validation {
                            Ok(()) => Ok((idx, ep.clone(), manifest)),
                            Err(err) => Err(format!("{ep}: {err}")),
                        }
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| {
                    h.join()
                        .unwrap_or_else(|_| Err("updater probe worker panicked".to_string()))
                })
                .collect()
        });

    let mut errors = Vec::new();
    let mut valid_results: Vec<(usize, String, ReleaseManifest)> = Vec::new();
    for res in probe_results {
        match res {
            Ok(entry) => valid_results.push(entry),
            Err(err) => errors.push(err),
        }
    }

    // Choose the strictly newest valid semver release across all reachable mirrors, preserving
    // configured mirror order (`idx`) when two mirrors serve the same version.
    let mut best_pos: Option<usize> = None;
    for (pos, (idx, _, manifest)) in valid_results.iter().enumerate() {
        let Some(cur_best_pos) = best_pos else {
            best_pos = Some(pos);
            continue;
        };
        let (best_idx, _, best_manifest) = &valid_results[cur_best_pos];
        let cand_is_newer =
            is_newer_version(&best_manifest.version, &manifest.version).unwrap_or(false);
        let best_is_newer =
            is_newer_version(&manifest.version, &best_manifest.version).unwrap_or(false);
        if cand_is_newer || (!best_is_newer && idx < best_idx) {
            best_pos = Some(pos);
        }
    }

    let Some(winner_pos) = best_pos else {
        return Err(format!(
            "Unable to fetch release manifest ({})",
            errors.join("; ")
        ));
    };

    let winning_version = valid_results[winner_pos].2.version.clone();
    // Collect origins of mirrors that responded validly with an OLDER version than the winner so
    // we don't waste bandwidth downloading a stale binary (wrong SHA-256) from a lagging mirror.
    let stale_origins: Vec<String> = valid_results
        .iter()
        .filter(|(_, _, m)| is_newer_version(&m.version, &winning_version).unwrap_or(false))
        .filter_map(|(_, ep, _)| url_origin_key(ep))
        .collect();

    let (_, source_url, manifest) = valid_results.swap_remove(winner_pos);

    if !is_newer_version(current_version, &manifest.version)? {
        return Ok(UpdateCheckOutcome::UpToDate {
            current_version: current_version.to_string(),
            latest_version: manifest.version,
            release_notes: manifest.release_notes,
        });
    }

    let is_stale_url = |u: &str| {
        !stale_origins.is_empty()
            && url_origin_key(u)
                .is_some_and(|orig| stale_origins.iter().any(|s| s.eq_ignore_ascii_case(&orig)))
    };
    let fresh_endpoints: Vec<String> = endpoints
        .iter()
        .filter(|ep| !is_stale_url(ep))
        .cloned()
        .collect();
    let effective_endpoints = if fresh_endpoints.is_empty() {
        endpoints
    } else {
        &fresh_endpoints
    };

    let prefer_cn = infer_prefer_cn(&source_url, manifest.default_mirror.as_deref());
    let (asset_name, sha256, total_bytes, urls) = {
        let Some(artifact) = match_platform_artifact(&manifest, platform) else {
            return Err(format!(
                "Release v{} has no installer artifact for {}/{}",
                manifest.version, platform.os, platform.arch
            ));
        };
        let mut base_urls = resolve_artifact_download_urls(artifact, &manifest, prefer_cn);
        let filtered_base: Vec<String> = base_urls
            .iter()
            .filter(|u| !is_stale_url(u))
            .cloned()
            .collect();
        if !filtered_base.is_empty() {
            base_urls = filtered_base;
        }
        let urls = augment_mirror_download_urls(
            base_urls,
            &artifact.filename,
            &source_url,
            effective_endpoints,
            prefer_cn,
        );
        (
            artifact.filename.clone(),
            artifact.sha256.clone(),
            artifact.size_bytes,
            urls,
        )
    };
    let Some((primary, rest)) = urls.split_first() else {
        return Err(format!(
            "Release v{} artifact '{asset_name}' has no valid download URL",
            manifest.version
        ));
    };

    // Match an incremental binary delta only when the manifest offers one, the current
    // executable is writable in-place, and its SHA-256 matches `from_sha256` exactly.
    let delta = if !manifest.deltas.is_empty() {
        current_exe
            .filter(|exe| can_self_replace_executable(exe))
            .and_then(|exe| sha256_file_hex(exe).ok())
            .and_then(|exe_sha| {
                let mut d = match_platform_delta_inner(
                    &manifest,
                    platform,
                    &exe_sha,
                    total_bytes,
                    prefer_cn,
                    Some(&source_url),
                    effective_endpoints,
                )?;
                if !stale_origins.is_empty() {
                    let mut all_urls = Vec::with_capacity(1 + d.fallback_urls.len());
                    all_urls.push(d.download_url.clone());
                    all_urls.extend(d.fallback_urls.iter().cloned());
                    let fresh: Vec<String> = all_urls
                        .into_iter()
                        .filter(|u| !is_stale_url(u))
                        .collect();
                    if let Some((first, rest)) = fresh.split_first() {
                        d.download_url = first.clone();
                        d.fallback_urls = rest.to_vec();
                    }
                }
                Some(d)
            })
    } else {
        None
    };

    let checksums_urls =
        augment_mirror_checksum_urls(manifest.checksums_urls, &source_url, effective_endpoints);

    Ok(UpdateCheckOutcome::Available(UpdateCandidate {
        version: manifest.version,
        asset_name,
        download_url: primary.clone(),
        fallback_urls: rest.to_vec(),
        sha256,
        checksums_urls,
        total_bytes,
        release_notes: manifest.release_notes,
        delta,
    }))
}

fn infer_prefer_cn(_source_url: &str, default_mirror: Option<&str>) -> bool {
    default_mirror == Some("cn")
}

fn fetch_manifest_from_url(agent: &ureq::Agent, url: &str) -> Result<ReleaseManifest, String> {
    let resp = agent
        .get(url)
        .set("Accept", "application/json")
        .call()
        .map_err(|e| format!("{e}"))?;
    let mut reader = resp.into_reader().take((MAX_MANIFEST_BYTES + 1) as u64);
    let mut buf = Vec::new();
    reader
        .read_to_end(&mut buf)
        .map_err(|e| format!("read error: {e}"))?;
    if buf.len() > MAX_MANIFEST_BYTES {
        return Err("release manifest exceeded size limit".to_string());
    }
    let val: Value = serde_json::from_slice(&buf).map_err(|e| format!("invalid JSON: {e}"))?;
    parse_release_manifest(&val)
}

/// Compute lowercase hex SHA-256 of raw bytes using `ring::digest::SHA256`.
pub fn sha256_bytes_hex(bytes: &[u8]) -> String {
    let mut ctx = Sha256Context::new(&SHA256);
    ctx.update(bytes);
    hex_lower(ctx.finish().as_ref())
}

/// Compute lowercase hex SHA-256 of a file on disk using streaming reads (`ring::digest::SHA256`).
pub fn sha256_file_hex(path: &Path) -> Result<String, String> {
    let mut file =
        File::open(path).map_err(|e| format!("Failed opening {} for SHA-256: {e}", path.display()))?;
    let mut ctx = Sha256Context::new(&SHA256);
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("Failed reading {} for SHA-256: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        ctx.update(&buf[..n]);
    }
    Ok(hex_lower(ctx.finish().as_ref()))
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Verify that `file_path` matches `expected_sha256` (case-insensitive 64-hex).
/// Returns the computed lowercase SHA-256 on success, or an explicit mismatch error.
pub fn verify_file_sha256(file_path: &Path, expected_sha256: &str) -> Result<String, String> {
    let expected = normalize_sha256_hex(expected_sha256)
        .ok_or_else(|| format!("Invalid expected SHA-256 checksum '{expected_sha256}'"))?;
    let actual = sha256_file_hex(file_path)?;
    if actual != expected {
        return Err(format!(
            "SHA-256 checksum mismatch for {} (expected {}..., got {}...)",
            file_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("installer"),
            &expected[..12],
            &actual[..12],
        ));
    }
    Ok(actual)
}

/// Parse a `.sha256` or `SHA256SUMS` document for `asset_name`.
///
/// Supports GNU coreutils (`<hash>  <file>`, `<hash> *<file>`), BSD
/// (`SHA256 (<file>) = <hash>`), and bare single-hash files when `allow_bare_hash` is true.
pub fn parse_sha256_for_asset(
    text: &str,
    asset_name: &str,
    allow_bare_hash: bool,
) -> Option<String> {
    let mut bare_candidate: Option<String> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // BSD style: `SHA256 (filename) = <64-hex>`
        if let Some(rest) = line
            .strip_prefix("SHA256 (")
            .or_else(|| line.strip_prefix("sha256 ("))
        {
            if let Some((fname, after)) = rest.split_once(") =") {
                if filename_matches(fname.trim(), asset_name) {
                    if let Some(hash) = normalize_sha256_hex(after) {
                        return Some(hash);
                    }
                }
            }
            continue;
        }

        // GNU coreutils style: `<64-hex> [*]<filename>` or bare `<64-hex>`
        let mut split = line.splitn(2, char::is_whitespace);
        let first = split.next().unwrap_or("");
        let Some(hash) = normalize_sha256_hex(first) else {
            continue;
        };
        let remainder = split.next().unwrap_or("").trim().trim_start_matches('*').trim();
        if remainder.is_empty() {
            if allow_bare_hash && bare_candidate.is_none() {
                bare_candidate = Some(hash);
            }
        } else if filename_matches(remainder, asset_name) {
            return Some(hash);
        }
    }

    if allow_bare_hash {
        bare_candidate
    } else {
        None
    }
}

fn filename_matches(candidate: &str, asset_name: &str) -> bool {
    let cleaned = candidate.trim().trim_matches('"').trim_start_matches("./");
    if cleaned.eq_ignore_ascii_case(asset_name) {
        return true;
    }
    let leaf = cleaned.rsplit(['/', '\\']).next().unwrap_or(cleaned);
    leaf.eq_ignore_ascii_case(asset_name)
}

/// Sanitize a version string for use in `<temp_dir>/dmrun-update-<version>/`.
pub fn sanitize_version_dir_segment(version: &str) -> String {
    let clean: String = version
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        .take(64)
        .collect();
    if clean.is_empty() || clean == "." || clean == ".." {
        "latest".to_string()
    } else {
        clean
    }
}

/// Compute target staging path `<base_temp>/dmrun-update-<version>/<assetName>`.
pub fn staged_installer_path(
    base_temp: &Path,
    version: &str,
    asset_name: &str,
) -> Result<PathBuf, String> {
    if !is_safe_asset_filename(asset_name) {
        return Err(format!("Unsafe installer asset filename: '{asset_name}'"));
    }
    let ver_seg = sanitize_version_dir_segment(version);
    Ok(base_temp
        .join(format!("dmrun-update-{ver_seg}"))
        .join(asset_name))
}

/// Stream-download an [`UpdateCandidate`] into `<temp_dir>/dmrun-update-<version>/<assetName>`,
/// emit throttled progress updates, and enforce mandatory SHA-256 verification before returning
/// the verified installer path on disk.
///
/// If SHA-256 is missing or mismatches, the downloaded file is deleted and an error is returned.
pub fn download_and_verify_update<F>(
    candidate: &UpdateCandidate,
    base_temp: &Path,
    mut on_state: F,
) -> Result<PathBuf, String>
where
    F: FnMut(DownloadStageEvent),
{
    let dest = staged_installer_path(base_temp, &candidate.version, &candidate.asset_name)?;
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            format!(
                "Failed creating update staging directory {}: {e}",
                parent.display()
            )
        })?;
    }

    let ua = format!("DMRun-NativeClient/{}", env!("CARGO_PKG_VERSION"));

    let mut urls = Vec::with_capacity(1 + candidate.fallback_urls.len());
    urls.push(candidate.download_url.clone());
    for u in &candidate.fallback_urls {
        if !urls.contains(u) {
            urls.push(u.clone());
        }
    }

    let mut last_err = String::new();

    for url in &urls {
        if !is_allowed_http_url(url) {
            last_err = format!("Refusing disallowed download URL: {url}");
            continue;
        }
        let agents = build_http_agents_for_url(
            url,
            Duration::from_secs(10),
            Duration::from_secs(30),
            Duration::from_secs(10),
            None,
            &ua,
        );
        let mut download_res = None;
        for agent in &agents {
            match stream_download_single(
                agent,
                url,
                &dest,
                candidate.total_bytes,
                MAX_INSTALLER_BYTES,
                false,
                &mut on_state,
            ) {
                Ok(ok) => {
                    download_res = Some(ok);
                    break;
                }
                Err(err) => {
                    tracing::warn!("Update download attempt from {url} failed: {err}");
                    last_err = err;
                }
            }
        }
        let Some((downloaded_bytes, total_bytes)) = download_res else {
            let _ = fs::remove_file(&dest);
            continue;
        };

        on_state(DownloadStageEvent::Verifying {
            downloaded_bytes,
            total_bytes,
            is_delta: false,
        });

        // Mandatory SHA-256 verification inside the mirror failover loop: if a lagging or
        // corrupt mirror serves an outdated binary, transparently fall back to the next mirror!
        let expected_sha256 = match candidate.sha256.as_deref().and_then(normalize_sha256_hex) {
            Some(h) => h,
            None => match fetch_fallback_sha256(
                &ua,
                url,
                &candidate.asset_name,
                &candidate.checksums_urls,
            ) {
                Some(h) => h,
                None => {
                    let _ = fs::remove_file(&dest);
                    last_err = format!(
                        "Missing SHA-256 checksum for '{}'; refusing to run unverified installer",
                        candidate.asset_name
                    );
                    continue;
                }
            },
        };

        match verify_file_sha256(&dest, &expected_sha256) {
            Ok(_) => return Ok(dest),
            Err(err) => {
                tracing::warn!("Update checksum mismatch from {url}, trying next mirror: {err}");
                let _ = fs::remove_file(&dest);
                last_err = err;
            }
        }
    }

    let _ = fs::remove_file(&dest);
    Err(if last_err.contains("SHA-256") || last_err.contains("checksum") {
        last_err
    } else {
        format!("Failed to download update: {last_err}")
    })
}

/// Prepared update artifact ready for atomic self-replace (delta) or detached installer launch (full).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreparedUpdate {
    /// Incremental binary delta was downloaded, SHA-256 verified, patched against `target_exe`,
    /// and the resulting executable at `staged_exe` passed `to_sha256` verification.
    DeltaBinary {
        target_exe: PathBuf,
        staged_exe: PathBuf,
        patch_file: PathBuf,
        to_sha256: String,
    },
    /// Full platform installer downloaded and SHA-256 verified at `installer_path`.
    FullInstaller {
        installer_path: PathBuf,
    },
}

/// Compute the sibling temporary path used to stage a reconstructed executable on the
/// same filesystem as `current_exe` so final replacement is atomic (`rename`).
pub fn staged_delta_exe_path(current_exe: &Path) -> Result<PathBuf, String> {
    let parent = current_exe.parent().ok_or_else(|| {
        format!(
            "Current executable has no parent directory: {}",
            current_exe.display()
        )
    })?;
    let exe_name = current_exe
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Invalid executable filename: {}", current_exe.display()))?;
    Ok(parent.join(format!(".{exe_name}.new.{}", std::process::id())))
}

/// Download a verified `.dmrpatch` delta, verify `patch_sha256`, apply against `current_exe`
/// into a same-directory sibling file, and verify the reconstructed binary's `to_sha256`.
pub fn download_and_apply_delta<F>(
    version: &str,
    delta: &DeltaCandidate,
    current_exe: &Path,
    base_temp: &Path,
    on_state: &mut F,
) -> Result<PreparedUpdate, String>
where
    F: FnMut(DownloadStageEvent),
{
    if !can_self_replace_executable(current_exe) {
        return Err(format!(
            "Install directory is not writable for in-place delta update ({})",
            current_exe.display()
        ));
    }

    // Re-verify the running executable's SHA-256 matches `from_sha256` before spending bandwidth.
    let actual_from = sha256_file_hex(current_exe)?;
    if !actual_from.eq_ignore_ascii_case(&delta.from_sha256) {
        return Err(format!(
            "Current executable SHA-256 ({}) no longer matches delta from_sha256 ({})",
            &actual_from[..12],
            &delta.from_sha256[..12.min(delta.from_sha256.len())],
        ));
    }

    let patch_dest = staged_installer_path(base_temp, version, &delta.filename)?;
    if let Some(parent) = patch_dest.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            format!(
                "Failed creating delta staging directory {}: {e}",
                parent.display()
            )
        })?;
    }

    let ua = format!("DMRun-NativeClient/{}", env!("CARGO_PKG_VERSION"));

    let mut urls = Vec::with_capacity(1 + delta.fallback_urls.len());
    urls.push(delta.download_url.clone());
    for u in &delta.fallback_urls {
        if !urls.contains(u) {
            urls.push(u.clone());
        }
    }

    let mut last_err = String::new();
    let mut verified_patch = false;

    for url in &urls {
        if !is_allowed_http_url(url) {
            last_err = format!("Refusing disallowed delta download URL: {url}");
            continue;
        }
        let agents = build_http_agents_for_url(
            url,
            Duration::from_secs(10),
            Duration::from_secs(30),
            Duration::from_secs(10),
            None,
            &ua,
        );
        let mut download_res = None;
        for agent in &agents {
            match stream_download_single(
                agent,
                url,
                &patch_dest,
                delta.size_bytes,
                crate::delta_update::MAX_DELTA_PATCH_BYTES,
                true,
                on_state,
            ) {
                Ok(ok) => {
                    download_res = Some(ok);
                    break;
                }
                Err(err) => {
                    tracing::warn!("Delta patch download attempt from {url} failed: {err}");
                    last_err = err;
                }
            }
        }
        let Some((downloaded_bytes, total_bytes)) = download_res else {
            let _ = fs::remove_file(&patch_dest);
            continue;
        };

        on_state(DownloadStageEvent::Verifying {
            downloaded_bytes,
            total_bytes,
            is_delta: true,
        });

        // 1. Verify downloaded `.dmrpatch` SHA-256 against manifest `patch_sha256`.
        if let Err(err) = verify_file_sha256(&patch_dest, &delta.patch_sha256) {
            tracing::warn!("Delta patch checksum mismatch from {url}, trying next mirror: {err}");
            let _ = fs::remove_file(&patch_dest);
            last_err = err;
            continue;
        }

        // 2. Verify patch header hashes agree with manifest before applying.
        let (header, _) = match crate::delta_update::inspect_patch_file(&patch_dest) {
            Ok(res) => res,
            Err(err) => {
                let _ = fs::remove_file(&patch_dest);
                last_err = err;
                continue;
            }
        };
        if !header.from_sha256_hex().eq_ignore_ascii_case(&delta.from_sha256) {
            let _ = fs::remove_file(&patch_dest);
            last_err = "Delta patch header from_sha256 does not match manifest".to_string();
            continue;
        }
        if !header.to_sha256_hex().eq_ignore_ascii_case(&delta.to_sha256) {
            let _ = fs::remove_file(&patch_dest);
            last_err = "Delta patch header to_sha256 does not match manifest".to_string();
            continue;
        }

        verified_patch = true;
        break;
    }

    if !verified_patch {
        let _ = fs::remove_file(&patch_dest);
        return Err(if last_err.contains("SHA-256") || last_err.contains("header") {
            last_err
        } else {
            format!("Failed to download delta patch: {last_err}")
        });
    }

    // 3. Apply binary delta into sibling file next to `current_exe` and verify `to_sha256`.
    let staged_exe = staged_delta_exe_path(current_exe)?;
    if let Err(err) = crate::delta_update::apply_patch_file(current_exe, &patch_dest, &staged_exe) {
        let _ = fs::remove_file(&staged_exe);
        let _ = fs::remove_file(&patch_dest);
        return Err(err);
    }

    if let Err(err) = verify_file_sha256(&staged_exe, &delta.to_sha256) {
        let _ = fs::remove_file(&staged_exe);
        let _ = fs::remove_file(&patch_dest);
        return Err(err);
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(current_exe)
            .map(|m| m.permissions().mode() | 0o755)
            .unwrap_or(0o755);
        let mut perms = fs::metadata(&staged_exe)
            .map_err(|e| format!("Failed reading staged exe metadata: {e}"))?
            .permissions();
        perms.set_mode(mode);
        fs::set_permissions(&staged_exe, perms).map_err(|e| {
            let _ = fs::remove_file(&staged_exe);
            format!("Failed setting executable bit on staged delta binary: {e}")
        })?;
    }

    Ok(PreparedUpdate::DeltaBinary {
        target_exe: current_exe.to_path_buf(),
        staged_exe,
        patch_file: patch_dest,
        to_sha256: delta.to_sha256.clone(),
    })
}

/// Download and prepare an update, automatically preferring the incremental binary delta
/// when available and transparently falling back to the full installer on ANY delta error.
pub fn download_and_prepare_update_with_fallback<F>(
    candidate: &UpdateCandidate,
    current_exe: Option<&Path>,
    base_temp: &Path,
    mut on_state: F,
) -> Result<PreparedUpdate, String>
where
    F: FnMut(DownloadStageEvent),
{
    if let (Some(delta), Some(exe)) = (candidate.delta.as_ref(), current_exe) {
        match download_and_apply_delta(&candidate.version, delta, exe, base_temp, &mut on_state) {
            Ok(prepared) => return Ok(prepared),
            Err(delta_err) => {
                tracing::warn!(
                    "Incremental delta update failed ({delta_err}); automatically falling back to full installer"
                );
            }
        }
    }

    let installer_path = download_and_verify_update(candidate, base_temp, on_state)?;
    Ok(PreparedUpdate::FullInstaller { installer_path })
}

/// Progress/stage callback events emitted by [`download_and_verify_update`] and
/// [`download_and_prepare_update_with_fallback`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadStageEvent {
    Downloading {
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
        is_delta: bool,
    },
    Verifying {
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
        is_delta: bool,
    },
}

fn stream_download_single<F>(
    agent: &ureq::Agent,
    url: &str,
    dest: &Path,
    manifest_total: u64,
    max_bytes: u64,
    is_delta: bool,
    on_state: &mut F,
) -> Result<(u64, Option<u64>), String>
where
    F: FnMut(DownloadStageEvent),
{
    let resp = agent.get(url).call().map_err(|e| format!("{e}"))?;
    let header_len = resp
        .header("Content-Length")
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|&n| n > 0);
    let total_bytes = header_len.or_else(|| (manifest_total > 0).then_some(manifest_total));
    if let Some(total) = total_bytes {
        if total > max_bytes {
            return Err(format!(
                "Update download size ({total} bytes) exceeds safety limit ({max_bytes})"
            ));
        }
    }

    let part_path = dest.with_extension("part");
    let mut out = File::create(&part_path)
        .map_err(|e| format!("Failed creating {}: {e}", part_path.display()))?;
    let mut reader = resp.into_reader();
    let mut buf = [0u8; 64 * 1024];
    let mut downloaded: u64 = 0;
    let mut last_emit = Instant::now() - PROGRESS_EMIT_INTERVAL;
    let mut last_pct_bucket: u32 = 0;

    on_state(DownloadStageEvent::Downloading {
        downloaded_bytes: 0,
        total_bytes,
        is_delta,
    });

    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                drop(out);
                let _ = fs::remove_file(&part_path);
                return Err(format!("Download interrupted: {e}"));
            }
        };
        downloaded = downloaded.saturating_add(n as u64);
        if downloaded > max_bytes {
            drop(out);
            let _ = fs::remove_file(&part_path);
            return Err("Update download exceeded maximum allowed size".to_string());
        }
        if let Err(e) = out.write_all(&buf[..n]) {
            drop(out);
            let _ = fs::remove_file(&part_path);
            return Err(format!("Failed writing update file: {e}"));
        }

        let pct_bucket = total_bytes
            .filter(|&t| t > 0)
            .map(|t| ((downloaded.saturating_mul(100)) / t).min(100) as u32)
            .unwrap_or(0);
        if last_emit.elapsed() >= PROGRESS_EMIT_INTERVAL || pct_bucket > last_pct_bucket {
            last_emit = Instant::now();
            last_pct_bucket = pct_bucket;
            on_state(DownloadStageEvent::Downloading {
                downloaded_bytes: downloaded,
                total_bytes,
                is_delta,
            });
        }
    }

    if downloaded == 0 {
        drop(out);
        let _ = fs::remove_file(&part_path);
        return Err("Downloaded update file is empty".to_string());
    }
    out.flush()
        .map_err(|e| format!("Failed flushing update file: {e}"))?;
    drop(out);

    if let Err(err) = fs::rename(&part_path, dest) {
        let _ = fs::remove_file(dest);
        if let Err(err2) = fs::rename(&part_path, dest) {
            let _ = fs::remove_file(&part_path);
            return Err(format!(
                "Failed finalizing update file {} ({err}; retry: {err2})",
                dest.display()
            ));
        }
    }

    let final_total = total_bytes.or(Some(downloaded));
    on_state(DownloadStageEvent::Downloading {
        downloaded_bytes: downloaded,
        total_bytes: final_total,
        is_delta,
    });
    Ok((downloaded, final_total))
}

fn fetch_fallback_sha256(
    user_agent: &str,
    download_url: &str,
    asset_name: &str,
    manifest_checksum_urls: &[String],
) -> Option<String> {
    let mut candidates: Vec<(String, bool)> = Vec::new();
    // 1. `<downloadUrl>.sha256` (allows bare hash or `<hash>  <filename>`)
    candidates.push((format!("{download_url}.sha256"), true));

    // 2. Sibling `SHA256SUMS` / `SHA256SUMS.txt` next to the installer URL
    if let Some((dir, _)) = download_url.rsplit_once('/') {
        candidates.push((format!("{dir}/SHA256SUMS"), false));
        candidates.push((format!("{dir}/SHA256SUMS.txt"), false));
    }

    // 3. Any checksum files advertised in the manifest itself
    for u in manifest_checksum_urls {
        let allow_bare = u.to_ascii_lowercase().ends_with(&format!("{}.sha256", asset_name.to_ascii_lowercase()));
        if !candidates.iter().any(|(existing, _)| existing == u) {
            candidates.push((u.clone(), allow_bare));
        }
    }

    for (url, allow_bare) in candidates {
        if !is_allowed_http_url(&url) {
            continue;
        }
        let agents = build_http_agents_for_url(
            &url,
            RELEASE_CHECK_TIMEOUT,
            RELEASE_CHECK_TIMEOUT,
            RELEASE_CHECK_TIMEOUT,
            Some(RELEASE_CHECK_TIMEOUT),
            user_agent,
        );
        for agent in &agents {
            let Ok(resp) = agent.get(&url).call() else {
                continue;
            };
            let mut reader = resp.into_reader().take((MAX_CHECKSUM_BYTES + 1) as u64);
            let mut buf = Vec::new();
            if reader.read_to_end(&mut buf).is_err() || buf.len() > MAX_CHECKSUM_BYTES {
                continue;
            }
            let Ok(text) = String::from_utf8(buf) else {
                continue;
            };
            if let Some(hash) = parse_sha256_for_asset(&text, asset_name, allow_bare) {
                return Some(hash);
            }
            break;
        }
    }
    None
}

fn windows_parent_dir(path: &Path) -> Option<String> {
    let raw = path.to_string_lossy();
    let trimmed = raw.trim_end_matches(['\\', '/']);
    let idx = trimmed.rfind(['\\', '/'])?;
    if idx == 0 {
        return None;
    }
    let dir = &trimmed[..idx];
    if dir.is_empty() {
        None
    } else {
        Some(dir.to_string())
    }
}

/// Render the invisible Windows VBScript helper (`wscript.exe //B //Nologo`) that
/// waits for `current_pid` to exit via WMI + `WScript.Sleep` (zero console windows,
/// zero `cmd.exe` / `tasklist` / `find` / `timeout`), runs `"<installer_exe>" /S`
/// synchronously, relaunches the newly installed `"<current_exe>"`, and deletes itself.
///
/// Must be written with a UTF-16 LE BOM so Chinese and other Unicode user paths work
/// across every Windows locale.
pub fn render_windows_update_vbs(
    current_pid: u32,
    installer_path: &Path,
    current_exe: &Path,
) -> Result<String, String> {
    let inst = escape_vbs_string(installer_path)?;
    let exe = escape_vbs_string(current_exe)?;
    let install_dir = windows_parent_dir(current_exe)
        .map(|d| escape_vbs_string(Path::new(&d)))
        .transpose()?;
    let nsis_args = match install_dir {
        Some(dir) => format!(" /S /D={dir}"),
        None => " /S".to_string(),
    };
    Ok(format!(
        "Option Explicit\r\n\
         On Error Resume Next\r\n\
         Dim fso, shell, wmi, pid, inst, exe, nsisArgs, tries, procs, p\r\n\
         Set fso = CreateObject(\"Scripting.FileSystemObject\")\r\n\
         Set shell = CreateObject(\"WScript.Shell\")\r\n\
         pid = {current_pid}\r\n\
         inst = \"{inst}\"\r\n\
         exe = \"{exe}\"\r\n\
         nsisArgs = \"{nsis_args}\"\r\n\
         WScript.Sleep 350\r\n\
         Set wmi = GetObject(\"winmgmts:\\\\.\\root\\cimv2\")\r\n\
         If Not (wmi Is Nothing) Then\r\n\
           For tries = 1 To 60\r\n\
             Set procs = wmi.ExecQuery(\"SELECT ProcessId FROM Win32_Process WHERE ProcessId = \" & pid)\r\n\
             If Err.Number <> 0 Then\r\n\
               Err.Clear\r\n\
               Exit For\r\n\
             End If\r\n\
             If procs.Count = 0 Then Exit For\r\n\
             WScript.Sleep 250\r\n\
           Next\r\n\
           Set procs = wmi.ExecQuery(\"SELECT ProcessId FROM Win32_Process WHERE ProcessId = \" & pid)\r\n\
           If Err.Number = 0 And procs.Count > 0 Then\r\n\
             For Each p In procs\r\n\
               p.Terminate\r\n\
             Next\r\n\
             WScript.Sleep 500\r\n\
           End If\r\n\
         Else\r\n\
           WScript.Sleep 1500\r\n\
         End If\r\n\
         Err.Clear\r\n\
         If fso.FileExists(inst) Then\r\n\
           shell.Run Chr(34) & inst & Chr(34) & nsisArgs, 0, True\r\n\
         End If\r\n\
         WScript.Sleep 250\r\n\
         If fso.FileExists(exe) Then\r\n\
           shell.Run Chr(34) & exe & Chr(34), 1, False\r\n\
         End If\r\n\
         fso.DeleteFile WScript.ScriptFullName, True\r\n"
    ))
}

/// Render the fallback PowerShell update helper (launched with `CREATE_NO_WINDOW` ONLY,
/// never `DETACHED_PROCESS`, if `wscript.exe` is disabled on a future Windows 11 build).
pub fn render_windows_update_ps(
    current_pid: u32,
    installer_path: &Path,
    current_exe: &Path,
) -> Result<String, String> {
    let inst = escape_ps_single_quoted(installer_path)?;
    let exe = escape_ps_single_quoted(current_exe)?;
    let install_dir = windows_parent_dir(current_exe)
        .map(|d| escape_ps_single_quoted(Path::new(&d)))
        .transpose()?;
    let arg_list = match install_dir {
        Some(dir) => format!("'/S /D=' + '{dir}'"),
        None => "'/S'".to_string(),
    };
    Ok(format!(
        "$ErrorActionPreference='SilentlyContinue'\n\
         Start-Sleep -Milliseconds 350\n\
         $p = Get-Process -Id {current_pid} -ErrorAction SilentlyContinue\n\
         if ($p) {{\n\
           if (-not $p.WaitForExit(15000)) {{\n\
             Stop-Process -Id {current_pid} -Force -ErrorAction SilentlyContinue\n\
             Start-Sleep -Milliseconds 500\n\
           }}\n\
         }}\n\
         if (Test-Path -LiteralPath '{inst}') {{\n\
           Start-Process -FilePath '{inst}' -ArgumentList ({arg_list}) -Wait -WindowStyle Hidden\n\
         }}\n\
         Start-Sleep -Milliseconds 250\n\
         if (Test-Path -LiteralPath '{exe}') {{\n\
           Start-Process -FilePath '{exe}'\n\
         }}\n"
    ))
}

/// Minimal RFC 4648 standard base64 encoder (zero extra crate dependencies).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn encode_base64_standard(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Encode a Windows script string as UTF-16 LE with BOM (`0xFF, 0xFE`).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn encode_utf16le_bom(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(2 + text.len() * 2);
    bytes.push(0xFF);
    bytes.push(0xFE);
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

fn escape_vbs_string(path: &Path) -> Result<String, String> {
    let s = path.to_string_lossy();
    if s.is_empty() || s.contains('\r') || s.contains('\n') || s.contains('\0') {
        return Err(format!("Unsupported characters in Windows path: {}", path.display()));
    }
    Ok(s.replace('"', "\"\""))
}

fn escape_ps_single_quoted(path: &Path) -> Result<String, String> {
    let s = path.to_string_lossy();
    if s.is_empty() || s.contains('\r') || s.contains('\n') || s.contains('\0') {
        return Err(format!("Unsupported characters in Windows path: {}", path.display()));
    }
    Ok(s.replace('\'', "''"))
}

/// Resolve an optional user-writable Linux install prefix from `DMRUN_CLIENT_HOME`
/// and the relaunch executable path for Linux self-update.
pub fn resolve_linux_update_targets(
    home_env: Option<&str>,
    client_home_env: Option<&str>,
    current_exe: Option<&Path>,
) -> (Option<String>, String) {
    let home = home_env
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let custom_prefix = client_home_env
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter(|prefix| {
            // Only forward `--prefix` when it lives under `$HOME` (guaranteed non-root writable)
            // or is an existing writable directory.
            home.is_some_and(|h| prefix.starts_with(h))
                || Path::new(prefix)
                    .metadata()
                    .is_ok_and(|m| m.is_dir() && !m.permissions().readonly())
        })
        .map(str::to_string);

    let relaunch = if let Some(prefix) = custom_prefix.as_deref() {
        let p = Path::new(prefix);
        if p.join("dmrun-client-launcher.sh").exists() {
            p.join("dmrun-client-launcher.sh").display().to_string()
        } else if p.join("bin/dmrun-client").exists() {
            p.join("bin/dmrun-client").display().to_string()
        } else if let Some(h) = home {
            format!("{h}/.local/bin/dmrun-client")
        } else {
            p.join("bin/dmrun-client").display().to_string()
        }
    } else if let Some(h) = home {
        format!("{h}/.local/bin/dmrun-client")
    } else if let Some(exe) = current_exe {
        exe.display().to_string()
    } else {
        "dmrun-client".to_string()
    };

    (custom_prefix, relaunch)
}

/// Atomically swap `staged_exe` into `target_exe` on the same filesystem.
///
/// - **Windows**: Renames the currently running `dmrun-client.exe` to `dmrun-client.exe.old`
///   (explicitly permitted on NTFS for loaded executables!), moves `staged_exe` into
///   `dmrun-client.exe`, and rolls back cleanly if the second rename fails. Returns the
///   backup path (`Some(old_path)`) for rollback on spawn failure; normal startup sweeps `.old`.
/// - **Linux/Unix**: Ensures `0o755` executable mode and atomically replaces `target_exe`
///   via POSIX `rename(2)` while the running inode remains safely mapped until exit.
pub fn commit_delta_binary_replace(
    target_exe: &Path,
    staged_exe: &Path,
) -> Result<Option<PathBuf>, String> {
    if !staged_exe.is_file() {
        return Err(format!(
            "Staged delta executable missing at {}",
            staged_exe.display()
        ));
    }

    #[cfg(target_os = "windows")]
    {
        let parent = target_exe.parent().ok_or_else(|| {
            format!(
                "Target executable has no parent directory: {}",
                target_exe.display()
            )
        })?;
        let exe_name = target_exe
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| format!("Invalid executable filename: {}", target_exe.display()))?;

        let primary_old = parent.join(format!("{exe_name}.old"));
        let backup_path = if primary_old.exists() {
            if fs::remove_file(&primary_old).is_ok() {
                primary_old
            } else {
                parent.join(format!("{exe_name}.old.{}", std::process::id()))
            }
        } else {
            primary_old
        };

        fs::rename(target_exe, &backup_path).map_err(|e| {
            format!(
                "Failed moving running executable {} -> {}: {e}",
                target_exe.display(),
                backup_path.display()
            )
        })?;

        if let Err(err) = fs::rename(staged_exe, target_exe) {
            // Roll back immediately so the installation is never left without its binary!
            let _ = fs::rename(&backup_path, target_exe);
            let _ = fs::remove_file(staged_exe);
            return Err(format!(
                "Failed installing staged executable {} -> {}: {err}",
                staged_exe.display(),
                target_exe.display()
            ));
        }

        return Ok(Some(backup_path));
    }

    #[cfg(not(target_os = "windows"))]
    {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(target_exe)
                .map(|m| m.permissions().mode() | 0o755)
                .unwrap_or(0o755);
            if let Ok(meta) = fs::metadata(staged_exe) {
                let mut perms = meta.permissions();
                perms.set_mode(mode);
                fs::set_permissions(staged_exe, perms)
                    .map_err(|e| format!("Cannot set staged executable permissions: {e}"))?;
            }
        }
        fs::rename(staged_exe, target_exe).map_err(|e| {
            format!(
                "Failed atomically replacing {} with {}: {e}",
                target_exe.display(),
                staged_exe.display()
            )
        })?;
        Ok(None)
    }
}

/// Keep a separate link to the previous Linux executable until exec succeeds.
/// The name is outside the Windows backup sweep. A pre-existing recovery file
/// blocks this attempt rather than being removed or reused.
#[cfg(target_os = "linux")]
fn linux_delta_backup(
    target: &Path,
    staged: &Path,
    patch: &Path,
) -> Result<(File, PathBuf), String> {
    use std::os::unix::fs::MetadataExt;

    let dir = target.parent().ok_or("Missing application directory")?;
    if staged.parent() != Some(dir) || target == staged {
        return Err("Delta replacement requires distinct sibling files".into());
    }
    // Use the same directory lock as .run for a managed installation.
    let lock_dir = dir.parent()
        .filter(|root| root.join(".dmrun-install-manifest").is_file())
        .and_then(Path::parent)
        .unwrap_or(dir);
    let lock = File::open(lock_dir).map_err(|e| format!("Cannot open update directory: {e}"))?;
    lock.try_lock().map_err(|e| format!("Cannot lock update directory: {e}"))?;
    let old = fs::symlink_metadata(target).map_err(|e| format!("Missing installed client: {e}"))?;
    let new = fs::symlink_metadata(staged).map_err(|e| format!("Missing staged client: {e}"))?;
    if !old.is_file() || !new.is_file() || old.dev() != new.dev() || old.ino() == new.ino() {
        return Err("Delta replacement requires two regular files on the same filesystem".into());
    }
    // A different client may have updated the installation since staging.
    let (header, _) = crate::delta_update::inspect_patch_file(patch)?;
    verify_file_sha256(target, &header.from_sha256_hex())?;
    verify_file_sha256(staged, &header.to_sha256_hex())?;
    let backup = dir.join(format!(".dmrun-rollback-{}", std::process::id()));
    fs::hard_link(target, &backup)
        .map_err(|e| format!("Cannot preserve previous executable at {}: {e}", backup.display()))?;
    Ok((lock, backup))
}

/// Atomically replace the running executable with the verified delta binary and spawn the
/// new executable directly with ZERO console/CMD/PowerShell popups.
pub fn apply_delta_and_relaunch(
    target_exe: &Path,
    staged_exe: &Path,
    patch_file: &Path,
) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    let (_lock, recovery) = linux_delta_backup(target_exe, staged_exe, patch_file)?;
    let backup_opt = match commit_delta_binary_replace(target_exe, staged_exe) {
        Ok(backup) => backup,
        Err(e) => {
            #[cfg(target_os = "linux")]
            let _ = fs::remove_file(recovery);
            return Err(e);
        }
    };

    let spawn_res = std::process::Command::new(target_exe)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();

    match spawn_res {
        Ok(_child) => {
            #[cfg(target_os = "linux")]
            if let Err(e) = fs::remove_file(&recovery) {
                tracing::warn!("Retained executable backup at {}: {e}", recovery.display());
            }
            let _ = fs::remove_file(patch_file);
            Ok(())
        }
        Err(err) => {
            #[cfg(target_os = "linux")]
            fs::rename(&recovery, target_exe).map_err(|e| {
                format!("Failed launching updated executable ({err}); failed restoring {} ({e}); previous version retained at {}", target_exe.display(), recovery.display())
            })?;
            // Roll back on Windows if spawning the newly installed executable fails.
            if let Some(backup) = backup_opt {
                let _ = fs::rename(target_exe, staged_exe);
                let _ = fs::rename(&backup, target_exe);
            }
            Err(format!(
                "Failed launching updated executable {}: {err}",
                target_exe.display()
            ))
        }
    }
}

/// Remove stale sibling backup/staging artifacts (`<exe>.old*`, `.<exe>.new.*`, `.<exe>.tmp.*`)
/// left behind after an in-place Windows/Linux delta self-replace.
pub fn cleanup_stale_update_artifacts_in_dir(dir: &Path, exe_name: &str) -> (usize, usize) {
    let old_exact = format!("{exe_name}.old");
    let old_prefix = format!("{exe_name}.old.");
    let new_prefix = format!(".{exe_name}.new.");
    let tmp_prefix = format!(".{exe_name}.tmp.");

    let Ok(entries) = fs::read_dir(dir) else {
        return (0, 0);
    };
    let mut removed = 0usize;
    let mut remaining = 0usize;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        // Only Windows generates the .old family. On Linux these may be
        // manual backups. Skip active staging files owned by other processes.
        let is_stale = if cfg!(target_os = "linux") {
            name_str.strip_prefix(&new_prefix)
                .or_else(|| name_str.strip_prefix(&tmp_prefix))
                .and_then(|pid| pid.parse::<u32>().ok())
                .is_some_and(|pid| matches!(fs::metadata(format!("/proc/{pid}")), Err(e) if e.kind() == std::io::ErrorKind::NotFound))
        } else {
            name_str.eq_ignore_ascii_case(&old_exact)
                || name_str.starts_with(&old_prefix)
                || name_str.starts_with(&new_prefix)
                || name_str.starts_with(&tmp_prefix)
        };
        if !is_stale {
            continue;
        }
        if fs::remove_file(entry.path()).is_ok() {
            removed += 1;
        } else {
            remaining += 1;
        }
    }
    (removed, remaining)
}

/// Sweep stale delta-update artifacts next to `current_exe` on startup.
///
/// If no stale files exist (the normal case), does zero background work. If any `.old`
/// executable is still held briefly by the exiting predecessor process on Windows, retries
/// silently in a tiny background thread for a few seconds until Windows releases the handle.
pub fn cleanup_stale_update_artifacts_async() {
    let Ok(current_exe) = std::env::current_exe() else {
        return;
    };
    let Some(dir) = current_exe.parent().map(Path::to_path_buf) else {
        return;
    };
    let Some(exe_name) = current_exe
        .file_name()
        .and_then(|s| s.to_str())
        .map(str::to_string)
    else {
        return;
    };

    let (removed, remaining) = cleanup_stale_update_artifacts_in_dir(&dir, &exe_name);
    if removed > 0 {
        tracing::info!("Cleaned up {removed} stale delta-update file(s) on startup");
    }
    if remaining == 0 {
        return;
    }

    let _ = std::thread::Builder::new()
        .name("dmrun-updater-cleanup".to_string())
        .spawn(move || {
            for _ in 0..12 {
                std::thread::sleep(Duration::from_millis(500));
                let (_, still_left) = cleanup_stale_update_artifacts_in_dir(&dir, &exe_name);
                if still_left == 0 {
                    break;
                }
            }
        });
}

/// Launch a verified installer in a detached background process so the current client
/// can cleanly exit immediately afterward.
pub fn launch_verified_installer(installer_path: &Path) -> Result<(), String> {
    if !installer_path.is_file() {
        return Err(format!(
            "Verified installer does not exist at {}",
            installer_path.display()
        ));
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        // NEVER combine `CREATE_NO_WINDOW` with `DETACHED_PROCESS`: they are mutually
        // exclusive in Win32 `CreateProcessW`, and `DETACHED_PROCESS` causes Windows 11
        // Terminal to pop up a visible console window for child utilities.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let current_exe = std::env::current_exe()
            .map_err(|e| format!("Failed locating current executable: {e}"))?;
        let pid = std::process::id();
        let parent_dir = installer_path.parent().unwrap_or_else(|| Path::new("."));

        // Primary: `wscript.exe //B //Nologo` is a native Windows GUI-subsystem host
        // (`IMAGE_SUBSYSTEM_WINDOWS_GUI`) — it NEVER allocates a console or Windows Terminal
        // tab, and uses real `WScript.Sleep` + WMI PID wait (zero `cmd.exe`/`find`/`timeout`).
        let vbs_script = render_windows_update_vbs(pid, installer_path, &current_exe)?;
        let vbs_path = parent_dir.join("dmrun-apply-update.vbs");
        fs::write(&vbs_path, encode_utf16le_bom(&vbs_script))
            .map_err(|e| format!("Failed writing update helper {}: {e}", vbs_path.display()))?;

        let wscript_spawn = std::process::Command::new("wscript.exe")
            .args(["//B", "//Nologo", &vbs_path.to_string_lossy()])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        if wscript_spawn.is_ok() {
            return Ok(());
        }
        let _ = fs::remove_file(&vbs_path);

        // Fallback (if VBScript optional feature is disabled on a future Windows build):
        // hidden PowerShell using `CREATE_NO_WINDOW` ONLY (never `DETACHED_PROCESS`).
        let ps_script = render_windows_update_ps(pid, installer_path, &current_exe)?;
        let utf16le: Vec<u8> = ps_script
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect();
        let encoded = encode_base64_standard(&utf16le);
        std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-ExecutionPolicy",
                "Bypass",
                "-EncodedCommand",
                &encoded,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed launching Windows update helper: {e}"))?;
        return Ok(());
    }

    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;

        let mut perms = fs::metadata(installer_path)
            .map_err(|e| format!("Failed reading installer permissions: {e}"))?
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(installer_path, perms)
            .map_err(|e| format!("Failed setting executable bit on installer: {e}"))?;

        let home_env = std::env::var("HOME").ok();
        let client_home_env = std::env::var("DMRUN_CLIENT_HOME").ok();
        let current_exe = std::env::current_exe().ok();
        let (prefix_opt, relaunch) = resolve_linux_update_targets(
            home_env.as_deref(),
            client_home_env.as_deref(),
            current_exe.as_deref(),
        );

        let script = "trap '' HUP; sleep 1; \
            if [ -n \"$2\" ]; then \"$1\" --yes --cli --prefix \"$2\"; else \"$1\" --yes --cli; fi && \
            if [ -n \"$3\" ] && [ -x \"$3\" ]; then exec \"$3\"; \
            elif [ -x \"$HOME/.local/bin/dmrun-client\" ]; then exec \"$HOME/.local/bin/dmrun-client\"; fi";

        std::process::Command::new("sh")
            .arg("-c")
            .arg(script)
            .arg("dmrun-updater")
            .arg(installer_path)
            .arg(prefix_opt.unwrap_or_default())
            .arg(&relaunch)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed launching Linux updater helper: {e}"))?;
        return Ok(());
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        Err(format!(
            "Automatic installer launch is not supported on OS '{}'",
            std::env::consts::OS
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(1);

    fn unique_temp_dir(prefix: &str) -> PathBuf {
        let seq = TEST_COUNTER.fetch_add(1, AtomicOrdering::Relaxed);
        std::env::temp_dir().join(format!("{prefix}-{}-{seq}", std::process::id()))
    }

    #[test]
    fn semver_parsing_and_comparison_covers_v_prefix_prerelease_and_build() {
        assert!(is_newer_version("0.1.0", "0.1.1").unwrap());
        assert!(is_newer_version("0.1.0", "v0.1.1").unwrap());
        assert!(is_newer_version("v0.1.0", "V0.2.0").unwrap());
        assert!(!is_newer_version("0.1.0", "0.1.0").unwrap());
        assert!(!is_newer_version("0.1.0", "v0.1.0+build.99").unwrap());
        assert!(!is_newer_version("0.2.0", "0.1.9").unwrap());

        // Prerelease precedence (SemVer 2.0.0)
        assert!(is_newer_version("0.1.0-alpha.1", "0.1.0-beta.1").unwrap());
        assert!(is_newer_version("0.1.0-beta.2", "0.1.0-beta.10").unwrap());
        assert!(is_newer_version("0.1.0-rc.1", "0.1.0").unwrap());
        assert!(!is_newer_version("0.1.0", "0.1.0-rc.9").unwrap());
        assert!(is_newer_version("0.1.0-1", "0.1.0-alpha").unwrap());
        assert!(is_newer_version("0.1.0-alpha", "0.1.0-alpha.1").unwrap());

        assert!(parse_semver("").is_err());
        assert!(parse_semver("not-a-version").is_err());
        assert!(parse_semver("0.1.0-").is_err());
    }

    #[test]
    fn release_json_parsing_and_platform_artifact_matching() {
        let manifest_json = serde_json::json!({
            "schema_version": 1,
            "version": "v0.1.2",
            "published_at": "2026-12-09T16:00:00Z",
            "release_notes": "Warm amber palette and built-in auto-updater.",
            "default_mirror": "cn",
            "mirrors": {
                "cn": {
                    "label": "区域镜像",
                    "base_url": "https://mirror.example.org/releases",
                    "files": [
                        {
                            "os": "windows",
                            "filename": "DMRun-Client-Setup-x86_64.exe",
                            "url": "https://mirror.example.org/releases/DMRun-Client-Setup-x86_64.exe",
                            "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                            "sizeBytes": 21665860
                        }
                    ]
                },
                "global": {
                    "label": "Global CDN",
                    "base_url": "https://dmrun.org/releases",
                    "files": []
                }
            },
            "artifacts": [
                {
                    "id": "windows-setup-x86_64",
                    "platform": "windows",
                    "arch": "x86_64",
                    "format": "exe",
                    "filename": "DMRun-Client-Setup-x86_64.exe",
                    "sha256": "",
                    "size_bytes": 0,
                    "urls": {
                        "cn": "https://mirror.example.org/releases/DMRun-Client-Setup-x86_64.exe",
                        "global": "https://dmrun.org/releases/DMRun-Client-Setup-x86_64.exe"
                    }
                },
                {
                    "id": "linux-installer-x86_64",
                    "platform": "linux",
                    "arch": "x86_64",
                    "format": "run",
                    "filename": "dmrun-client-linux-x86_64-installer.run",
                    "sha256": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                    "size_bytes": 29145129,
                    "urls": {
                        "cn": "https://mirror.example.org/releases/dmrun-client-linux-x86_64-installer.run",
                        "global": "https://dmrun.org/releases/dmrun-client-linux-x86_64-installer.run"
                    }
                }
            ]
        });

        let manifest = parse_release_manifest(&manifest_json).expect("parse manifest");
        assert_eq!(manifest.version, "0.1.2");
        assert_eq!(
            manifest.release_notes.as_deref(),
            Some("Warm amber palette and built-in auto-updater.")
        );

        let win = match_platform_artifact(&manifest, TargetPlatform::windows_x86_64())
            .expect("match windows installer");
        assert_eq!(win.filename, WINDOWS_X86_64_ASSET);
        // Inherited sha256 & size from mirrors.cn.files[] when artifacts[] left them blank!
        assert_eq!(
            win.sha256.as_deref(),
            Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
        );
        assert_eq!(win.size_bytes, 21_665_860);
        let cn_urls = resolve_artifact_download_urls(win, &manifest, true);
        assert_eq!(
            cn_urls,
            vec![
                "https://mirror.example.org/releases/DMRun-Client-Setup-x86_64.exe",
                "https://dmrun.org/releases/DMRun-Client-Setup-x86_64.exe",
            ]
        );
        let global_urls = resolve_artifact_download_urls(win, &manifest, false);
        assert_eq!(
            global_urls,
            vec![
                "https://dmrun.org/releases/DMRun-Client-Setup-x86_64.exe",
                "https://mirror.example.org/releases/DMRun-Client-Setup-x86_64.exe",
            ]
        );

        let lin = match_platform_artifact(&manifest, TargetPlatform::linux_x86_64())
            .expect("match linux installer");
        assert_eq!(lin.filename, LINUX_X86_64_ASSET);
        assert_eq!(lin.size_bytes, 29_145_129);

        // Unsupported OS/arch yields None cleanly.
        assert!(
            match_platform_artifact(
                &manifest,
                TargetPlatform {
                    os: "macos",
                    arch: "aarch64"
                }
            )
            .is_none()
        );
    }

    #[test]
    fn derive_release_endpoints_respects_configured_mirrors_and_maps_legacy_hosts() {
        let legacy = vec![
            "https://hub.dmrun.org/api/v1/servers".to_string(),
            "https://dl.dmrun.org/releases/latest.json".to_string(),
        ];
        assert_eq!(
            derive_release_endpoints(&legacy),
            vec![DEFAULT_GLOBAL_RELEASES_URL.to_string()]
        );

        let global_first = vec![
            "https://dmrun.org/api/v1/servers".to_string(),
            "https://mirror-cn.example/api/v1/servers".to_string(),
        ];
        assert_eq!(
            derive_release_endpoints(&global_first),
            vec![
                DEFAULT_GLOBAL_RELEASES_URL.to_string(),
                "https://mirror-cn.example/api/v1/releases".to_string(),
            ]
        );

        let custom = vec!["https://mirror.example.org/api/v1/servers".to_string()];
        assert_eq!(
            derive_release_endpoints(&custom),
            vec![
                "https://mirror.example.org/api/v1/releases".to_string(),
                DEFAULT_GLOBAL_RELEASES_URL.to_string(),
            ]
        );
    }

    #[test]
    fn sha256_verification_passes_and_fails_cleanly() {
        let dir = unique_temp_dir("dmrun-updater-sha-test");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("sample.bin");
        let payload = b"DMRun native auto-updater verified payload bytes";
        fs::write(&file, payload).unwrap();

        let expected = sha256_bytes_hex(payload);
        assert_eq!(expected.len(), 64);
        assert_eq!(verify_file_sha256(&file, &expected).unwrap(), expected);
        assert_eq!(
            verify_file_sha256(&file, &expected.to_ascii_uppercase()).unwrap(),
            expected
        );

        let wrong = "0".repeat(64);
        let err = verify_file_sha256(&file, &wrong).unwrap_err();
        assert!(err.contains("SHA-256 checksum mismatch"));

        // Parse GNU, BSD, and bare `.sha256` formats.
        let gnu = format!(
            "1111111111111111111111111111111111111111111111111111111111111111  other.zip\n\
             {expected} *dist/installers/DMRun-Client-Setup-x86_64.exe\n"
        );
        assert_eq!(
            parse_sha256_for_asset(&gnu, WINDOWS_X86_64_ASSET, false).as_deref(),
            Some(expected.as_str())
        );
        let bsd = format!("SHA256 ({LINUX_X86_64_ASSET}) = {expected}\n");
        assert_eq!(
            parse_sha256_for_asset(&bsd, LINUX_X86_64_ASSET, false).as_deref(),
            Some(expected.as_str())
        );
        assert_eq!(
            parse_sha256_for_asset(&format!("{expected}\n"), WINDOWS_X86_64_ASSET, true).as_deref(),
            Some(expected.as_str())
        );
        assert!(parse_sha256_for_asset(&format!("{expected}\n"), WINDOWS_X86_64_ASSET, false).is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn streaming_download_and_sha256_fallback_succeeds_and_rejects_tampered_binary() {
        let payload = vec![0x5Au8; 96 * 1024];
        let valid_sha = sha256_bytes_hex(&payload);
        let asset = LINUX_X86_64_ASSET.to_string();

        // Spawn a tiny local HTTP server serving the release manifest, installer, and `.sha256`.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{addr}");

        let payload_srv = payload.clone();
        let sha_srv = valid_sha.clone();
        let base_srv = base_url.clone();
        let server = std::thread::spawn(move || {
            for _ in 0..5 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut req_buf = [0u8; 2048];
                let n = stream.read(&mut req_buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&req_buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");

                let (status, ctype, body): (&str, &str, Vec<u8>) = match path {
                    "/api/v1/releases" => {
                        let json = serde_json::json!({
                            "version": "0.2.0",
                            "release_notes": "Test release",
                            "artifacts": [
                                {
                                    "platform": "linux",
                                    "arch": "x86_64",
                                    "format": "run",
                                    "filename": LINUX_X86_64_ASSET,
                                    "sha256": "",
                                    "size_bytes": payload_srv.len(),
                                    "url": format!("{base_srv}/releases/{LINUX_X86_64_ASSET}")
                                }
                            ]
                        })
                        .to_string();
                        ("200 OK", "application/json", json.into_bytes())
                    }
                    p if p == format!("/releases/{LINUX_X86_64_ASSET}") => {
                        ("200 OK", "application/octet-stream", payload_srv.clone())
                    }
                    p if p == format!("/releases/{LINUX_X86_64_ASSET}.sha256") => (
                        "200 OK",
                        "text/plain",
                        format!("{sha_srv}  {LINUX_X86_64_ASSET}\n").into_bytes(),
                    ),
                    _ => ("404 Not Found", "text/plain", b"not found".to_vec()),
                };
                let header = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&body);
            }
        });

        let outcome = check_for_updates_from_endpoints(
            "0.1.0",
            &[format!("{base_url}/api/v1/releases")],
            TargetPlatform::linux_x86_64(),
        )
        .expect("check succeeds");

        let UpdateCheckOutcome::Available(candidate) = outcome else {
            panic!("expected Available update");
        };
        assert_eq!(candidate.version, "0.2.0");
        assert_eq!(candidate.asset_name, asset);
        assert!(candidate.sha256.is_none()); // forces `.sha256` fallback!

        let tmp = unique_temp_dir("dmrun-updater-dl-test");
        let mut saw_downloading = false;
        let mut saw_verifying = false;
        let verified_path = download_and_verify_update(&candidate, &tmp, |ev| match ev {
            DownloadStageEvent::Downloading { .. } => saw_downloading = true,
            DownloadStageEvent::Verifying { .. } => saw_verifying = true,
        })
        .expect("download + fallback sha256 verify succeeds");

        assert!(saw_downloading);
        assert!(saw_verifying);
        assert!(verified_path.is_file());
        assert_eq!(fs::read(&verified_path).unwrap().len(), payload.len());

        // Now force a mismatched manifest sha256 and confirm the binary is deleted and rejected!
        let mut bad_candidate = candidate.clone();
        bad_candidate.sha256 = Some("f".repeat(64));
        let err = download_and_verify_update(&bad_candidate, &tmp, |_| {}).unwrap_err();
        assert!(err.contains("SHA-256 checksum mismatch"));
        assert!(!verified_path.exists());

        // Clean up the remaining server accept (send one harmless request or drop).
        let _ = ureq::get(&format!("{base_url}/done")).call();
        let _ = server.join();
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn windows_vbs_ps_helpers_and_linux_targets_render_cleanly() {
        let installer = Path::new(r"C:\Users\Alice\AppData\Local\Temp\dmrun-update-0.2.0\DMRun-Client-Setup-x86_64.exe");
        let exe = Path::new(r"C:\Users\Alice\AppData\Local\DMRunClient\dmrun-client.exe");

        let vbs = render_windows_update_vbs(4242, installer, exe).expect("render vbs");
        assert!(vbs.contains("pid = 4242"));
        assert!(vbs.contains("Win32_Process WHERE ProcessId = "));
        assert!(vbs.contains("WScript.Sleep 250"));
        assert!(vbs.contains(" /S /D=C:\\Users\\Alice\\AppData\\Local\\DMRunClient"));
        assert!(vbs.contains("shell.Run Chr(34) & inst & Chr(34) & nsisArgs, 0, True"));
        assert!(vbs.contains("shell.Run Chr(34) & exe & Chr(34), 1, False"));
        assert!(!vbs.contains("tasklist"));
        assert!(!vbs.contains("find /I"));
        assert!(!vbs.contains("timeout "));

        let utf16 = encode_utf16le_bom("你好");
        assert_eq!(&utf16[..2], &[0xFF, 0xFE]);

        let ps = render_windows_update_ps(4242, installer, exe).expect("render ps");
        assert!(ps.contains("Get-Process -Id 4242"));
        assert!(ps.contains("WaitForExit(15000)"));
        assert!(ps.contains("DMRun-Client-Setup-x86_64.exe"));
        assert!(ps.contains("-Wait -WindowStyle Hidden"));

        let (prefix, relaunch) = resolve_linux_update_targets(
            Some("/home/alice"),
            Some("/home/alice/.local/share/dmrun-client"),
            None,
        );
        assert_eq!(
            prefix.as_deref(),
            Some("/home/alice/.local/share/dmrun-client")
        );
        assert_eq!(relaunch, "/home/alice/.local/bin/dmrun-client");
    }

    #[test]
    fn updater_state_payload_matches_wire_contract() {
        let candidate = UpdateCandidate {
            version: "0.2.0".into(),
            asset_name: WINDOWS_X86_64_ASSET.into(),
            download_url: "https://dmrun.org/releases/DMRun-Client-Setup-x86_64.exe"
                .into(),
            fallback_urls: vec![],
            sha256: Some("a".repeat(64)),
            checksums_urls: vec![],
            total_bytes: 20_000_000,
            release_notes: Some("Notes".into()),
            delta: None,
        };
        let avail = UpdaterStatePayload::available("0.1.0", &candidate);
        let val = serde_json::to_value(&avail).unwrap();
        assert_eq!(val["t"], "updater_state");
        assert_eq!(val["status"], "available");
        assert_eq!(val["currentVersion"], "0.1.0");
        assert_eq!(val["latestVersion"], "0.2.0");
        assert_eq!(val["assetName"], WINDOWS_X86_64_ASSET);
        assert_eq!(
            val["downloadUrl"],
            "https://dmrun.org/releases/DMRun-Client-Setup-x86_64.exe"
        );
        assert_eq!(val["totalBytes"], 20_000_000);
        assert_eq!(val["releaseNotes"], "Notes");
        assert!(val.get("isDelta").is_none());
        assert!(val.get("error").is_none());

        let dl = UpdaterStatePayload::downloading("0.1.0", &candidate, 5_000_000, Some(20_000_000));
        let dl_val = serde_json::to_value(&dl).unwrap();
        assert_eq!(dl_val["status"], "downloading");
        assert_eq!(dl_val["progressPct"], 25.0);
        assert_eq!(dl_val["downloadedBytes"], 5_000_000);
        assert_eq!(dl_val["totalBytes"], 20_000_000);

        // Delta-enabled candidate exposes delta size, full size, and `isDelta: true`.
        let mut delta_cand = candidate.clone();
        delta_cand.delta = Some(DeltaCandidate {
            from_version: "0.1.0".into(),
            from_sha256: "1".repeat(64),
            to_sha256: "2".repeat(64),
            patch_sha256: "3".repeat(64),
            filename: "dmrun-client-windows-x86_64-0.1.0-to-0.2.0.dmrpatch".into(),
            download_url: "https://dmrun.org/releases/dmrun-client-windows-x86_64-0.1.0-to-0.2.0.dmrpatch".into(),
            fallback_urls: vec![],
            size_bytes: 1_250_000,
            format: "dmrpatch-v1".into(),
        });
        let d_avail = UpdaterStatePayload::available("0.1.0", &delta_cand);
        let d_val = serde_json::to_value(&d_avail).unwrap();
        assert_eq!(d_val["isDelta"], true);
        assert_eq!(d_val["updateMode"], "delta");
        assert_eq!(d_val["totalBytes"], 1_250_000);
        assert_eq!(d_val["fullTotalBytes"], 20_000_000);
        assert_eq!(
            d_val["assetName"],
            "dmrun-client-windows-x86_64-0.1.0-to-0.2.0.dmrpatch"
        );
    }

    #[test]
    fn incremental_delta_check_download_patch_replace_and_fallback_flow() {
        let dir = unique_temp_dir("dmrun-updater-delta-e2e");
        let exe_dir = dir.join("install");
        let tmp_dir = dir.join("tmp");
        fs::create_dir_all(&exe_dir).unwrap();
        fs::create_dir_all(&tmp_dir).unwrap();

        // Build synthetic v1 -> v2 binaries and a real `dmrpatch-v1` delta patch.
        let mut v1 = vec![0x41u8; 64 * 1024];
        for (i, b) in v1.iter_mut().enumerate() {
            *b = ((i * 31) ^ (i >> 3)) as u8;
        }
        let mut v2 = v1.clone();
        v2[1024..1040].copy_from_slice(b"dmrun-client 0.2");
        v2.extend_from_slice(b"trailing-new-section-v0.2.0");

        let full_installer_payload = vec![0x99u8; 128 * 1024];
        let full_installer_sha = sha256_bytes_hex(&full_installer_payload);

        let exe_path = exe_dir.join("dmrun-client");
        fs::write(&exe_path, &v1).unwrap();

        let patch_bytes = crate::delta_update::create_patch_bytes(&v1, &v2).unwrap();
        let (_, patch_meta) = crate::delta_update::inspect_patch_bytes(&patch_bytes).unwrap();
        let patch_filename = "dmrun-client-linux-x86_64-0.1.2-to-0.1.3.dmrpatch";

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{addr}");

        let patch_srv = patch_bytes.clone();
        let meta_srv = patch_meta.clone();
        let full_srv = full_installer_payload.clone();
        let full_sha_srv = full_installer_sha.clone();
        let base_srv = base_url.clone();

        let server = std::thread::spawn(move || {
            for _ in 0..16 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut req_buf = [0u8; 2048];
                let n = stream.read(&mut req_buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&req_buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                if path == "/done" {
                    let _ = stream.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                    );
                    break;
                }

                let (status, ctype, body): (&str, &str, Vec<u8>) = match path {
                    "/api/v1/releases" => {
                        let json = serde_json::json!({
                            "version": "0.1.3",
                            "release_notes": "Delta update test",
                            "artifacts": [
                                {
                                    "platform": "linux",
                                    "arch": "x86_64",
                                    "format": "run",
                                    "filename": LINUX_X86_64_ASSET,
                                    "sha256": full_sha_srv,
                                    "size_bytes": full_srv.len(),
                                    "url": format!("{base_srv}/releases/{LINUX_X86_64_ASSET}")
                                }
                            ],
                            "platforms": {
                                "linux-x86_64": {
                                    "deltas": [
                                        {
                                            "from_version": "0.1.2",
                                            "from_sha256": meta_srv.from_sha256,
                                            "to_sha256": meta_srv.to_sha256,
                                            "patch_sha256": meta_srv.patch_sha256,
                                            "size": meta_srv.size,
                                            "url": format!("{base_srv}/releases/{patch_filename}"),
                                            "format": "dmrpatch-v1"
                                        }
                                    ]
                                }
                            }
                        })
                        .to_string();
                        ("200 OK", "application/json", json.into_bytes())
                    }
                    p if p == format!("/releases/{patch_filename}") => {
                        ("200 OK", "application/octet-stream", patch_srv.clone())
                    }
                    p if p == format!("/releases/{LINUX_X86_64_ASSET}") => {
                        ("200 OK", "application/octet-stream", full_srv.clone())
                    }
                    "/releases/corrupt.dmrpatch" => {
                        ("200 OK", "application/octet-stream", b"CORRUPT-PATCH-BYTES".to_vec())
                    }
                    _ => ("404 Not Found", "text/plain", b"not found".to_vec()),
                };
                let header = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&body);
            }
        });

        // 1. Check matches the delta candidate because `exe_path` SHA-256 == `from_sha256`.
        let outcome = check_for_updates_with_exe(
            "0.1.2",
            &[format!("{base_url}/api/v1/releases")],
            TargetPlatform::linux_x86_64(),
            Some(&exe_path),
        )
        .expect("update check with delta succeeds");
        let UpdateCheckOutcome::Available(candidate) = outcome else {
            panic!("expected Available");
        };
        let delta = candidate.delta.as_ref().expect("delta candidate matched");
        assert_eq!(delta.filename, patch_filename);
        assert_eq!(delta.size_bytes, patch_meta.size);
        assert!(delta.size_bytes < candidate.total_bytes);

        // 2. Download + verify + apply delta -> staged binary is bit-identical to v2!
        let mut saw_delta_dl = false;
        let mut saw_delta_verify = false;
        let prepared = download_and_prepare_update_with_fallback(
            &candidate,
            Some(&exe_path),
            &tmp_dir,
            |ev| match ev {
                DownloadStageEvent::Downloading { is_delta, .. } if is_delta => saw_delta_dl = true,
                DownloadStageEvent::Verifying { is_delta, .. } if is_delta => {
                    saw_delta_verify = true
                }
                _ => {}
            },
        )
        .expect("delta download & apply succeeds");
        assert!(saw_delta_dl && saw_delta_verify);

        let PreparedUpdate::DeltaBinary {
            target_exe,
            staged_exe,
            patch_file,
            to_sha256,
        } = prepared
        else {
            panic!("expected PreparedUpdate::DeltaBinary");
        };
        assert_eq!(target_exe, exe_path);
        assert_eq!(to_sha256, patch_meta.to_sha256);
        assert_eq!(fs::read(&staged_exe).unwrap(), v2);
        assert!(patch_file.is_file());

        // 3. Atomic commit replaces `exe_path` with bit-identical `v2`!
        let _ = commit_delta_binary_replace(&target_exe, &staged_exe).expect("atomic swap");
        assert_eq!(fs::read(&exe_path).unwrap(), v2);
        assert!(!staged_exe.exists());

        // 4. Tampered delta patch triggers AUTOMATIC transparent fallback to full installer!
        fs::write(&exe_path, &v1).unwrap();
        let mut corrupt_cand = candidate.clone();
        corrupt_cand.delta.as_mut().unwrap().download_url =
            format!("{base_url}/releases/corrupt.dmrpatch");
        corrupt_cand.delta.as_mut().unwrap().fallback_urls.clear();

        let mut saw_full_fallback = false;
        let fallback_res = download_and_prepare_update_with_fallback(
            &corrupt_cand,
            Some(&exe_path),
            &tmp_dir,
            |ev| match ev {
                DownloadStageEvent::Downloading { is_delta: false, .. } => {
                    saw_full_fallback = true;
                }
                _ => {}
            },
        )
        .expect("tampered delta automatically falls back to verified full installer");
        assert!(saw_full_fallback);
        match fallback_res {
            PreparedUpdate::FullInstaller { installer_path } => {
                assert_eq!(fs::read(&installer_path).unwrap(), full_installer_payload);
            }
            PreparedUpdate::DeltaBinary { .. } => {
                panic!("expected fallback to FullInstaller on corrupt patch");
            }
        }

        // 5. Stale `.old` & `.new.*` cleanup sweeps old binaries without touching active exe!
        fs::write(exe_dir.join("dmrun-client.old"), b"old1").unwrap();
        fs::write(exe_dir.join("dmrun-client.old.1234"), b"old2").unwrap();
        fs::write(exe_dir.join(".dmrun-client.new.9999"), b"staged").unwrap();
        let (removed, remaining) = cleanup_stale_update_artifacts_in_dir(&exe_dir, "dmrun-client");
        if cfg!(target_os = "linux") {
            assert!(removed <= 1);
            assert_eq!(fs::read(exe_dir.join("dmrun-client.old")).unwrap(), b"old1");
            assert_eq!(fs::read(exe_dir.join("dmrun-client.old.1234")).unwrap(), b"old2");
        } else {
            assert_eq!(removed, 3);
        }
        assert_eq!(remaining, 0);
        assert!(exe_path.is_file());

        let _ = ureq::get(&format!("{base_url}/done")).call();
        let _ = server.join();
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_delta_launch_failure_rolls_back_without_clobbering_other_files() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = unique_temp_dir("dmrun-delta-recovery");
        fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("dmrun-client");
        let stage = dir.join("staged");
        let patch = dir.join("fixture.dmrpatch");
        let recovery = dir.join(format!(".dmrun-rollback-{}", std::process::id()));
        let old = b"#!/bin/sh\nexit 0\n";
        let bad = b"#!/dmrun-test-missing-interpreter\n";
        fs::write(&exe, old).unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(&stage, bad).unwrap();
        fs::write(&patch, crate::delta_update::create_patch_bytes(old, bad).unwrap()).unwrap();

        fs::write(&recovery, b"previous recovery").unwrap();
        assert!(apply_delta_and_relaunch(&exe, &stage, &patch).is_err());
        assert_eq!(fs::read(&recovery).unwrap(), b"previous recovery");
        fs::remove_file(&recovery).unwrap();
        let lock = File::open(&dir).unwrap();
        lock.try_lock().unwrap();
        assert!(apply_delta_and_relaunch(&exe, &stage, &patch).is_err());
        drop(lock);
        let alias = dir.join("link");
        symlink(&exe, &alias).unwrap();
        assert!(apply_delta_and_relaunch(&alias, &stage, &patch).is_err());
        assert!(alias.is_symlink());
        fs::write(&exe, b"newer generation").unwrap();
        assert!(apply_delta_and_relaunch(&exe, &stage, &patch).is_err());
        assert_eq!(fs::read(&exe).unwrap(), b"newer generation");
        fs::write(&exe, old).unwrap();
        fs::write(&stage, b"changed after verification").unwrap();
        assert!(apply_delta_and_relaunch(&exe, &stage, &patch).is_err());
        assert_eq!(fs::read(&exe).unwrap(), old);
        fs::write(&stage, bad).unwrap();
        let e = apply_delta_and_relaunch(&exe, &stage, &patch).unwrap_err();
        assert!(e.contains("Failed launching"), "{e}");
        assert_eq!(fs::read(&exe).unwrap(), old);
        assert!(std::process::Command::new(&exe).status().unwrap().success());
        assert!(patch.is_file());
        assert!(!recovery.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    fn encode_base64url_nopad(bytes: &[u8]) -> String {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut out = String::with_capacity((bytes.len() * 4).div_ceil(3));
        for chunk in bytes.chunks(3) {
            let b0 = chunk[0];
            let b1 = *chunk.get(1).unwrap_or(&0);
            let b2 = *chunk.get(2).unwrap_or(&0);
            out.push(TABLE[(b0 >> 2) as usize] as char);
            out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
            if chunk.len() > 1 {
                out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
            }
            if chunk.len() > 2 {
                out.push(TABLE[(b2 & 0x3f) as usize] as char);
            }
        }
        out
    }

    fn generate_test_ed25519_keypair() -> (ring::signature::Ed25519KeyPair, [u8; 32], String) {
        use ring::rand::SystemRandom;
        use ring::signature::{Ed25519KeyPair, KeyPair};
        let rng = SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).expect("generate ed25519 pkcs8");
        let pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("load ed25519 pair");
        let pub_bytes: [u8; 32] = pair
            .public_key()
            .as_ref()
            .try_into()
            .expect("32-byte ed25519 pubkey");
        let pub_hex = hex_lower(&pub_bytes);
        (pair, pub_bytes, pub_hex)
    }

    fn sign_manifest_json(
        raw: &serde_json::Value,
        pair: &ring::signature::Ed25519KeyPair,
        iss: &str,
        kid: &str,
    ) -> serde_json::Value {
        let parsed = parse_release_manifest(raw).expect("parse manifest before signing");
        let input = build_canonical_release_signing_input(&parsed, iss);
        let sig = pair.sign(input.as_bytes());
        let mut signed = raw.clone();
        signed["signature"] = serde_json::json!({
            "alg": "Ed25519",
            "schema": "dmrrel1",
            "iss": iss,
            "kid": kid,
            "sig": encode_base64url_nopad(sig.as_ref()),
        });
        signed
    }

    static UPDATER_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    struct ScopedEnvGuard<'a> {
        _lock: std::sync::MutexGuard<'a, ()>,
        saved: Vec<(&'static str, Option<String>)>,
    }

    impl<'a> ScopedEnvGuard<'a> {
        fn set(pairs: &[(&'static str, Option<&str>)]) -> Self {
            let lock = UPDATER_ENV_LOCK
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let mut saved = Vec::with_capacity(pairs.len());
            for &(key, val) in pairs {
                saved.push((key, std::env::var(key).ok()));
                // SAFETY: guarded by `UPDATER_ENV_LOCK` within updater tests.
                unsafe {
                    match val {
                        Some(v) => std::env::set_var(key, v),
                        None => std::env::remove_var(key),
                    }
                }
            }
            Self { _lock: lock, saved }
        }
    }

    impl Drop for ScopedEnvGuard<'_> {
        fn drop(&mut self) {
            for (key, prev) in self.saved.drain(..).rev() {
                // SAFETY: guarded by `UPDATER_ENV_LOCK` for the lifetime of `self`.
                unsafe {
                    match prev {
                        Some(v) => std::env::set_var(key, v),
                        None => std::env::remove_var(key),
                    }
                }
            }
        }
    }

    fn spawn_single_manifest_server(body: String) -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let url = format!("http://{addr}/api/v1/releases");
        let handle = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut req_buf = [0u8; 2048];
                let _ = stream.read(&mut req_buf);
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(body.as_bytes());
            }
        });
        (url, handle)
    }

    #[test]
    fn ed25519_signed_manifest_verifies_even_when_community_mirror_rewrites_urls() {
        let (pair, pub_bytes, _) = generate_test_ed25519_keypair();
        let win_sha = "1".repeat(64);
        let lin_sha = "2".repeat(64);
        let from_sha = "3".repeat(64);
        let to_sha = "4".repeat(64);
        let patch_sha = "5".repeat(64);

        // Intentionally supply artifacts in reverse ASCII order (`dmrun-...` before `DMRun-...`)
        // plus one artifact without a SHA-256 to prove canonical sorting & filtering.
        let origin_manifest = serde_json::json!({
            "schema_version": 1,
            "version": "0.2.0",
            "published_at": "2026-12-10T06:00:00Z",
            "default_mirror": "global",
            "mirrors": {
                "global": { "base_url": "https://dmrun.org/releases", "files": [] },
                "cn": { "base_url": "https://mirror.example.org/releases", "files": [] }
            },
            "artifacts": [
                {
                    "platform": "linux",
                    "arch": "x86_64",
                    "format": "run",
                    "filename": LINUX_X86_64_ASSET,
                    "sha256": lin_sha,
                    "size_bytes": 29_100_000,
                    "url": format!("https://dmrun.org/releases/{LINUX_X86_64_ASSET}")
                },
                {
                    "platform": "windows",
                    "arch": "x86_64",
                    "format": "exe",
                    "filename": WINDOWS_X86_64_ASSET,
                    "sha256": win_sha,
                    "size_bytes": 21_600_000,
                    "url": format!("https://dmrun.org/releases/{WINDOWS_X86_64_ASSET}")
                },
                {
                    "platform": "linux",
                    "arch": "x86_64",
                    "format": "tar.gz",
                    "filename": "unsigned-no-sha.tar.gz",
                    "sha256": "",
                    "size_bytes": 1234,
                    "url": "https://dmrun.org/releases/unsigned-no-sha.tar.gz"
                }
            ],
            "platforms": {
                "linux-x86_64": {
                    "deltas": [
                        {
                            "from_version": "0.1.3",
                            "from_sha256": from_sha,
                            "to_sha256": to_sha,
                            "patch_sha256": patch_sha,
                            "size_bytes": 420_000,
                            "filename": "dmrun-client-linux-x86_64-0.1.3-to-0.2.0.dmrpatch",
                            "url": "https://dmrun.org/releases/dmrun-client-linux-x86_64-0.1.3-to-0.2.0.dmrpatch",
                            "format": "dmrpatch-v1"
                        }
                    ]
                }
            }
        });

        let parsed_origin = parse_release_manifest(&origin_manifest).expect("parse origin");
        let canonical =
            build_canonical_release_signing_input(&parsed_origin, DMRUN_CANONICAL_ISSUER);
        let expected_canonical = format!(
            "dmrrel1\n\
             iss={DMRUN_CANONICAL_ISSUER}\n\
             version=0.2.0\n\
             artifact={WINDOWS_X86_64_ASSET}|{win_sha}|21600000\n\
             artifact={LINUX_X86_64_ASSET}|{lin_sha}|29100000\n\
             delta=dmrun-client-linux-x86_64-0.1.3-to-0.2.0.dmrpatch|{from_sha}|{to_sha}|{patch_sha}|420000"
        );
        assert_eq!(canonical, expected_canonical);

        let signed_origin =
            sign_manifest_json(&origin_manifest, &pair, DMRUN_CANONICAL_ISSUER, "dmrun-hub-1");

        // Community mirror rewrites all download URLs to its own origin while keeping the signature.
        let mut mirror_rewritten = signed_origin.clone();
        mirror_rewritten["default_mirror"] = serde_json::json!("cn");
        mirror_rewritten["mirrors"]["cn"]["base_url"] =
            serde_json::json!("https://mirror.community.example/releases");
        mirror_rewritten["mirrors"]["global"]["base_url"] =
            serde_json::json!("https://mirror.community.example/releases");
        mirror_rewritten["artifacts"][0]["url"] = serde_json::json!(format!(
            "https://mirror.community.example/releases/{LINUX_X86_64_ASSET}"
        ));
        mirror_rewritten["artifacts"][1]["url"] = serde_json::json!(format!(
            "https://mirror.community.example/releases/{WINDOWS_X86_64_ASSET}"
        ));
        mirror_rewritten["platforms"]["linux-x86_64"]["deltas"][0]["url"] = serde_json::json!(
            "https://mirror.community.example/releases/dmrun-client-linux-x86_64-0.1.3-to-0.2.0.dmrpatch"
        );

        let parsed_mirror = parse_release_manifest(&mirror_rewritten).expect("parse mirror");
        assert!(verify_manifest_signature(&parsed_mirror, &pub_bytes).is_ok());
        assert!(
            validate_manifest_for_endpoint(
                "https://mirror.community.example/api/v1/releases",
                &parsed_mirror,
                &pub_bytes,
                false,
            )
            .is_ok()
        );

        // Strict base64url validation rejects padding and non-canonical signatures.
        let mut padded_sig = parsed_mirror.clone();
        padded_sig.signature.as_mut().unwrap().sig.push('=');
        assert!(verify_manifest_signature(&padded_sig, &pub_bytes).is_err());

        // Canonical pubkey constant itself parses cleanly as 32 bytes.
        assert_eq!(
            parse_ed25519_pubkey_hex(DMRUN_CANONICAL_PUBKEY_HEX)
                .expect("canonical pubkey hex parses")
                .len(),
            32
        );
    }

    #[test]
    fn tampered_signed_manifest_fails_verification_and_fails_over_to_valid_mirror() {
        let (pair, pub_bytes, pub_hex) = generate_test_ed25519_keypair();
        let _env = ScopedEnvGuard::set(&[("DMRUN_UPDATER_PUBKEY_HEX", Some(&pub_hex))]);

        let real_sha = "a".repeat(64);
        let evil_sha = "b".repeat(64);
        let base_manifest = serde_json::json!({
            "schema_version": 1,
            "version": "0.2.0",
            "release_notes": "Signed release",
            "artifacts": [
                {
                    "platform": "linux",
                    "arch": "x86_64",
                    "format": "run",
                    "filename": LINUX_X86_64_ASSET,
                    "sha256": real_sha,
                    "size_bytes": 12_345_678,
                    "url": format!("https://dmrun.org/releases/{LINUX_X86_64_ASSET}")
                }
            ]
        });
        let valid_signed =
            sign_manifest_json(&base_manifest, &pair, DMRUN_CANONICAL_ISSUER, "dmrun-hub-1");

        // Case 1: Tampering artifact sha256 fails verification & automatically fails over to Server 2.
        let mut tampered_sha = valid_signed.clone();
        tampered_sha["artifacts"][0]["sha256"] = serde_json::json!(evil_sha);
        let parsed_tampered_sha = parse_release_manifest(&tampered_sha).unwrap();
        assert!(verify_manifest_signature(&parsed_tampered_sha, &pub_bytes).is_err());

        let (ep1, h1) = spawn_single_manifest_server(tampered_sha.to_string());
        let (ep2, h2) = spawn_single_manifest_server(valid_signed.to_string());
        let outcome = check_for_updates_with_exe(
            "0.1.0",
            &[ep1.clone(), ep2.clone()],
            TargetPlatform::linux_x86_64(),
            None,
        )
        .expect("check must fail over to valid signed mirror");
        let _ = h1.join();
        let _ = h2.join();

        let UpdateCheckOutcome::Available(cand) = outcome else {
            panic!("expected Available after failover");
        };
        assert_eq!(cand.version, "0.2.0");
        assert_eq!(cand.sha256.as_deref(), Some(real_sha.as_str()));
        let expected_ep2_base = endpoint_to_releases_base(&ep2).unwrap();
        assert_eq!(
            cand.download_url,
            format!("{expected_ep2_base}/{LINUX_X86_64_ASSET}")
        );

        // Case 2: Tampering manifest version also fails verification & fails over cleanly.
        let mut tampered_ver = valid_signed.clone();
        tampered_ver["version"] = serde_json::json!("9.9.9");
        let parsed_tampered_ver = parse_release_manifest(&tampered_ver).unwrap();
        assert!(verify_manifest_signature(&parsed_tampered_ver, &pub_bytes).is_err());

        let (ep3, h3) = spawn_single_manifest_server(tampered_ver.to_string());
        let (ep4, h4) = spawn_single_manifest_server(valid_signed.to_string());
        let outcome2 = check_for_updates_with_exe(
            "0.1.0",
            &[ep3, ep4],
            TargetPlatform::linux_x86_64(),
            None,
        )
        .expect("version tamper must fail over to valid signed mirror");
        let _ = h3.join();
        let _ = h4.join();
        let UpdateCheckOutcome::Available(cand2) = outcome2 else {
            panic!("expected Available after version-tamper failover");
        };
        assert_eq!(cand2.version, "0.2.0");

        // Case 3: When only a tampered mirror is configured, error reports invalid signature.
        let (ep5, h5) = spawn_single_manifest_server(tampered_sha.to_string());
        let err = check_for_updates_with_exe("0.1.0", &[ep5], TargetPlatform::linux_x86_64(), None)
            .unwrap_err();
        let _ = h5.join();
        assert!(
            err.contains("invalid release manifest signature"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn unsigned_community_mirror_rejected_while_first_party_and_loopback_stay_compatible() {
        assert!(is_first_party_release_endpoint(
            "https://dmrun.org/api/v1/releases"
        ));
        assert!(!is_first_party_release_endpoint(
            "https://mirror.example.org/api/v1/releases"
        ));
        assert!(is_first_party_release_endpoint(
            "http://127.0.0.1:8380/api/v1/releases"
        ));
        assert!(is_first_party_release_endpoint(
            "http://localhost:8380/api/v1/releases"
        ));
        assert!(is_first_party_release_endpoint(
            "http://[::1]:8380/api/v1/releases"
        ));
        assert!(!is_first_party_release_endpoint(
            "https://community.example.com/api/v1/releases"
        ));
        assert!(!is_first_party_release_endpoint(
            "https://dmrun.org.evil.example/api/v1/releases"
        ));

        let unsigned_json = serde_json::json!({
            "schema_version": 1,
            "version": "0.2.0",
            "artifacts": [
                {
                    "platform": "linux",
                    "arch": "x86_64",
                    "format": "run",
                    "filename": LINUX_X86_64_ASSET,
                    "sha256": "c".repeat(64),
                    "size_bytes": 1000,
                    "url": format!("https://community.example.com/releases/{LINUX_X86_64_ASSET}")
                }
            ]
        });
        let unsigned = parse_release_manifest(&unsigned_json).expect("parse unsigned");
        assert!(unsigned.signature.is_none());
        let pubkey = parse_ed25519_pubkey_hex(DMRUN_CANONICAL_PUBKEY_HEX).unwrap();

        // Third-party community mirror without signature is rejected by default.
        let err = validate_manifest_for_endpoint(
            "https://community.example.com/api/v1/releases",
            &unsigned,
            &pubkey,
            false,
        )
        .unwrap_err();
        assert_eq!(err, "unsigned community mirror release manifest rejected");

        // Explicit opt-in override permits unsigned community mirror when requested.
        assert!(
            validate_manifest_for_endpoint(
                "https://community.example.com/api/v1/releases",
                &unsigned,
                &pubkey,
                true,
            )
            .is_ok()
        );

        // First-party endpoints and loopback test servers remain backward-compatible.
        for ep in [
            "https://dmrun.org/api/v1/releases",
            "http://127.0.0.1:8380/api/v1/releases",
            "http://localhost:8380/api/v1/releases",
            "http://[::1]:8380/api/v1/releases",
        ] {
            assert!(
                validate_manifest_for_endpoint(ep, &unsigned, &pubkey, false).is_ok(),
                "expected backward-compatible acceptance for {ep}"
            );
        }
    }

    #[test]
    fn multi_mirror_download_prioritization_for_full_installers_and_deltas_retains_canonical_fallback()
    {
        assert_eq!(
            endpoint_to_releases_base("https://mirror.example.com/api/v1/releases?prefer=cn")
                .as_deref(),
            Some("https://mirror.example.com/releases")
        );
        assert_eq!(
            endpoint_to_releases_base("http://127.0.0.1:18380/custom/path").as_deref(),
            Some("http://127.0.0.1:18380/releases")
        );
        assert!(endpoint_to_releases_base("http://insecure.example.com/api/v1/releases").is_none());

        let from_sha = "1".repeat(64);
        let to_sha = "2".repeat(64);
        let patch_sha = "3".repeat(64);
        let delta_file = "dmrun-client-windows-x86_64-0.1.2-to-0.1.3.dmrpatch";

        // Community mirror rewrote manifest URLs to point only to itself.
        let manifest_json = serde_json::json!({
            "schema_version": 1,
            "version": "0.1.3",
            "default_mirror": "cn",
            "artifacts": [
                {
                    "platform": "windows",
                    "arch": "x86_64",
                    "format": "exe",
                    "filename": WINDOWS_X86_64_ASSET,
                    "sha256": "a".repeat(64),
                    "size_bytes": 22_000_000,
                    "url": format!("https://fast-mirror.example/releases/{WINDOWS_X86_64_ASSET}")
                }
            ],
            "platforms": {
                "windows-x86_64": {
                    "deltas": [
                        {
                            "from_version": "0.1.2",
                            "from_sha256": from_sha,
                            "to_sha256": to_sha,
                            "patch_sha256": patch_sha,
                            "size_bytes": 450_000,
                            "filename": delta_file,
                            "url": format!("https://fast-mirror.example/releases/{delta_file}"),
                            "format": "dmrpatch-v1"
                        }
                    ]
                }
            }
        });
        let manifest = parse_release_manifest(&manifest_json).expect("parse manifest");
        let artifact =
            match_platform_artifact(&manifest, TargetPlatform::windows_x86_64()).unwrap();

        let endpoints = vec![
            "https://fast-mirror.example/api/v1/releases".to_string(),
            "https://backup-mirror.example/api/v1/releases".to_string(),
            "https://regional-mirror.example/api/v1/releases".to_string(),
            DEFAULT_GLOBAL_RELEASES_URL.to_string(),
        ];
        let source_url = "https://fast-mirror.example/api/v1/releases";

        // Full installer prioritization: responding custom mirror first, other mirrors next, dmrun.org final fallback.
        let full_base = resolve_artifact_download_urls(artifact, &manifest, true);
        let full_urls = augment_mirror_download_urls(
            full_base,
            &artifact.filename,
            source_url,
            &endpoints,
            true,
        );
        assert_eq!(
            full_urls,
            vec![
                format!("https://fast-mirror.example/releases/{WINDOWS_X86_64_ASSET}"),
                format!("https://backup-mirror.example/releases/{WINDOWS_X86_64_ASSET}"),
                format!("https://regional-mirror.example/releases/{WINDOWS_X86_64_ASSET}"),
                format!("https://dmrun.org/releases/{WINDOWS_X86_64_ASSET}"),
            ]
        );

        // Delta prioritization matches the exact same custom-mirror-first + dmrun.org fallback ordering.
        let delta_cand = match_platform_delta_inner(
            &manifest,
            TargetPlatform::windows_x86_64(),
            &from_sha,
            artifact.size_bytes,
            true,
            Some(source_url),
            &endpoints,
        )
        .expect("delta matches");
        assert_eq!(
            delta_cand.download_url,
            format!("https://fast-mirror.example/releases/{delta_file}")
        );
        assert_eq!(
            delta_cand.fallback_urls,
            vec![
                format!("https://backup-mirror.example/releases/{delta_file}"),
                format!("https://regional-mirror.example/releases/{delta_file}"),
                format!("https://dmrun.org/releases/{delta_file}"),
            ]
        );

        // Even if endpoints only listed a single custom mirror, dmrun.org stays as final canonical fallback!
        let solo_endpoints = vec!["https://solo-mirror.example/api/v1/releases".to_string()];
        let solo_full = augment_mirror_download_urls(
            vec![format!(
                "https://solo-mirror.example/releases/{WINDOWS_X86_64_ASSET}"
            )],
            WINDOWS_X86_64_ASSET,
            "https://solo-mirror.example/api/v1/releases",
            &solo_endpoints,
            false,
        );
        assert_eq!(
            solo_full,
            vec![
                format!("https://solo-mirror.example/releases/{WINDOWS_X86_64_ASSET}"),
                format!("https://dmrun.org/releases/{WINDOWS_X86_64_ASSET}"),
            ]
        );
        let solo_delta = match_platform_delta_inner(
            &manifest,
            TargetPlatform::windows_x86_64(),
            &from_sha,
            artifact.size_bytes,
            false,
            Some("https://solo-mirror.example/api/v1/releases"),
            &solo_endpoints,
        )
        .expect("solo delta matches");
        assert_eq!(
            solo_delta.download_url,
            format!("https://solo-mirror.example/releases/{delta_file}")
        );
        assert_eq!(
            solo_delta.fallback_urls.last().map(String::as_str),
            Some(format!("https://dmrun.org/releases/{delta_file}").as_str())
        );

        // Checksum URLs include `<origin>/releases/SHA256SUMS` across configured mirrors deduplicated.
        let checksums = augment_mirror_checksum_urls(
            vec!["https://fast-mirror.example/releases/SHA256SUMS".to_string()],
            source_url,
            &endpoints,
        );
        assert_eq!(
            checksums,
            vec![
                "https://fast-mirror.example/releases/SHA256SUMS".to_string(),
                "https://backup-mirror.example/releases/SHA256SUMS".to_string(),
                "https://regional-mirror.example/releases/SHA256SUMS".to_string(),
                "https://dmrun.org/releases/SHA256SUMS".to_string(),
            ]
        );

        // Pure loopback endpoints stay offline (never inject live dmrun.org).
        let local_urls = augment_mirror_download_urls(
            vec![format!("http://127.0.0.1:41000/releases/{LINUX_X86_64_ASSET}")],
            LINUX_X86_64_ASSET,
            "http://127.0.0.1:41000/api/v1/releases",
            &["http://127.0.0.1:41000/api/v1/releases".to_string()],
            false,
        );
        assert_eq!(
            local_urls,
            vec![format!("http://127.0.0.1:41000/releases/{LINUX_X86_64_ASSET}")]
        );
    }

    #[test]
    fn stale_first_mirror_does_not_mask_newer_second_mirror_and_is_excluded_from_downloads() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        fn spawn_manifest_server(version: &'static str, payload: Vec<u8>) -> (String, std::thread::JoinHandle<()>) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let base = format!("http://{addr}");
            let base_srv = base.clone();
            let sha = sha256_bytes_hex(&payload);
            let manifest_body = serde_json::json!({
                "version": version,
                "artifacts": [
                    {
                        "platform": "linux",
                        "arch": "x86_64",
                        "filename": LINUX_X86_64_ASSET,
                        "sha256": sha,
                        "size_bytes": payload.len(),
                        "url": format!("{base_srv}/releases/{LINUX_X86_64_ASSET}")
                    }
                ]
            })
            .to_string();
            let handle = std::thread::spawn(move || {
                // Serve up to 3 requests then exit cleanly.
                let _ = listener.set_nonblocking(false);
                for _ in 0..3 {
                    let Ok((mut stream, _)) = listener.accept() else {
                        break;
                    };
                    let mut req_buf = [0u8; 2048];
                    let n = stream.read(&mut req_buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&req_buf[..n]);
                    let path = req
                        .lines()
                        .next()
                        .and_then(|l| l.split_whitespace().nth(1))
                        .unwrap_or("/");
                    if path == "/done" {
                        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nOK");
                        break;
                    }
                    let (status, ct, body): (&str, &str, Vec<u8>) = if path == "/api/v1/releases" {
                        ("200 OK", "application/json", manifest_body.as_bytes().to_vec())
                    } else if path == format!("/releases/{LINUX_X86_64_ASSET}") {
                        ("200 OK", "application/octet-stream", payload.clone())
                    } else {
                        ("404 Not Found", "text/plain", b"not found".to_vec())
                    };
                    let hdr = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes());
                    let _ = stream.write_all(&body);
                }
            });
            (base, handle)
        }

        let (stale_base, stale_h) = spawn_manifest_server("0.1.10", b"stale-0.1.10-binary".to_vec());
        let (fresh_base, fresh_h) = spawn_manifest_server("0.1.11", b"fresh-0.1.11-binary".to_vec());

        // Mirror #1 (e.g. lagging CN mirror) is still on 0.1.10; Mirror #2 (e.g. dmrun.org) has 0.1.11.
        let endpoints = vec![
            format!("{stale_base}/api/v1/releases"),
            format!("{fresh_base}/api/v1/releases"),
        ];
        let outcome = check_for_updates_with_exe(
            "0.1.10",
            &endpoints,
            TargetPlatform::linux_x86_64(),
            None,
        )
        .expect("check_for_updates should pick newer mirror");

        let UpdateCheckOutcome::Available(cand) = outcome else {
            panic!("expected Available(0.1.11), got {outcome:?}");
        };
        assert_eq!(cand.version, "0.1.11");
        assert!(
            cand.download_url.starts_with(&fresh_base),
            "expected download from fresh mirror {fresh_base}, got {}",
            cand.download_url
        );
        assert!(
            !cand.fallback_urls.iter().any(|u| u.starts_with(&stale_base)),
            "stale mirror origin {stale_base} should be excluded from fallback_urls: {:?}",
            cand.fallback_urls
        );

        let _ = ureq::get(&format!("{stale_base}/done")).call();
        let _ = ureq::get(&format!("{fresh_base}/done")).call();
        let _ = stale_h.join();
        let _ = fresh_h.join();
    }

    #[test]
    fn download_falls_back_to_next_mirror_on_sha256_mismatch() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        fn spawn_bin_server(payload: Vec<u8>) -> (String, std::thread::JoinHandle<()>) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let url = format!("http://{addr}/releases/{LINUX_X86_64_ASSET}");
            let handle = std::thread::spawn(move || {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut buf = [0u8; 1024];
                    let _ = stream.read(&mut buf);
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        payload.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes());
                    let _ = stream.write_all(&payload);
                }
            });
            (url, handle)
        }

        let good_payload = b"valid-v0.1.12-installer-bytes".to_vec();
        let good_sha = sha256_bytes_hex(&good_payload);
        let (bad_url, bad_h) = spawn_bin_server(b"stale-v0.1.10-installer-bytes".to_vec());
        let (good_url, good_h) = spawn_bin_server(good_payload.clone());

        let cand = UpdateCandidate {
            version: "0.1.12".to_string(),
            asset_name: LINUX_X86_64_ASSET.to_string(),
            download_url: bad_url,
            fallback_urls: vec![good_url],
            sha256: Some(good_sha),
            checksums_urls: vec![],
            total_bytes: good_payload.len() as u64,
            release_notes: None,
            delta: None,
        };
        let tmp = unique_temp_dir("dmrun-updater-sha-failover");
        let path = download_and_verify_update(&cand, &tmp, |_| {})
            .expect("should fall back to second mirror after checksum mismatch");
        assert_eq!(fs::read(&path).unwrap(), good_payload);

        let _ = fs::remove_dir_all(&tmp);
        let _ = bad_h.join();
        let _ = good_h.join();
    }

    #[test]
    fn windows_proxy_server_and_bypass_parsing_handles_vpn_formats() {
        assert_eq!(
            parse_windows_proxy_server("127.0.0.1:7890", "https").as_deref(),
            Some("http://127.0.0.1:7890")
        );
        assert_eq!(
            parse_windows_proxy_server("http=127.0.0.1:7890;https=127.0.0.1:7891;socks=127.0.0.1:7892", "https").as_deref(),
            Some("http://127.0.0.1:7891")
        );
        assert_eq!(
            parse_windows_proxy_server("http=127.0.0.1:7890;socks=127.0.0.1:7891", "https").as_deref(),
            Some("http://127.0.0.1:7890")
        );
        assert_eq!(
            parse_windows_proxy_server("socks=127.0.0.1:1080", "https"),
            None
        );

        let bypass = "localhost;127.*;10.*;*.corp.example;<local>";
        assert!(proxy_bypass_matches("localhost", bypass));
        assert!(proxy_bypass_matches("127.0.0.1", bypass));
        assert!(proxy_bypass_matches("mirror.corp.example", bypass));
        assert!(proxy_bypass_matches("intranet", bypass));
        assert!(!proxy_bypass_matches("dmrun.org", bypass));
    }
}
