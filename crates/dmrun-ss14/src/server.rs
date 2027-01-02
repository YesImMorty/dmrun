//! Pure-Rust SS14 / OpenDream session orchestrator (`Ss14Server`).
//!
//! Combines the ACZ HTTP discovery/download server ([`Ss14HttpServer`]), optional
//! SS14 Hub heartbeat advertiser ([`HubAdvertiser`]), non-blocking Lidgren UDP
//! transport ([`LidgrenServer`]), X25519 + XChaCha20-Poly1305 authentication &
//! encryption, `RobustToolbox 299.2.2` bootstrap handshake, content-addressed
//! appearance interning/GC, per-peer ECS diffing, and all `OpenDreamShared`
//! bidirectional game messages into one clean-room MIT server engine.

use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use blake2::digest::consts::U32;
use blake2::{Blake2b, Digest};
use uuid::Uuid;

use crate::crypto::{
    auth_hash_b64url, random_verify_token, NetEncryption, ServerKeyPair, SHARED_SECRET_LEN,
    VERIFY_TOKEN_LEN,
};
use crate::http::{
    AuthMode, ManifestStore, Ss14HttpConfig, Ss14HttpServer, Ss14StatusSnapshot,
};
use crate::hub::{AuthClient, HubAdvertiser, HubConfig, VerifiedSs14User, DEFAULT_AUTH_URL};
use crate::lidgren::{LidgrenConfig, LidgrenEvent, LidgrenServer, NetDeliveryMethod, PeerId};
use crate::netser::MappedStrings;
use crate::opendream::{
    AddClientImageEvent, AllVerbsEvent, AnimationEvent, AppearanceInterner, AtomClickedEvent,
    AtomDraggedEvent, ClientEntityEvent, DreamAppearance, ExecuteVerbEvent, FlickEvent,
    MouseAtomEvent, MsgAckLoadInterface, MsgAlert, MsgBrowse, MsgBrowseResource,
    MsgBrowseResourceRequest, MsgBrowseResourceResponse, MsgCommandRepeat, MsgFtp, MsgLink,
    MsgLoadInterface, MsgLookupResource, MsgLookupResourceResponse, MsgNotifyResourceUpdate,
    MsgOutput, MsgPrompt, MsgPromptList, MsgPromptResponse, MsgRequestResource, MsgResource,
    MsgSelectStatPanel, MsgSound, MsgSoundQuery, MsgSoundQueryResponse, MsgUpdateClientInfo,
    MsgUpdateStatPanels, MsgWinClone, MsgWinExists, MsgWinGet, MsgWinSet, PromptValue,
    RegisterVerbEvent, RemoveAppearancesEvent, RemoveClientImageEvent, RepeatVerbEvent, SoundData,
    Ss14PlayerScene, StatClickedEvent, UpdateClientVerbsEvent, VerbInfo, STANDARD_MOVEMENT_VERBS,
};
use crate::robust::{
    CvarValue, LoginType, MsgConVars, MsgEncryptionRequest, MsgEncryptionResponse, MsgEntity,
    MsgLoginStart, MsgLoginSuccess, MsgMapStrClientHandshake, MsgMapStrServerHandshake,
    MsgMapStrStrings, MsgPlayerList, MsgPlayerListReq, MsgState, MsgStateAck,
    MsgStateRequestFull, MsgStringTableEntries, MsgSyncTimeBase, MsgTransferAckInit,
    MsgTransferInit, PlayerListEntry, SessionStatus,
};
use crate::schema::ProtocolSchema;

type Blake2b256 = Blake2b<U32>;

/// Number of background worker threads executing HTTP `hasJoined` auth checks.
const AUTH_WORKER_COUNT: usize = 4;
/// Maximum queued background authentication checks before shedding load.
const AUTH_QUEUE_CAPACITY: usize = 64;
/// Bounded wait during server shutdown for auth worker threads before detaching.
const AUTH_SHUTDOWN_WAIT: Duration = Duration::from_secs(2);
/// Maximum time a non-`InGame` peer may stall in any single handshake stage.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(20);
/// Maximum total time a peer may spend before reaching `InGame`.
const MAX_TOTAL_HANDSHAKE_TIME: Duration = Duration::from_secs(60);
/// Minimum interval between client-requested full state resyncs (`MsgStateRequestFull`).
const FULL_STATE_REQUEST_COOLDOWN: Duration = Duration::from_secs(2);
/// Dedicated `ReliableOrdered` channel for bulk `MsgBrowseResourceResponse` payloads
/// so multi-MB TGUI bundles never head-of-line block channel 0 (`MsgState`, chat, input).
const BROWSE_RESOURCE_CHANNEL: u8 = 1;
/// Default LRU byte cap for dynamic (non-manifest) entries in [`ResourceRegistry`] (256 MiB).
pub const DEFAULT_MAX_DYNAMIC_RESOURCE_BYTES: usize = 256 * 1024 * 1024;
/// Per-peer LRU byte cap for pending `browse_rsc` payloads (64 MiB).
const DEFAULT_MAX_PEER_BROWSE_CACHE_BYTES: usize = 64 * 1024 * 1024;
/// Server-wide LRU byte cap for fallback `global_browse_cache` payloads (192 MiB).
const DEFAULT_MAX_GLOBAL_BROWSE_CACHE_BYTES: usize = 192 * 1024 * 1024;
/// Maximum distinct `browse_rsc` filenames remembered per peer for deduping.
const MAX_SENT_BROWSE_HASHES_PER_PEER: usize = 4096;
/// Maximum byte size of a visual resource classified into Lane 0 (Urgent Small Visuals).
const RESOURCE_LANE0_MAX_BYTES: usize = 64 * 1024;
/// Maximum Lane 0 (urgent small visual) resources dispatched per peer per poll.
const RESOURCE_LANE0_DISPATCH_PER_POLL: usize = 8;
/// Maximum `rel_unordered` pending frames (in-flight + queued) before Lane 1 pauses.
const RESOURCE_LANE1_MAX_PENDING_FRAMES: usize = 48;
/// Maximum `rel_unordered` pending frames (in-flight + queued) before Lane 2 (audio/media) pauses.
const RESOURCE_LANE2_MAX_PENDING_FRAMES: usize = 32;
/// Maximum queued resource IDs buffered per peer to bound memory against request floods.
const MAX_QUEUED_RESOURCE_REQUESTS_PER_PEER: usize = 4096;
/// Rate-limit window for warnings when a peer requests an unknown/evicted resource ID.
const MISSING_RESOURCE_WARN_WINDOW: Duration = Duration::from_secs(10);
/// Maximum unknown-resource warnings emitted per peer per rate-limit window.
const MISSING_RESOURCE_WARN_BURST: u32 = 5;

/// Priority lane for on-demand `MsgRequestResource` dispatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResourceLane {
    /// Lane 0: Small visual assets (`.dmi`/`.png`/`.jpg`/`.webp`/`.gif` or unknown non-audio `<= 64 KiB`).
    UrgentSmallVisual,
    /// Lane 1: Large visuals (`> 64 KiB`) and Web/UI assets (`.css`, `.js`, `.json`, `.html`, `.ttf`, `.otf`).
    LargeVisualOrUi,
    /// Lane 2: Audio & media bulk (`.ogg`, `.wav`, `.mp3`, `.mid`, `.flac`).
    AudioMediaBulk,
}

fn classify_resource_lane(path: Option<&str>, bytes: &[u8]) -> ResourceLane {
    let ext = path
        .and_then(|p| p.rsplit_once('.').map(|(_, e)| e))
        .map(str::to_ascii_lowercase);

    match ext.as_deref() {
        Some("ogg" | "wav" | "mp3" | "mid" | "midi" | "flac") => {
            return ResourceLane::AudioMediaBulk;
        }
        Some("css" | "js" | "mjs" | "json" | "html" | "htm" | "ttf" | "otf" | "woff" | "woff2") => {
            return ResourceLane::LargeVisualOrUi;
        }
        Some("dmi" | "png" | "jpg" | "jpeg" | "webp" | "gif") => {
            return if bytes.len() <= RESOURCE_LANE0_MAX_BYTES {
                ResourceLane::UrgentSmallVisual
            } else {
                ResourceLane::LargeVisualOrUi
            };
        }
        _ => {}
    }

    // Magic-byte fallback when path is absent or extensionless (e.g. dynamic [0x...] refs).
    if bytes.starts_with(b"OggS")
        || (bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WAVE")
        || bytes.starts_with(b"fLaC")
        || bytes.starts_with(b"MThd")
        || bytes.starts_with(b"ID3")
    {
        return ResourceLane::AudioMediaBulk;
    }

    if bytes.len() <= RESOURCE_LANE0_MAX_BYTES {
        ResourceLane::UrgentSmallVisual
    } else {
        ResourceLane::LargeVisualOrUi
    }
}

/// Per-peer 3-lane priority queue for `MsgRequestResource` responses with deduplication.
#[derive(Debug, Default)]
struct PeerResourceQueue {
    lane0_urgent: VecDeque<u32>,
    lane1_large_ui: VecDeque<u32>,
    lane2_audio: VecDeque<u32>,
    queued_ids: HashSet<u32>,
}

impl PeerResourceQueue {
    #[inline]
    fn is_empty(&self) -> bool {
        self.queued_ids.is_empty()
    }

    #[inline]
    fn has_lane0(&self) -> bool {
        !self.lane0_urgent.is_empty()
    }

    fn enqueue(&mut self, res_id: u32, lane: ResourceLane) -> bool {
        if self.queued_ids.len() >= MAX_QUEUED_RESOURCE_REQUESTS_PER_PEER {
            return false;
        }
        if !self.queued_ids.insert(res_id) {
            return false;
        }
        match lane {
            ResourceLane::UrgentSmallVisual => self.lane0_urgent.push_back(res_id),
            ResourceLane::LargeVisualOrUi => self.lane1_large_ui.push_back(res_id),
            ResourceLane::AudioMediaBulk => self.lane2_audio.push_back(res_id),
        }
        true
    }

    fn pop_lane0(&mut self) -> Option<u32> {
        let id = self.lane0_urgent.pop_front()?;
        self.queued_ids.remove(&id);
        Some(id)
    }

    fn pop_lane1(&mut self) -> Option<u32> {
        let id = self.lane1_large_ui.pop_front()?;
        self.queued_ids.remove(&id);
        Some(id)
    }

    fn pop_lane2(&mut self) -> Option<u32> {
        let id = self.lane2_audio.pop_front()?;
        self.queued_ids.remove(&id);
        Some(id)
    }
}

/// Compute raw 32-byte BLAKE2b-256 digest (used for `MsgBrowseResource.data_hash`).
pub fn blake2b_256_bytes(bytes: &[u8]) -> [u8; 32] {
    let digest = Blake2b256::digest(bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// Normalize a DM resource path for lookup (`/` separators, trimmed leading `/` and `./`, lowercase).
pub fn normalize_resource_lookup_key(raw: &str) -> String {
    let replaced = raw.replace('\\', "/");
    let mut s = replaced.trim();
    loop {
        if let Some(rest) = s.strip_prefix("./") {
            s = rest;
        } else if let Some(rest) = s.strip_prefix('/') {
            s = rest;
        } else {
            break;
        }
    }
    s.to_ascii_lowercase()
}

/// Normalize a BYOND verb command name for deduplication (lowercase, spaces/underscores -> hyphens).
fn normalize_verb_key(name: &str) -> String {
    name.trim().replace([' ', '_'], "-").to_ascii_lowercase()
}

/// Strip control characters, newlines, and HTML/path metacharacters from a username,
/// collapsing internal whitespace runs into single spaces.
fn strip_unsafe_username_chars(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(64));
    let mut last_was_space = false;
    for ch in raw.chars() {
        if ch.is_control()
            || matches!(ch, '<' | '>' | '&' | '"' | '\'' | '\\' | '/' | '`')
        {
            continue;
        }
        if ch.is_whitespace() {
            if !out.is_empty() && !last_was_space {
                out.push(' ');
                last_was_space = true;
            }
        } else {
            out.push(ch);
            last_was_space = false;
        }
    }
    out.trim().to_string()
}

/// Validate and sanitize an unauthenticated guest username to `2..=32` safe characters,
/// enforcing the `guest@` prefix under [`AuthMode::Optional`] so unauthenticated players
/// cannot impersonate authenticated SS14 accounts.
fn sanitize_guest_username(raw: &str, peer_id: PeerId, enforce_guest_prefix: bool) -> String {
    let mut cleaned = strip_unsafe_username_chars(raw);
    if enforce_guest_prefix {
        if cleaned
            .get(..6)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("guest@"))
        {
            cleaned = cleaned[6..].trim().to_string();
        }
        cleaned.retain(|c| c != '@');
        let base: String = cleaned.trim().chars().take(26).collect();
        let base = base.trim();
        if base.chars().count() < 2 {
            format!("guest@player{}", peer_id.0)
        } else {
            format!("guest@{base}")
        }
    } else {
        let base: String = cleaned.chars().take(32).collect();
        let base = base.trim();
        if base.chars().count() < 2 {
            format!("guest@{}", peer_id.0)
        } else {
            base.to_string()
        }
    }
}

/// Defensively sanitize an authenticated username returned by the SS14 auth server.
fn sanitize_verified_username(raw: &str, user_id: Uuid) -> String {
    let cleaned = strip_unsafe_username_chars(raw);
    let trimmed: String = cleaned.chars().take(32).collect();
    let trimmed = trimmed.trim();
    if trimmed.chars().count() < 2 {
        format!("user_{}", &user_id.simple().to_string()[..8])
    } else {
        trimmed.to_string()
    }
}

#[derive(Debug)]
struct ResourceEntry {
    bytes: Arc<[u8]>,
    path_key: Option<String>,
    is_dynamic: bool,
    last_used: u64,
}

/// Static + dynamic DM resource registry serving `MsgLookupResource` and `MsgRequestResource`.
///
/// Static manifest entries added via [`Self::insert_static`] are never evicted. Dynamic runtime
/// resources added via [`Self::register_dynamic`] or [`Self::upsert_dynamic_bytes`] are bounded
/// by an LRU byte cap (default `256 MiB`).
#[derive(Debug)]
pub struct ResourceRegistry {
    by_id: HashMap<u32, ResourceEntry>,
    path_to_id: HashMap<String, u32>,
    next_dynamic_id: u32,
    dynamic_bytes: usize,
    max_dynamic_bytes: usize,
    lru_clock: u64,
    lru_order: VecDeque<(u32, u64)>,
}

impl Default for ResourceRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ResourceRegistry {
    pub fn new() -> Self {
        Self::with_max_dynamic_bytes(DEFAULT_MAX_DYNAMIC_RESOURCE_BYTES)
    }

    /// Construct a registry with a custom LRU byte limit for dynamic resources.
    pub fn with_max_dynamic_bytes(max_dynamic_bytes: usize) -> Self {
        Self {
            by_id: HashMap::new(),
            path_to_id: HashMap::new(),
            next_dynamic_id: 1,
            dynamic_bytes: 0,
            max_dynamic_bytes,
            lru_clock: 0,
            lru_order: VecDeque::new(),
        }
    }

    /// Current total byte size of cached dynamic resources.
    #[inline]
    pub fn dynamic_bytes(&self) -> usize {
        self.dynamic_bytes
    }

    fn next_lru_stamp(&mut self) -> u64 {
        self.lru_clock = self.lru_clock.wrapping_add(1);
        self.lru_clock
    }

    fn record_dynamic_use(&mut self, id: u32, stamp: u64) {
        self.lru_order.push_back((id, stamp));
        let compact_threshold = self.by_id.len().saturating_mul(4).max(64);
        if self.lru_order.len() > compact_threshold {
            self.lru_order.retain(|&(entry_id, entry_stamp)| {
                self.by_id
                    .get(&entry_id)
                    .is_some_and(|e| e.is_dynamic && e.last_used == entry_stamp)
            });
        }
    }

    fn evict_dynamic_lru(&mut self, protected_id: Option<u32>) {
        while self.dynamic_bytes > self.max_dynamic_bytes {
            let Some((candidate_id, stamp)) = self.lru_order.pop_front() else {
                break;
            };
            if Some(candidate_id) == protected_id {
                // Keep the just-inserted/updated entry valid even if it exceeds max_dynamic_bytes alone.
                if self.by_id.get(&candidate_id).is_some_and(|e| e.is_dynamic && e.last_used == stamp) {
                    self.lru_order.push_back((candidate_id, stamp));
                }
                // Check whether any other dynamic entries remain to evict.
                let protected_bytes = self
                    .by_id
                    .get(&candidate_id)
                    .filter(|e| e.is_dynamic)
                    .map_or(0, |e| e.bytes.len());
                if self.dynamic_bytes <= protected_bytes {
                    break;
                }
                continue;
            }
            let is_live_match = self
                .by_id
                .get(&candidate_id)
                .is_some_and(|e| e.is_dynamic && e.last_used == stamp);
            if !is_live_match {
                continue;
            }
            if let Some(removed) = self.by_id.remove(&candidate_id) {
                self.dynamic_bytes = self.dynamic_bytes.saturating_sub(removed.bytes.len());
                if let Some(key) = removed.path_key {
                    if self.path_to_id.get(&key) == Some(&candidate_id) {
                        self.path_to_id.remove(&key);
                    }
                }
            }
        }
    }

    /// Mark an existing dynamic resource as recently used (e.g. when served to a client).
    pub fn touch_dynamic(&mut self, id: u32) {
        if self.by_id.get(&id).is_some_and(|e| e.is_dynamic) {
            let stamp = self.next_lru_stamp();
            if let Some(entry) = self.by_id.get_mut(&id) {
                entry.last_used = stamp;
            }
            self.record_dynamic_use(id, stamp);
        }
    }

    /// Insert a resource with an explicit non-zero ID (used for static manifest `Rsc/<id>` entries).
    pub fn insert_static(&mut self, id: u32, path: &str, bytes: Arc<[u8]>) {
        if id == 0 {
            return;
        }
        let key = normalize_resource_lookup_key(path);
        let path_key = (!key.is_empty()).then_some(key);
        if let Some(prev) = self.by_id.insert(
            id,
            ResourceEntry {
                bytes,
                path_key: path_key.clone(),
                is_dynamic: false,
                last_used: 0,
            },
        ) {
            if prev.is_dynamic {
                self.dynamic_bytes = self.dynamic_bytes.saturating_sub(prev.bytes.len());
            }
        }
        if let Some(k) = path_key {
            self.path_to_id.insert(k, id);
        }
        if id >= self.next_dynamic_id {
            self.next_dynamic_id = id.saturating_add(1);
        }
    }

    /// Register a dynamic resource (e.g. runtime-generated `/icon` or transcoded WAV),
    /// deduplicating by normalized `path` if already present.
    pub fn register_dynamic(&mut self, path: Option<&str>, bytes: Vec<u8>) -> u32 {
        let key = path.map(normalize_resource_lookup_key).filter(|k| !k.is_empty());
        let shared: Arc<[u8]> = Arc::from(bytes);
        if let Some(ref k) = key {
            if let Some(&existing) = self.path_to_id.get(k) {
                if let Some(entry) = self.by_id.get_mut(&existing) {
                    let old_len = entry.bytes.len();
                    let new_len = shared.len();
                    let is_dyn = entry.is_dynamic;
                    entry.bytes = shared;
                    if is_dyn {
                        self.dynamic_bytes =
                            self.dynamic_bytes.saturating_sub(old_len).saturating_add(new_len);
                        let stamp = self.next_lru_stamp();
                        if let Some(e) = self.by_id.get_mut(&existing) {
                            e.last_used = stamp;
                        }
                        self.record_dynamic_use(existing, stamp);
                        self.evict_dynamic_lru(Some(existing));
                    }
                    return existing;
                }
            }
        }
        let id = self.next_dynamic_id.max(1);
        self.next_dynamic_id = id.checked_add(1).expect("SS14 resource ID space exhausted");
        let stamp = self.next_lru_stamp();
        self.dynamic_bytes = self.dynamic_bytes.saturating_add(shared.len());
        self.by_id.insert(
            id,
            ResourceEntry {
                bytes: shared,
                path_key: key.clone(),
                is_dynamic: true,
                last_used: stamp,
            },
        );
        if let Some(k) = key {
            self.path_to_id.insert(k, id);
        }
        self.record_dynamic_use(id, stamp);
        self.evict_dynamic_lru(Some(id));
        id
    }

    /// Replace bytes for an existing resource ID.
    pub fn update_bytes(&mut self, id: u32, bytes: Vec<u8>) -> bool {
        if id == 0 {
            return false;
        }
        let shared: Arc<[u8]> = Arc::from(bytes);
        if let Some(entry) = self.by_id.get_mut(&id) {
            let old_len = entry.bytes.len();
            let new_len = shared.len();
            let is_dyn = entry.is_dynamic;
            entry.bytes = shared;
            if is_dyn {
                self.dynamic_bytes =
                    self.dynamic_bytes.saturating_sub(old_len).saturating_add(new_len);
                let stamp = self.next_lru_stamp();
                if let Some(e) = self.by_id.get_mut(&id) {
                    e.last_used = stamp;
                }
                self.record_dynamic_use(id, stamp);
                self.evict_dynamic_lru(Some(id));
            }
            return true;
        }
        let stamp = self.next_lru_stamp();
        self.dynamic_bytes = self.dynamic_bytes.saturating_add(shared.len());
        self.by_id.insert(
            id,
            ResourceEntry {
                bytes: shared,
                path_key: None,
                is_dynamic: true,
                last_used: stamp,
            },
        );
        self.record_dynamic_use(id, stamp);
        self.evict_dynamic_lru(Some(id));
        false
    }

    /// Inserts or updates a dynamic resource keyed by `key`, returning `(res_id, changed)`.
    ///
    /// - If `key` does not exist yet, allocates a new non-zero ID, inserts `bytes`, and returns
    ///   `(new_id, false)` (no existing clients can have cached this ID yet).
    /// - If `key` already exists with identical content, leaves it untouched and returns
    ///   `(existing_id, false)`.
    /// - If `key` already exists with different bytes, updates the stored bytes and returns
    ///   `(existing_id, true)` so callers can broadcast `MsgNotifyResourceUpdate`.
    pub fn upsert_dynamic_bytes(&mut self, key: &str, bytes: Arc<[u8]>) -> (i32, bool) {
        let norm = normalize_resource_lookup_key(key);
        if !norm.is_empty() {
            if let Some(&existing_id) = self.path_to_id.get(&norm) {
                if let Some(entry) = self.by_id.get(&existing_id) {
                    let unchanged =
                        Arc::ptr_eq(&entry.bytes, &bytes) || entry.bytes.as_ref() == bytes.as_ref();
                    let is_dyn = entry.is_dynamic;
                    if unchanged {
                        if is_dyn {
                            self.touch_dynamic(existing_id);
                        }
                        return (existing_id as i32, false);
                    }
                    let old_len = entry.bytes.len();
                    let new_len = bytes.len();
                    if let Some(entry_mut) = self.by_id.get_mut(&existing_id) {
                        entry_mut.bytes = bytes;
                    }
                    if is_dyn {
                        self.dynamic_bytes =
                            self.dynamic_bytes.saturating_sub(old_len).saturating_add(new_len);
                        let stamp = self.next_lru_stamp();
                        if let Some(entry_mut) = self.by_id.get_mut(&existing_id) {
                            entry_mut.last_used = stamp;
                        }
                        self.record_dynamic_use(existing_id, stamp);
                        self.evict_dynamic_lru(Some(existing_id));
                    }
                    return (existing_id as i32, true);
                }
            }
        }
        let id = self.next_dynamic_id.max(1);
        self.next_dynamic_id = id.checked_add(1).expect("SS14 resource ID space exhausted");
        let stamp = self.next_lru_stamp();
        let path_key = (!norm.is_empty()).then_some(norm.clone());
        self.dynamic_bytes = self.dynamic_bytes.saturating_add(bytes.len());
        self.by_id.insert(
            id,
            ResourceEntry {
                bytes,
                path_key,
                is_dynamic: true,
                last_used: stamp,
            },
        );
        if !norm.is_empty() {
            self.path_to_id.insert(norm, id);
        }
        self.record_dynamic_use(id, stamp);
        self.evict_dynamic_lru(Some(id));
        (id as i32, false)
    }

    /// Look up resource ID by path.
    pub fn lookup_path(&self, path: &str) -> Option<u32> {
        let key = normalize_resource_lookup_key(path);
        self.path_to_id.get(&key).copied()
    }

    /// Retrieve raw resource bytes by ID.
    pub fn get_bytes(&self, id: u32) -> Option<Arc<[u8]>> {
        self.by_id.get(&id).map(|e| Arc::clone(&e.bytes))
    }

    /// Retrieve raw resource bytes and optional normalized path key by ID.
    pub fn get_entry(&self, id: u32) -> Option<(Arc<[u8]>, Option<&str>)> {
        self.by_id
            .get(&id)
            .map(|e| (Arc::clone(&e.bytes), e.path_key.as_deref()))
    }

    /// Number of registered resources.
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }
}

#[derive(Debug)]
struct BrowseCacheEntry {
    bytes: Arc<[u8]>,
    hash: [u8; 32],
    stamp: u64,
}

/// Byte-bounded LRU cache for `browse_rsc` payloads.
#[derive(Debug)]
struct BrowseCache {
    entries: HashMap<String, BrowseCacheEntry>,
    total_bytes: usize,
    max_bytes: usize,
    clock: u64,
    lru: VecDeque<(String, u64)>,
}

impl BrowseCache {
    fn new(max_bytes: usize) -> Self {
        Self {
            entries: HashMap::new(),
            total_bytes: 0,
            max_bytes,
            clock: 0,
            lru: VecDeque::new(),
        }
    }

    fn get(&self, filename: &str) -> Option<(&Arc<[u8]>, [u8; 32])> {
        self.entries.get(filename).map(|e| (&e.bytes, e.hash))
    }

    fn remove(&mut self, filename: &str) -> Option<(Arc<[u8]>, [u8; 32])> {
        let entry = self.entries.remove(filename)?;
        self.total_bytes = self.total_bytes.saturating_sub(entry.bytes.len());
        Some((entry.bytes, entry.hash))
    }

    /// Insert or replace `filename` and evict least-recently-inserted entries beyond `max_bytes`.
    /// Returns the filenames evicted to satisfy the byte budget.
    fn insert(&mut self, filename: String, data: Arc<[u8]>, hash: [u8; 32]) -> Vec<String> {
        let new_len = data.len();
        self.clock = self.clock.wrapping_add(1);
        let stamp = self.clock;
        if let Some(old) = self.entries.insert(
            filename.clone(),
            BrowseCacheEntry {
                bytes: data,
                hash,
                stamp,
            },
        ) {
            self.total_bytes = self.total_bytes.saturating_sub(old.bytes.len());
        }
        self.total_bytes = self.total_bytes.saturating_add(new_len);
        self.lru.push_back((filename.clone(), stamp));
        let compact_threshold = self.entries.len().saturating_mul(4).max(64);
        if self.lru.len() > compact_threshold {
            self.lru
                .retain(|(k, s)| self.entries.get(k).is_some_and(|e| e.stamp == *s));
        }

        let mut evicted = Vec::new();
        while self.total_bytes > self.max_bytes {
            let Some((cand, cand_stamp)) = self.lru.pop_front() else {
                break;
            };
            if cand == filename {
                if self
                    .entries
                    .get(&cand)
                    .is_some_and(|e| e.stamp == cand_stamp)
                {
                    self.lru.push_back((cand, cand_stamp));
                }
                if self.total_bytes <= new_len {
                    break;
                }
                continue;
            }
            let is_live = self
                .entries
                .get(&cand)
                .is_some_and(|e| e.stamp == cand_stamp);
            if !is_live {
                continue;
            }
            if let Some(old) = self.entries.remove(&cand) {
                self.total_bytes = self.total_bytes.saturating_sub(old.bytes.len());
                evicted.push(cand);
            }
        }
        evicted
    }
}

/// Configuration for starting [`Ss14Server`].
#[derive(Debug, Clone)]
pub struct Ss14ServerConfig {
    /// IP address to bind both TCP HTTP and UDP Lidgren sockets on.
    pub bind_ip: IpAddr,
    /// Shared TCP + UDP port (`0` selects an ephemeral port shared by both TCP and UDP).
    pub port: u16,
    /// Path to static MIT `OpenDreamClient` `.zip` archive or unpacked directory.
    pub client_pack: PathBuf,
    /// SS14 authentication mode (`Optional`, `Required`, or `Disabled`).
    pub auth_mode: AuthMode,
    /// Base URL for `GET /api/session/hasJoined` verification.
    pub auth_server_url: String,
    /// Optional SS14 Hub URLs to advertise to (requires `public_address`).
    pub hub_urls: Vec<String>,
    /// Public `ss14://host:port/` address advertised to hubs and passed as `serverUrl` to auth.
    pub public_address: Option<String>,
    /// Simulation tick rate advertised in `net.tickrate` (default `20` Hz).
    pub tick_rate: u16,
    /// Initial server status snapshot served on `/status` and `/info`.
    pub status: Ss14StatusSnapshot,
    /// Preloaded world DM resources `(resource_id, normalized_path, raw_bytes)` injected
    /// into `ManifestStore` as `Rsc/<resource_id>` and into [`ResourceRegistry`].
    pub static_resources: Vec<(u32, String, Vec<u8>)>,
    /// Optional BYOND `.dmf` skin sent via `MsgLoadInterface` (auto-adapted via `adapt_dmf_for_opendream`).
    pub dmf_source: Option<String>,
    /// Additional world verbs pre-registered after the 9 standard movement verbs (`.north`..`.center`).
    pub initial_verbs: Vec<VerbInfo>,
    /// Optional extra strings seeded into `MappedStrings`.
    pub extra_mapped_strings: Vec<String>,
    /// Default DM icon tile size in pixels (`world.icon_size`, default `32`).
    pub icon_size: i32,
    /// Default viewport dimensions in tiles (`(view_x, view_y)`, default `(15, 15)`).
    pub default_view: (i32, i32),
    /// Maximum simultaneous peers (`net.max_connections`, default `256`).
    pub max_peers: usize,
    /// Low-level Lidgren transport settings.
    pub lidgren: LidgrenConfig,
    /// Optional fixed 32-byte X25519 secret key (for deterministic tests; `None` generates ephemeral OS key).
    pub server_secret_key: Option<[u8; 32]>,
}

impl Ss14ServerConfig {
    /// Construct a default configuration targeting `bind_ip:port` and `client_pack`.
    pub fn new(bind_ip: IpAddr, port: u16, client_pack: impl Into<PathBuf>) -> Self {
        Self {
            bind_ip,
            port,
            client_pack: client_pack.into(),
            auth_mode: AuthMode::Optional,
            auth_server_url: DEFAULT_AUTH_URL.to_string(),
            hub_urls: Vec::new(),
            public_address: None,
            tick_rate: 20,
            status: Ss14StatusSnapshot::new("DMRun Server", ""),
            static_resources: Vec::new(),
            dmf_source: None,
            initial_verbs: Vec::new(),
            extra_mapped_strings: Vec::new(),
            icon_size: 32,
            default_view: (15, 15),
            max_peers: 256,
            lidgren: LidgrenConfig::default(),
            server_secret_key: None,
        }
    }
}

/// High-level client session & gameplay events emitted by [`Ss14Server::poll`].
#[derive(Debug, Clone, PartialEq)]
pub enum Ss14ClientEvent {
    /// Peer completed authentication, bootstrap, and `MsgAckLoadInterface` and is now `InGame`.
    Joined {
        peer_id: PeerId,
        username: String,
        user_id: Uuid,
        ip: IpAddr,
        auth_verified: bool,
        hwids: Vec<String>,
    },
    /// Previously joined peer disconnected.
    Disconnected {
        peer_id: PeerId,
        reason: String,
    },
    /// `MsgTopic` (`byond://` / TGUI topic query).
    Topic {
        peer_id: PeerId,
        query: String,
    },
    /// `MsgLookupResource` for a DM reference like `[0xc000001]`, answered with `answer_resource_lookup`.
    ResourceRefLookup {
        peer_id: PeerId,
        reference: String,
    },
    /// `MsgPromptResponse` (answer to `MsgAlert`, `MsgPrompt`, `MsgPromptList`, `MsgWinGet`, or `MsgWinExists`).
    PromptResponse {
        peer_id: PeerId,
        prompt_id: i32,
        value: PromptValue,
    },
    /// `MsgSelectStatPanel` (player switched stat tab).
    SelectStatPanel {
        peer_id: PeerId,
        stat_panel: String,
    },
    /// `MsgSoundQueryResponse`.
    SoundQueryResponse {
        peer_id: PeerId,
        prompt_id: i32,
        sounds: Vec<SoundData>,
    },
    /// `MsgCommandRepeatStart` (`start = true`) / `MsgCommandRepeatStop` (`start = false`).
    CommandRepeat {
        peer_id: PeerId,
        start: bool,
        command: String,
    },
    /// `AtomClickedEvent` inside `MsgEntity`.
    AtomClicked {
        peer_id: PeerId,
        event: AtomClickedEvent,
    },
    /// `AtomDraggedEvent` inside `MsgEntity`.
    AtomDragged {
        peer_id: PeerId,
        event: AtomDraggedEvent,
    },
    /// `StatClickedEvent` inside `MsgEntity`.
    StatClicked {
        peer_id: PeerId,
        event: StatClickedEvent,
    },
    /// `MouseEnteredEvent` inside `MsgEntity`.
    MouseEntered {
        peer_id: PeerId,
        event: MouseAtomEvent,
    },
    /// `MouseExitedEvent` inside `MsgEntity`.
    MouseExited {
        peer_id: PeerId,
        event: MouseAtomEvent,
    },
    /// `MouseMoveEvent` inside `MsgEntity`.
    MouseMove {
        peer_id: PeerId,
        event: MouseAtomEvent,
    },
    /// `ExecuteVerbEvent` inside `MsgEntity` (with resolved verb name when registered).
    ExecuteVerb {
        peer_id: PeerId,
        event: ExecuteVerbEvent,
        verb_name: Option<String>,
    },
    /// `RegisterRepeatVerbEvent` inside `MsgEntity`.
    RegisterRepeatVerb {
        peer_id: PeerId,
        event: RepeatVerbEvent,
        verb_name: Option<String>,
    },
    /// `UnregisterRepeatVerbEvent` inside `MsgEntity`.
    UnregisterRepeatVerb {
        peer_id: PeerId,
        event: RepeatVerbEvent,
        verb_name: Option<String>,
    },
}

#[derive(Debug)]
enum PeerLifecycle {
    AwaitingLoginStart,
    AwaitingEncryptionResponse {
        login: MsgLoginStart,
        verify_token: [u8; VERIFY_TOKEN_LEN],
    },
    AwaitingAuthVerify {
        login: MsgLoginStart,
        shared_secret: [u8; SHARED_SECRET_LEN],
        requested_user_id: Uuid,
    },
    Bootstrapping {
        mapstr_done: bool,
        transfer_done: bool,
        bootstrap_sent: bool,
        player_list_requested: bool,
    },
    AwaitingInterfaceAck,
    InGame,
}

/// Lightweight performance & bandwidth counters reported by [`Ss14Server::perf_stats`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ss14PerfStats {
    /// Total peer state ticks flushed (`full_states_sent + delta_states_sent + empty_heartbeat_ticks`).
    pub ticks_flushed: u64,
    /// Number of full `MsgState` snapshots transmitted (`from_sequence = 0`).
    pub full_states_sent: u64,
    /// Number of non-empty incremental delta `MsgState` packets transmitted.
    pub delta_states_sent: u64,
    /// Number of zero-change idle heartbeat `MsgState` packets transmitted via fast path.
    pub empty_heartbeat_ticks: u64,
    /// Number of newly interned unique appearances (intern cache misses, excluding pinned `id = 0`).
    pub appearances_interned: u64,
    /// Number of `intern_appearance` calls satisfied from the interner cache.
    pub appearance_cache_hits: u64,
    /// Number of `MsgBrowseResource` notifications sent to peers.
    pub browse_rsc_sent: u64,
    /// Number of `send_browse_resource*` calls skipped because `(filename, hash)` was already sent.
    pub browse_rsc_deduped: u64,
    /// Number of `MsgResource` responses sent to peers.
    pub resources_sent: u64,
    /// Total UDP datagrams transmitted by the underlying Lidgren server.
    pub datagrams_sent: u64,
    /// Total UDP datagram payload bytes transmitted by the underlying Lidgren server.
    pub bytes_sent: u64,
}

/// Per-connection SS14 / OpenDream session state managed by [`Ss14Server`].
#[derive(Debug)]
pub struct Ss14Peer {
    peer_id: PeerId,
    addr: SocketAddr,
    lifecycle: PeerLifecycle,
    connected_at: Instant,
    lifecycle_entered_at: Instant,
    username: String,
    user_id: Uuid,
    patron_tier: Option<String>,
    auth_verified: bool,
    hwids: Vec<String>,
    joined_emitted: bool,
    scene: Ss14PlayerScene,
    last_acked_tick: u32,
    force_full_state: bool,
    last_full_state_request: Option<Instant>,
    entity_event_seq: u32,
    last_processed_input: u32,
    client_info: MsgUpdateClientInfo,
    browse_cache: BrowseCache,
    sent_browse_hashes: HashMap<String, [u8; 32]>,
    verb_ids: Vec<i32>,
    resource_queue: PeerResourceQueue,
    missing_resource_warn_count: u32,
    missing_resource_warn_window_start: Instant,
}

impl Ss14Peer {
    fn new(
        peer_id: PeerId,
        addr: SocketAddr,
        icon_size: i32,
        default_view: (i32, i32),
        initial_verb_count: usize,
        now: Instant,
    ) -> Self {
        let placeholder_uid = Uuid::nil();
        Self {
            peer_id,
            addr,
            lifecycle: PeerLifecycle::AwaitingLoginStart,
            connected_at: now,
            lifecycle_entered_at: now,
            username: String::new(),
            user_id: placeholder_uid,
            patron_tier: None,
            auth_verified: false,
            hwids: Vec::new(),
            joined_emitted: false,
            scene: Ss14PlayerScene::new(placeholder_uid, "", 1),
            last_acked_tick: 0,
            force_full_state: true,
            last_full_state_request: None,
            entity_event_seq: 1,
            last_processed_input: 0,
            client_info: MsgUpdateClientInfo::new(icon_size, default_view.0, default_view.1),
            browse_cache: BrowseCache::new(DEFAULT_MAX_PEER_BROWSE_CACHE_BYTES),
            sent_browse_hashes: HashMap::new(),
            verb_ids: (0..initial_verb_count as i32).collect(),
            resource_queue: PeerResourceQueue::default(),
            missing_resource_warn_count: 0,
            missing_resource_warn_window_start: now,
        }
    }

    fn should_log_missing_resource(&mut self, now: Instant) -> bool {
        if now.saturating_duration_since(self.missing_resource_warn_window_start)
            >= MISSING_RESOURCE_WARN_WINDOW
        {
            self.missing_resource_warn_window_start = now;
            self.missing_resource_warn_count = 0;
        }
        if self.missing_resource_warn_count < MISSING_RESOURCE_WARN_BURST {
            self.missing_resource_warn_count += 1;
            true
        } else {
            false
        }
    }

    #[inline]
    fn set_lifecycle(&mut self, next: PeerLifecycle, now: Instant) {
        self.lifecycle = next;
        self.lifecycle_entered_at = now;
    }

    #[inline]
    pub fn peer_id(&self) -> PeerId {
        self.peer_id
    }

    #[inline]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    #[inline]
    pub fn username(&self) -> &str {
        &self.username
    }

    #[inline]
    pub fn user_id(&self) -> Uuid {
        self.user_id
    }

    #[inline]
    pub fn is_in_game(&self) -> bool {
        matches!(self.lifecycle, PeerLifecycle::InGame)
    }

    #[inline]
    pub fn auth_verified(&self) -> bool {
        self.auth_verified
    }

    #[inline]
    pub fn last_acked_tick(&self) -> u32 {
        self.last_acked_tick
    }

    #[inline]
    pub fn scene(&self) -> &Ss14PlayerScene {
        &self.scene
    }

    #[inline]
    pub fn scene_mut(&mut self) -> &mut Ss14PlayerScene {
        &mut self.scene
    }

    #[inline]
    pub fn client_info(&self) -> MsgUpdateClientInfo {
        self.client_info
    }

    /// Force a full state resync (`from_sequence = 0`, `force_send_reliably = true`) on next flush.
    #[inline]
    pub fn request_full_state(&mut self) {
        self.force_full_state = true;
    }

    /// Advance the client's `last_processed_input` sequence number echoed in `GameState`.
    #[inline]
    pub fn set_last_processed_input(&mut self, seq: u32) {
        self.last_processed_input = seq;
    }

    fn next_event_seq(&mut self) -> u32 {
        let seq = self.entity_event_seq;
        self.entity_event_seq = self.entity_event_seq.wrapping_add(1).max(1);
        seq
    }
}

struct AuthVerifyRequest {
    peer_id: PeerId,
    user_id: Uuid,
    auth_hash: String,
    server_url: Option<String>,
}

struct AuthVerifyOutcome {
    peer_id: PeerId,
    result: Result<VerifiedSs14User, String>,
}

/// Complete pure-Rust SS14 / OpenDream session orchestrator.
pub struct Ss14Server {
    schema: &'static ProtocolSchema,
    keypair: ServerKeyPair,
    auth_mode: AuthMode,
    public_address: Option<String>,
    tick_rate: u16,
    max_peers: usize,
    icon_size: i32,
    default_view: (i32, i32),
    cached_load_interface_wire: Vec<u8>,

    start_time: Instant,
    current_tick: u32,
    mapped_strings: MappedStrings,
    manifest: Arc<ManifestStore>,
    status: Arc<RwLock<Ss14StatusSnapshot>>,
    http: Option<Ss14HttpServer>,
    hub: Option<HubAdvertiser>,
    lidgren: LidgrenServer,
    local_addr: SocketAddr,

    resources: ResourceRegistry,
    global_browse_cache: BrowseCache,
    appearances: AppearanceInterner,
    state_compressor: zstd::bulk::Compressor<'static>,
    scratch_peer_ids: Vec<PeerId>,
    scratch_state_raw: Vec<u8>,
    scratch_state_comp: Vec<u8>,
    scratch_state_wire: Vec<u8>,
    verbs: Vec<VerbInfo>,
    verb_index: HashMap<String, i32>,
    initial_verb_count: usize,
    base_hidden_verb_ids: Vec<i32>,
    peers: HashMap<PeerId, Ss14Peer>,
    pending_events: Vec<Ss14ClientEvent>,
    perf: Ss14PerfStats,

    auth_req_tx: Option<SyncSender<AuthVerifyRequest>>,
    auth_rx: Receiver<AuthVerifyOutcome>,
    auth_workers: Vec<thread::JoinHandle<()>>,
    auth_done_state: Arc<(Mutex<usize>, Condvar)>,
}

impl Ss14Server {
    /// Load the static MIT `OpenDreamClient` pack + preloaded DM resources, bind TCP HTTP
    /// and UDP Lidgren on the shared port, optionally launch `HubAdvertiser`, and start serving.
    pub fn start(mut config: Ss14ServerConfig) -> Result<Self> {
        let schema = ProtocolSchema::opendream_299_2_2();
        let keypair = match config.server_secret_key {
            Some(secret) => ServerKeyPair::from_secret_bytes(secret),
            None => ServerKeyPair::generate(),
        };

        // 1. Load static MIT OpenDreamClient pack into ManifestStore
        let mut manifest_builder = ManifestStore::builder();
        load_client_pack_into_manifest(&config.client_pack, &mut manifest_builder)?;

        // 2. Inject preloaded static world DM resources under Rsc/<id> + ResourceRegistry
        let mut resources = ResourceRegistry::new();
        for (res_id, path, bytes) in config.static_resources.drain(..) {
            if res_id == 0 {
                continue;
            }
            let shared: Arc<[u8]> = Arc::from(bytes);
            manifest_builder
                .add_rsc(res_id, shared.to_vec())
                .with_context(|| format!("failed to add static resource Rsc/{res_id} ({path})"))?;
            resources.insert_static(res_id, &path, shared);
        }

        let manifest = Arc::new(
            manifest_builder
                .build()
                .context("failed to build SS14 ACZ ManifestStore")?,
        );

        // 3. Synchronize status snapshot with server public key and auth mode
        config.status.server_pub_key_b64 = keypair.public_key_b64();
        config.status.auth_mode = config.auth_mode;
        config.status.players = 0;
        let status = Arc::new(RwLock::new(config.status));

        // 4. Bind TCP HTTP + UDP Lidgren on the SAME port (retry if port == 0 collides on UDP)
        config.lidgren.max_peers = config.max_peers.max(1);
        let (http, lidgren, local_addr) = bind_shared_http_and_udp(
            config.bind_ip,
            config.port,
            Arc::clone(&status),
            Arc::clone(&manifest),
            config.lidgren,
        )?;

        // 5. Optionally launch HubAdvertiser if public_address and hub_urls are both set
        let hub = match (&config.public_address, config.hub_urls.is_empty()) {
            (Some(addr), false) if !addr.trim().is_empty() => {
                let mut hub_cfg = HubConfig::new(addr.trim());
                hub_cfg.hub_urls = config.hub_urls.clone();
                Some(HubAdvertiser::start(hub_cfg).context("failed to start SS14 HubAdvertiser")?)
            }
            _ => None,
        };

        // 6. Initialize global verb registry (standard 9 movement verbs + initial world verbs)
        let mut verbs = Vec::new();
        let mut verb_index = HashMap::new();
        let mut base_hidden_verb_ids = Vec::new();
        for &mv in &STANDARD_MOVEMENT_VERBS {
            let id = verbs.len() as i32;
            verb_index.insert(normalize_verb_key(mv), id);
            base_hidden_verb_ids.push(id);
            verbs.push(VerbInfo::hidden_client_verb(mv));
        }
        for info in config.initial_verbs {
            let Some(raw_name) = info.name.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            let key = normalize_verb_key(raw_name);
            if verb_index.contains_key(&key) {
                continue;
            }
            let id = verbs.len() as i32;
            verb_index.insert(key, id);
            if info.hidden_attribute {
                base_hidden_verb_ids.push(id);
            }
            verbs.push(info);
        }

        let initial_verb_count = verbs.len();

        // 7. Build deterministic MappedStrings dictionary
        let mut seed_strings: Vec<String> = vec![
            "Map 1".into(),
            "Grid 1".into(),
            "Eye".into(),
            "mapwindow.map".into(),
            "outputwindow.output".into(),
            "Status".into(),
            "IC".into(),
            "OOC".into(),
            "Commands".into(),
            "Object".into(),
        ];
        for &mv in &STANDARD_MOVEMENT_VERBS {
            seed_strings.push(mv.to_string());
        }
        for v in &verbs {
            if let Some(name) = &v.name {
                seed_strings.push(name.clone());
            }
            if let Some(cat) = &v.category {
                if !cat.is_empty() {
                    seed_strings.push(cat.clone());
                }
            }
        }
        seed_strings.extend(config.extra_mapped_strings);
        let mapped_strings = MappedStrings::from_strings(seed_strings);

        // 8. Pre-encode MsgLoadInterface once at startup and initialize reusable Zstd compressor
        let cached_load_interface_wire = MsgLoadInterface::from_dmf(config.dmf_source.as_deref())
            .encode(schema)
            .context("failed to pre-encode MsgLoadInterface")?;
        let state_compressor = zstd::bulk::Compressor::new(0)
            .context("failed to initialize MsgState zstd compressor")?;

        // 9. Bounded background auth worker pool (only spawned when authentication is enabled)
        let (auth_tx, auth_rx) = mpsc::channel::<AuthVerifyOutcome>();
        let auth_done_state = Arc::new((Mutex::new(0usize), Condvar::new()));
        let mut auth_workers = Vec::new();
        let auth_req_tx = if config.auth_mode != AuthMode::Disabled {
            let auth_client = AuthClient::new(config.auth_server_url);
            let (req_tx, req_rx) = mpsc::sync_channel::<AuthVerifyRequest>(AUTH_QUEUE_CAPACITY);
            let shared_req_rx = Arc::new(Mutex::new(req_rx));
            for idx in 0..AUTH_WORKER_COUNT {
                let worker_rx = Arc::clone(&shared_req_rx);
                let worker_tx = auth_tx.clone();
                let worker_client = auth_client.clone();
                let done_state = Arc::clone(&auth_done_state);
                {
                    let (lock, _) = &*auth_done_state;
                    let mut rem = match lock.lock() {
                        Ok(g) => g,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                    *rem = rem.saturating_add(1);
                }
                let spawn_res = thread::Builder::new()
                    .name(format!("ss14-auth-worker-{idx}"))
                    .spawn(move || {
                        loop {
                            let req = {
                                let guard = match worker_rx.lock() {
                                    Ok(g) => g,
                                    Err(poisoned) => poisoned.into_inner(),
                                };
                                guard.recv()
                            };
                            let Ok(req) = req else {
                                break;
                            };
                            let result = worker_client
                                .verify_has_joined(
                                    req.user_id,
                                    &req.auth_hash,
                                    req.server_url.as_deref(),
                                )
                                .map_err(|e| e.to_string());
                            let _ = worker_tx.send(AuthVerifyOutcome {
                                peer_id: req.peer_id,
                                result,
                            });
                        }
                        let (lock, cvar) = &*done_state;
                        let mut rem = match lock.lock() {
                            Ok(g) => g,
                            Err(poisoned) => poisoned.into_inner(),
                        };
                        *rem = rem.saturating_sub(1);
                        if *rem == 0 {
                            cvar.notify_all();
                        }
                    });
                match spawn_res {
                    Ok(handle) => auth_workers.push(handle),
                    Err(err) => {
                        let (lock, cvar) = &*auth_done_state;
                        let mut rem = match lock.lock() {
                            Ok(g) => g,
                            Err(poisoned) => poisoned.into_inner(),
                        };
                        *rem = rem.saturating_sub(1);
                        if *rem == 0 {
                            cvar.notify_all();
                        }
                        return Err(err).context("failed to spawn SS14 auth worker thread");
                    }
                }
            }
            Some(req_tx)
        } else {
            None
        };

        Ok(Self {
            schema,
            keypair,
            auth_mode: config.auth_mode,
            public_address: config.public_address,
            tick_rate: config.tick_rate.max(1),
            max_peers: config.max_peers.max(1),
            icon_size: config.icon_size.max(1),
            default_view: config.default_view,
            cached_load_interface_wire,
            start_time: Instant::now(),
            current_tick: 1,
            mapped_strings,
            manifest,
            status,
            http: Some(http),
            hub,
            lidgren,
            local_addr,
            resources,
            global_browse_cache: BrowseCache::new(DEFAULT_MAX_GLOBAL_BROWSE_CACHE_BYTES),
            appearances: AppearanceInterner::new(),
            state_compressor,
            scratch_peer_ids: Vec::with_capacity(64),
            scratch_state_raw: Vec::with_capacity(4096),
            scratch_state_comp: Vec::with_capacity(4096),
            scratch_state_wire: Vec::with_capacity(4096),
            verbs,
            verb_index,
            initial_verb_count,
            base_hidden_verb_ids,
            peers: HashMap::new(),
            pending_events: Vec::new(),
            perf: Ss14PerfStats::default(),
            auth_req_tx,
            auth_rx,
            auth_workers,
            auth_done_state,
        })
    }

    /// Snapshot of cumulative performance and bandwidth counters.
    #[inline]
    pub fn perf_stats(&self) -> Ss14PerfStats {
        let mut stats = self.perf;
        stats.appearances_interned = self.appearances.interned_count();
        stats.appearance_cache_hits = self.appearances.cache_hits();
        stats.datagrams_sent = self.lidgren.datagrams_sent();
        stats.bytes_sent = self.lidgren.bytes_sent();
        stats
    }

    /// Bound shared TCP+UDP socket address.
    #[inline]
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Protocol schema used by this server (`OpenDream 299.2.2`).
    #[inline]
    pub fn schema(&self) -> &'static ProtocolSchema {
        self.schema
    }

    /// Server X25519 keypair.
    #[inline]
    pub fn keypair(&self) -> &ServerKeyPair {
        &self.keypair
    }

    /// Immutable ACZ manifest store served over HTTP.
    #[inline]
    pub fn manifest(&self) -> &Arc<ManifestStore> {
        &self.manifest
    }

    /// Pre-shared `MappedStrings` dictionary.
    #[inline]
    pub fn mapped_strings(&self) -> &MappedStrings {
        &self.mapped_strings
    }

    /// Current simulation tick counter (`>= 1`).
    #[inline]
    pub fn current_tick(&self) -> u32 {
        self.current_tick
    }

    /// Shared status snapshot lock for live updates.
    #[inline]
    pub fn status(&self) -> &Arc<RwLock<Ss14StatusSnapshot>> {
        &self.status
    }

    /// Update the live status snapshot in-place (preserving `server_pub_key_b64` and `auth_mode`).
    pub fn update_status(&self, f: impl FnOnce(&mut Ss14StatusSnapshot)) {
        let mut guard = match self.status.write() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        f(&mut guard);
        guard.server_pub_key_b64 = self.keypair.public_key_b64();
        guard.auth_mode = self.auth_mode;
    }

    /// Immutable reference to the resource registry.
    #[inline]
    pub fn resources(&self) -> &ResourceRegistry {
        &self.resources
    }

    /// Mutable reference to the resource registry.
    #[inline]
    pub fn resources_mut(&mut self) -> &mut ResourceRegistry {
        &mut self.resources
    }

    /// Register a dynamic resource and return its non-zero `u32` ID.
    pub fn register_dynamic_resource(&mut self, path: Option<&str>, bytes: Vec<u8>) -> u32 {
        self.resources.register_dynamic(path, bytes)
    }

    /// Broadcast `MsgNotifyResourceUpdate` for `res_id` to all `InGame` peers so clients
    /// that cached `res_id` re-fetch the updated bytes via `MsgRequestResource`.
    pub fn notify_resource_update(&mut self, res_id: i32) -> Result<()> {
        if res_id <= 0 {
            return Ok(());
        }
        let wire = MsgNotifyResourceUpdate {
            resource_id: res_id,
        }
        .encode(self.schema)?;
        let targets: Vec<PeerId> = self
            .peers
            .values()
            .filter(|p| p.is_in_game())
            .map(|p| p.peer_id)
            .collect();
        for peer_id in targets {
            let _ = self.send_reliable(peer_id, &wire);
        }
        Ok(())
    }

    /// Update raw bytes for an existing dynamic resource ID and broadcast
    /// `MsgNotifyResourceUpdate` to all `InGame` peers.
    pub fn update_and_notify_resource(&mut self, resource_id: u32, bytes: Vec<u8>) -> Result<()> {
        self.resources.update_bytes(resource_id, bytes);
        self.notify_resource_update(resource_id as i32)
    }

    /// Upsert a dynamic resource keyed by `key` via [`ResourceRegistry::upsert_dynamic_bytes`],
    /// automatically broadcasting `MsgNotifyResourceUpdate` to all `InGame` peers when an
    /// existing resource's content changed. Returns `(res_id, changed)`.
    pub fn upsert_dynamic_resource(&mut self, key: &str, bytes: Arc<[u8]>) -> Result<(i32, bool)> {
        let (res_id, changed) = self.resources.upsert_dynamic_bytes(key, bytes);
        if changed {
            self.notify_resource_update(res_id)?;
        }
        Ok((res_id, changed))
    }

    pub fn answer_resource_lookup(
        &mut self,
        peer_id: PeerId,
        path_or_ref: String,
        found: Option<i32>,
    ) {
        let resp = MsgLookupResourceResponse {
            resource_id: found.unwrap_or(0),
            resource_path_or_ref: path_or_ref,
            success: found.is_some(),
        };
        if let Ok(wire) = resp.encode(self.schema) {
            let _ = self.send_reliable_unordered(peer_id, &wire);
        }
    }

    /// Intern an appearance in the server's content-addressed [`AppearanceInterner`].
    pub fn intern_appearance(&mut self, appearance: DreamAppearance) -> u32 {
        self.appearances.intern(appearance)
    }

    /// Acquire an additional refcount on an existing appearance ID.
    pub fn acquire_appearance(&mut self, id: u32) -> bool {
        self.appearances.acquire(id)
    }

    /// Release one refcount on an appearance ID (`id = 0` remains pinned).
    pub fn release_appearance(&mut self, id: u32) {
        self.appearances.release(id);
    }

    /// Immutable reference to the underlying [`AppearanceInterner`].
    #[inline]
    pub fn appearances(&self) -> &AppearanceInterner {
        &self.appearances
    }

    /// Sweep all unreferenced appearances (refcount == 0, never `id = 0`) and
    /// send `RemoveAppearancesEvent` only to `InGame` peers that actually received
    /// one or more of the swept IDs.
    pub fn sweep_unused_appearances(&mut self) -> Result<usize> {
        let (count, mut per_client) = self.appearances.sweep_unused_for_clients();
        if count == 0 || per_client.is_empty() {
            return Ok(count);
        }
        let tick = self.current_tick;
        let mut targets: Vec<PeerId> = per_client
            .keys()
            .map(|&id| PeerId(id))
            .filter(|pid| self.peers.get(pid).is_some_and(Ss14Peer::is_in_game))
            .collect();
        targets.sort_unstable();
        for peer_id in targets {
            let Some(removed) = per_client.remove(&peer_id.0) else {
                continue;
            };
            let wire_res = {
                let Some(peer) = self.peers.get_mut(&peer_id) else {
                    continue;
                };
                let seq = peer.next_event_seq();
                let ev = RemoveAppearancesEvent {
                    appearances: removed,
                };
                ev.into_msg_entity(tick, seq, self.schema, &self.mapped_strings)
                    .encode(self.schema)
            };
            if let Err(err) = wire_res.and_then(|wire| self.send_reliable(peer_id, &wire)) {
                eprintln!(
                    "[dmrun-ss14] peer {} RemoveAppearancesEvent failed, disconnecting: {err:#}",
                    peer_id.0
                );
                self.disconnect_peer_internal(peer_id, "Appearance sync error", true);
            }
        }
        Ok(count)
    }

    /// Number of currently `InGame` peers.
    pub fn in_game_peer_count(&self) -> usize {
        self.peers.values().filter(|p| p.is_in_game()).count()
    }

    /// Total connected peers (including handshaking).
    pub fn peer_count(&self) -> usize {
        self.peers.len()
    }

    /// Immutable reference to a peer by ID.
    #[inline]
    pub fn peer(&self, peer_id: PeerId) -> Option<&Ss14Peer> {
        self.peers.get(&peer_id)
    }

    /// Mutable reference to a peer by ID.
    #[inline]
    pub fn peer_mut(&mut self, peer_id: PeerId) -> Option<&mut Ss14Peer> {
        self.peers.get_mut(&peer_id)
    }

    /// Mutable reference to a peer's [`Ss14PlayerScene`].
    #[inline]
    pub fn scene_mut(&mut self, peer_id: PeerId) -> Option<&mut Ss14PlayerScene> {
        self.peers.get_mut(&peer_id).map(|p| &mut p.scene)
    }

    /// Look up a registered verb's name by its numeric `verb_id`.
    pub fn verb_name(&self, verb_id: i32) -> Option<&str> {
        self.verb_info(verb_id).and_then(|v| v.name.as_deref())
    }

    /// Look up a registered [`VerbInfo`] by its numeric `verb_id`.
    pub fn verb_info(&self, verb_id: i32) -> Option<&VerbInfo> {
        usize::try_from(verb_id)
            .ok()
            .and_then(|idx| self.verbs.get(idx))
    }

    /// All globally registered verbs indexed by `verb_id`.
    #[inline]
    pub fn verbs(&self) -> &[VerbInfo] {
        &self.verbs
    }

    /// Register a new global verb (or return existing ID if already registered),
    /// broadcasting `RegisterVerbEvent` to all `InGame` peers when newly added.
    pub fn register_verb(&mut self, info: VerbInfo) -> Result<i32> {
        let name = info
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow!("cannot register verb with empty name"))?;
        let key = normalize_verb_key(name);
        if let Some(&existing) = self.verb_index.get(&key) {
            return Ok(existing);
        }
        let verb_id = self.verbs.len() as i32;
        self.verb_index.insert(key, verb_id);
        self.verbs.push(info.clone());

        let ev = RegisterVerbEvent {
            verb_id,
            verb_info: info,
        };
        let payload = ev.encode_payload(self.schema, &self.mapped_strings);
        let tick = self.current_tick;
        let targets: Vec<PeerId> = self
            .peers
            .values()
            .filter(|p| p.is_in_game())
            .map(|p| p.peer_id)
            .collect();
        for peer_id in targets {
            let wire_res = {
                let Some(peer) = self.peers.get_mut(&peer_id) else {
                    continue;
                };
                let seq = peer.next_event_seq();
                MsgEntity::system_message(tick, seq, payload.clone()).encode(self.schema)
            };
            if let Err(err) = wire_res.and_then(|wire| self.send_reliable(peer_id, &wire)) {
                eprintln!(
                    "[dmrun-ss14] peer {} RegisterVerbEvent failed, disconnecting: {err:#}",
                    peer_id.0
                );
                self.disconnect_peer_internal(peer_id, "Verb sync error", true);
            }
        }
        Ok(verb_id)
    }

    /// Update the active verb list granted to `peer_id` (always preserving the 9 standard
    /// hidden movement verbs and any pre-registered hidden client verbs like `KeyDown`/`KeyUp`).
    pub fn update_peer_verbs(&mut self, peer_id: PeerId, visible_verbs: &[VerbInfo]) -> Result<()> {
        let mut ids = self.base_hidden_verb_ids.clone();
        for verb in visible_verbs {
            let id = self.register_verb(verb.clone())?;
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        let Some(peer) = self.peers.get_mut(&peer_id) else {
            return Ok(());
        };
        if !peer.is_in_game() || peer.verb_ids == ids {
            return Ok(());
        }
        peer.verb_ids = ids.clone();
        let seq = peer.next_event_seq();
        let ev = UpdateClientVerbsEvent { verb_ids: ids };
        let wire = ev
            .into_msg_entity(self.current_tick, seq, self.schema, &self.mapped_strings)
            .encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    /// Disconnect a peer with `reason` and remove its session state.
    pub fn disconnect_peer(&mut self, peer_id: PeerId, reason: &str) {
        self.disconnect_peer_internal(peer_id, reason, false);
    }

    fn disconnect_peer_internal(&mut self, peer_id: PeerId, reason: &str, emit_event: bool) {
        let _ = self.lidgren.disconnect(peer_id, reason);
        self.appearances.remove_client(peer_id.0);
        if let Some(peer) = self.peers.remove(&peer_id) {
            self.sync_player_count();
            if emit_event && peer.joined_emitted {
                self.pending_events.push(Ss14ClientEvent::Disconnected {
                    peer_id,
                    reason: reason.to_string(),
                });
            }
        }
    }

    fn kick_duplicate_user_id(&mut self, incoming_peer_id: PeerId, user_id: Uuid) {
        if user_id.is_nil() {
            return;
        }
        let duplicates: Vec<PeerId> = self
            .peers
            .values()
            .filter(|p| p.peer_id != incoming_peer_id && p.user_id == user_id)
            .map(|p| p.peer_id)
            .collect();
        for dup_id in duplicates {
            self.disconnect_peer_internal(dup_id, "Logged in from another location", true);
        }
    }

    /// Advance the server's network loop, process incoming UDP packets and completed
    /// background auth verifications, and return all resulting [`Ss14ClientEvent`]s.
    pub fn poll(&mut self) -> Vec<Ss14ClientEvent> {
        self.poll_at(Instant::now())
    }

    /// Deterministic-clock variant of [`Self::poll`].
    pub fn poll_at(&mut self, now: Instant) -> Vec<Ss14ClientEvent> {
        let mut events = std::mem::take(&mut self.pending_events);

        // 1. Drain completed background auth server verifications without blocking UDP.
        while let Ok(outcome) = self.auth_rx.try_recv() {
            self.handle_auth_verify_outcome(outcome, now);
        }

        // 2. Poll Lidgren UDP transport (receives datagrams, sends ACKs/Pongs/retransmits, handles timeouts).
        let lidgren_events = self.lidgren.poll(now);
        for ev in lidgren_events {
            match ev {
                LidgrenEvent::Connected { peer_id, addr, .. } => {
                    let peer = Ss14Peer::new(
                        peer_id,
                        addr,
                        self.icon_size,
                        self.default_view,
                        self.initial_verb_count,
                        now,
                    );
                    self.peers.insert(peer_id, peer);
                }
                LidgrenEvent::Data {
                    peer_id, payload, ..
                } => {
                    self.handle_peer_data(peer_id, &payload, now, &mut events);
                }
                LidgrenEvent::Disconnected { peer_id, reason } => {
                    self.appearances.remove_client(peer_id.0);
                    if let Some(peer) = self.peers.remove(&peer_id) {
                        self.sync_player_count();
                        if peer.joined_emitted {
                            events.push(Ss14ClientEvent::Disconnected { peer_id, reason });
                        }
                    }
                }
            }
        }

        // 3. Disconnect non-InGame peers that stall in handshake stages beyond timeout.
        let timed_out: Vec<PeerId> = self
            .peers
            .values()
            .filter(|p| {
                !p.is_in_game()
                    && (now.saturating_duration_since(p.lifecycle_entered_at) >= HANDSHAKE_TIMEOUT
                        || now.saturating_duration_since(p.connected_at)
                            >= MAX_TOTAL_HANDSHAKE_TIME)
            })
            .map(|p| p.peer_id)
            .collect();
        for peer_id in timed_out {
            self.disconnect_peer_internal(peer_id, "Handshake timed out", true);
        }

        // 4. Pump per-peer 3-lane priority resource queues whenever `rel_unordered` has headroom.
        self.pump_all_resource_queues(now);

        if !self.pending_events.is_empty() {
            events.append(&mut self.pending_events);
        }

        events
    }

    fn dispatch_resource_to_peer(
        &mut self,
        peer_id: PeerId,
        res_id: u32,
        urgent: bool,
        now: Instant,
    ) -> bool {
        self.resources.touch_dynamic(res_id);
        let Some(bytes) = self.resources.get_bytes(res_id) else {
            if let Some(peer) = self.peers.get_mut(&peer_id) {
                if peer.should_log_missing_resource(now) {
                    eprintln!(
                        "[dmrun-ss14] peer {:?} queued resource id {res_id} was evicted before dispatch",
                        peer_id
                    );
                }
            }
            return false;
        };
        let resp = MsgResource {
            resource_id: res_id as i32,
            resource_data: bytes.to_vec(),
        };
        let Ok(wire) = resp.encode(self.schema) else {
            return false;
        };
        let queued = if urgent {
            self.lidgren
                .queue_reliable_unordered_urgent_at(peer_id, &wire, now)
        } else {
            self.lidgren.queue_at(
                peer_id,
                NetDeliveryMethod::ReliableUnordered,
                0,
                &wire,
                wire.len() * 8,
                now,
            )
        };
        if queued.is_ok() {
            self.perf.resources_sent = self.perf.resources_sent.saturating_add(1);
            true
        } else {
            false
        }
    }

    fn pump_peer_resource_queue(&mut self, peer_id: PeerId, now: Instant) {
        let has_queued = self
            .peers
            .get(&peer_id)
            .is_some_and(|p| !p.resource_queue.is_empty());
        if !has_queued {
            return;
        }

        let mut dispatched_lane0 = false;
        let mut dispatched_any = false;

        // Lane 0 (Urgent Small Visuals <= 64 KiB): ALWAYS dispatched first and inserted at the
        // front of `rel_unordered_send` so small icons preempt active bulk audio transfers.
        for _ in 0..RESOURCE_LANE0_DISPATCH_PER_POLL {
            let next_id = self
                .peers
                .get_mut(&peer_id)
                .and_then(|p| p.resource_queue.pop_lane0());
            let Some(res_id) = next_id else {
                break;
            };
            if self.dispatch_resource_to_peer(peer_id, res_id, true, now) {
                dispatched_lane0 = true;
                dispatched_any = true;
            }
        }

        // Lane 1 & Lane 2: only dispatched when Lane 0 is empty (and no Lane 0 burst just ran
        // this poll) and `rel_unordered` pending window depth has headroom.
        let lane0_empty = self
            .peers
            .get(&peer_id)
            .is_some_and(|p| !p.resource_queue.has_lane0());
        if !dispatched_lane0 && lane0_empty {
            let pending_frames = self
                .lidgren
                .peer(peer_id)
                .map_or(usize::MAX, |p| p.rel_unordered_pending_frames());
            if pending_frames < RESOURCE_LANE1_MAX_PENDING_FRAMES {
                let next_lane1 = self
                    .peers
                    .get_mut(&peer_id)
                    .and_then(|p| p.resource_queue.pop_lane1());
                if let Some(res_id) = next_lane1 {
                    if self.dispatch_resource_to_peer(peer_id, res_id, false, now) {
                        dispatched_any = true;
                    }
                } else if pending_frames < RESOURCE_LANE2_MAX_PENDING_FRAMES {
                    let next_lane2 = self
                        .peers
                        .get_mut(&peer_id)
                        .and_then(|p| p.resource_queue.pop_lane2());
                    if let Some(res_id) = next_lane2 {
                        if self.dispatch_resource_to_peer(peer_id, res_id, false, now) {
                            dispatched_any = true;
                        }
                    }
                }
            }
        }

        if dispatched_any {
            self.lidgren.flush_peer_now(peer_id);
        }
    }

    fn pump_all_resource_queues(&mut self, now: Instant) {
        let mut peer_ids = std::mem::take(&mut self.scratch_peer_ids);
        peer_ids.clear();
        peer_ids.extend(
            self.peers
                .iter()
                .filter(|(_, p)| !p.resource_queue.is_empty())
                .map(|(&id, _)| id),
        );
        for &peer_id in &peer_ids {
            self.pump_peer_resource_queue(peer_id, now);
        }
        peer_ids.clear();
        self.scratch_peer_ids = peer_ids;
    }

    /// Queue `MsgState` (plus `NewAppearancesEvent`, screen overlay, and client image
    /// events when changed) for a single `InGame` peer on the current tick WITHOUT
    /// immediately flushing UDP datagrams.
    ///
    /// Call [`Self::flush_peer_now`] or [`Self::flush_all_peers`] afterwards (or use
    /// [`Self::flush_peer_state`]) so queued state, animations, and flicks coalesce
    /// into minimal MTU-packed UDP datagrams. Returns `true` if a `MsgState` was queued.
    pub fn queue_peer_state(&mut self, peer_id: PeerId) -> Result<bool> {
        let Some(peer) = self.peers.get(&peer_id) else {
            return Ok(false);
        };
        if !peer.is_in_game() {
            return Ok(false);
        }
        let tick = self.current_tick;
        let ping_ms = self
            .lidgren
            .peer(peer_id)
            .map(|p| p.rtt().as_millis().min(i16::MAX as u128) as i16)
            .unwrap_or(0);
        let peer = self.peers.get_mut(&peer_id).unwrap();
        peer.scene.set_ping_ms(ping_ms);
        let force_full = peer.force_full_state || !peer.scene.has_sent_initial();
        if !force_full && !peer.scene.has_pending_changes() {
            let (from_seq, to_seq) = peer.scene.advance_empty_tick(tick);
            let last_input = peer.last_processed_input;
            let mut stack_buf = [0u8; 32];
            let len = MsgState::encode_empty_delta_into(
                from_seq,
                to_seq,
                last_input,
                self.schema,
                &mut stack_buf,
            )?;
            self.queue_reliable(peer_id, &stack_buf[..len])?;
            self.perf.ticks_flushed = self.perf.ticks_flushed.saturating_add(1);
            self.perf.empty_heartbeat_ticks = self.perf.empty_heartbeat_ticks.saturating_add(1);
            return Ok(true);
        }

        // 1. Queue NewAppearancesEvent with source_tick = 0 (GameTick.Zero) so
        //    ClientAppearanceSystem processes it immediately before ApplyGameState!
        //    On delta ticks, drain `dirty_appearance_ids` directly with zero intermediate Vec.
        let new_apps = if force_full {
            let required_ids = {
                let peer = self.peers.get_mut(&peer_id).unwrap();
                peer.scene.clear_dirty_appearance_ids();
                peer.scene.referenced_appearance_ids(true)
            };
            if required_ids.is_empty() {
                None
            } else {
                self.appearances
                    .drain_new_for_client(peer_id.0, required_ids)?
            }
        } else {
            let peer = self.peers.get_mut(&peer_id).unwrap();
            if peer.scene.dirty_appearance_ids().is_empty() {
                None
            } else {
                self.appearances
                    .drain_new_for_client(peer_id.0, peer.scene.drain_dirty_appearance_ids())?
            }
        };
        if let Some(new_apps) = new_apps {
            let seq = self.peers.get_mut(&peer_id).unwrap().next_event_seq();
            let wire = new_apps
                .into_msg_entity(0, seq, self.schema, &self.mapped_strings)
                .encode(self.schema)?;
            self.queue_reliable(peer_id, &wire)?;
        }

        // 2. Build full or incremental GameState + screen & client image overlay events
        let remove_tick = tick.saturating_sub(1);
        let diff = {
            let peer = self.peers.get_mut(&peer_id).unwrap();
            let diff = peer.scene.build_tick_diff(
                tick,
                peer.last_processed_input,
                force_full,
                self.schema,
            );
            peer.force_full_state = false;
            diff
        };

        // 3. Queue screen & client image removals BEFORE deleting their entities in MsgState
        for rem in &diff.screen_removes {
            let seq = self.peers.get_mut(&peer_id).unwrap().next_event_seq();
            let wire = rem
                .into_msg_entity(remove_tick, seq, self.schema, &self.mapped_strings)
                .encode(self.schema)?;
            self.queue_reliable(peer_id, &wire)?;
        }
        for rem in &diff.client_image_removes {
            let seq = self.peers.get_mut(&peer_id).unwrap().next_event_seq();
            let wire = rem
                .into_msg_entity(remove_tick, seq, self.schema, &self.mapped_strings)
                .encode(self.schema)?;
            self.queue_reliable(peer_id, &wire)?;
        }

        // 4. Queue MsgState (ReliableOrdered ch 0 guarantees strict ordering after NewAppearancesEvent
        //    and prevents silent delta baseline gaps on UDP packet loss), reusing server Compressor
        //    and scratch buffers for zero-allocation-after-warmup encoding.
        MsgState::new(diff.game_state).encode_with_compressor_into(
            self.schema,
            &self.mapped_strings,
            &mut self.state_compressor,
            &mut self.scratch_state_raw,
            &mut self.scratch_state_comp,
            &mut self.scratch_state_wire,
        )?;
        self.lidgren.queue_bytes(
            peer_id,
            NetDeliveryMethod::ReliableOrdered,
            0,
            &self.scratch_state_wire,
        )?;

        // 5. Queue screen & client image additions AFTER spawning their entities in MsgState
        for add in &diff.screen_adds {
            let seq = self.peers.get_mut(&peer_id).unwrap().next_event_seq();
            let wire = add
                .into_msg_entity(tick, seq, self.schema, &self.mapped_strings)
                .encode(self.schema)?;
            self.queue_reliable(peer_id, &wire)?;
        }
        for add in &diff.client_image_adds {
            let seq = self.peers.get_mut(&peer_id).unwrap().next_event_seq();
            let wire = add
                .into_msg_entity(tick, seq, self.schema, &self.mapped_strings)
                .encode(self.schema)?;
            self.queue_reliable(peer_id, &wire)?;
        }

        self.perf.ticks_flushed = self.perf.ticks_flushed.saturating_add(1);
        if force_full {
            self.perf.full_states_sent = self.perf.full_states_sent.saturating_add(1);
        } else {
            self.perf.delta_states_sent = self.perf.delta_states_sent.saturating_add(1);
        }

        Ok(true)
    }

    /// Flush `MsgState` (plus `NewAppearancesEvent`, screen overlay, and client image
    /// events when changed) for a single `InGame` peer on the current tick.
    ///
    /// Always emits a `MsgState` for every `InGame` peer — using a zero-allocation
    /// stack-buffer fast path for idle delta heartbeats so `Robust.Client`'s
    /// `ClientGameStateManager` fills its jitter buffer and continuously advances
    /// `CurTick` even on static maps. All sub-messages for a tick are queued onto the
    /// Lidgren peer and flushed together in one batched UDP send. Returns `true` if a
    /// `MsgState` was transmitted.
    pub fn flush_peer_state(&mut self, peer_id: PeerId) -> Result<bool> {
        let queued = self.queue_peer_state(peer_id)?;
        if queued {
            self.lidgren.flush_peer_now(peer_id);
        }
        Ok(queued)
    }

    /// Advance the server tick counter and queue a `MsgState` (full, delta, or empty
    /// heartbeat) for every `InGame` peer WITHOUT immediately flushing UDP datagrams.
    ///
    /// Call [`Self::flush_all_peers`] (or [`Self::flush_peer_now`]) after queueing any
    /// post-state animations/flicks to pack the entire tick into minimal UDP datagrams.
    pub fn queue_all_states(&mut self) -> Result<usize> {
        let mut peer_ids = std::mem::take(&mut self.scratch_peer_ids);
        peer_ids.clear();
        peer_ids.extend(
            self.peers
                .values()
                .filter(|p| p.is_in_game())
                .map(|p| p.peer_id),
        );
        if peer_ids.is_empty() {
            self.scratch_peer_ids = peer_ids;
            return Ok(0);
        }
        self.current_tick = self.current_tick.wrapping_add(1).max(1);
        let mut queued = 0usize;
        for &peer_id in &peer_ids {
            match self.queue_peer_state(peer_id) {
                Ok(true) => queued += 1,
                Ok(false) => {}
                Err(err) => {
                    eprintln!(
                        "[dmrun-ss14] peer {} state flush failed, disconnecting: {err:#}",
                        peer_id.0
                    );
                    self.disconnect_peer_internal(peer_id, "State transmission error", true);
                }
            }
        }
        peer_ids.clear();
        self.scratch_peer_ids = peer_ids;
        Ok(queued)
    }

    /// Advance the server tick counter and emit a `MsgState` (full, delta, or empty
    /// heartbeat) for every `InGame` peer. Returns the number of peers flushed.
    ///
    /// Per-peer encode/send errors are isolated: a failing peer is logged and disconnected
    /// without aborting state flushes for remaining peers.
    pub fn flush_all_states(&mut self) -> Result<usize> {
        let mut peer_ids = std::mem::take(&mut self.scratch_peer_ids);
        peer_ids.clear();
        peer_ids.extend(
            self.peers
                .values()
                .filter(|p| p.is_in_game())
                .map(|p| p.peer_id),
        );
        if peer_ids.is_empty() {
            self.scratch_peer_ids = peer_ids;
            return Ok(0);
        }
        self.current_tick = self.current_tick.wrapping_add(1).max(1);
        let mut sent = 0usize;
        for &peer_id in &peer_ids {
            match self.flush_peer_state(peer_id) {
                Ok(true) => sent += 1,
                Ok(false) => {}
                Err(err) => {
                    eprintln!(
                        "[dmrun-ss14] peer {} state flush failed, disconnecting: {err:#}",
                        peer_id.0
                    );
                    self.disconnect_peer_internal(peer_id, "State transmission error", true);
                }
            }
        }
        peer_ids.clear();
        self.scratch_peer_ids = peer_ids;
        Ok(sent)
    }

    /// Flush all queued outbound Lidgren frames for `peer_id` into minimal MTU-packed
    /// UDP datagrams (also piggybacking any pending ACKs). Returns `(datagrams_sent, bytes_sent)`.
    #[inline]
    pub fn flush_peer_now(&mut self, peer_id: PeerId) -> (u64, u64) {
        self.lidgren.flush_peer_now(peer_id)
    }

    /// Flush all queued outbound Lidgren frames across all connected peers into minimal
    /// MTU-packed UDP datagrams. Returns total `(datagrams_sent, bytes_sent)`.
    #[inline]
    pub fn flush_all_peers(&mut self) -> (u64, u64) {
        self.lidgren.flush_all_peers()
    }

    // ------------------------------------------------------------------------
    // Outbound OpenDream Gameplay / UI Message Senders (Immediate & Batched)
    // ------------------------------------------------------------------------

    /// Queue `MsgOutput` onto `peer_id` on `ReliableOrdered` channel 0 without flushing UDP.
    /// Call [`Self::flush_peer_now`] after queueing a batch to MTU-pack into minimal datagrams.
    pub fn queue_output(&mut self, peer_id: PeerId, msg: &MsgOutput) -> Result<()> {
        let wire = msg.encode(self.schema)?;
        self.queue_reliable(peer_id, &wire)
    }

    pub fn send_output(&mut self, peer_id: PeerId, msg: &MsgOutput) -> Result<()> {
        self.queue_output(peer_id, msg)?;
        self.lidgren.flush_peer_now(peer_id);
        Ok(())
    }

    /// Queue `MsgBrowse` onto `peer_id` on `ReliableOrdered` channel 0 without flushing UDP.
    pub fn queue_browse(&mut self, peer_id: PeerId, msg: &MsgBrowse) -> Result<()> {
        let wire = msg.encode(self.schema)?;
        self.queue_reliable(peer_id, &wire)
    }

    pub fn send_browse(&mut self, peer_id: PeerId, msg: &MsgBrowse) -> Result<()> {
        self.queue_browse(peer_id, msg)?;
        self.lidgren.flush_peer_now(peer_id);
        Ok(())
    }

    /// Batched variant of [`Self::send_browse_resource_shared`] that queues `MsgBrowseResource`
    /// without immediately flushing UDP. Returns `Ok(true)` if queued, `Ok(false)` if deduplicated.
    pub fn queue_browse_resource_shared(
        &mut self,
        peer_id: PeerId,
        filename: String,
        data: Arc<[u8]>,
        hash: [u8; 32],
    ) -> Result<bool> {
        let max_browse_payload = crate::lidgren::MAX_FRAGMENTED_BYTES.saturating_sub(1024);
        if data.len() > max_browse_payload {
            eprintln!(
                "[ss14] skipping oversized browse_rsc \"{filename}\" ({} bytes > {} byte limit)",
                data.len(),
                max_browse_payload
            );
            return Ok(false);
        }
        if let Some(peer) = self.peers.get_mut(&peer_id) {
            if peer.sent_browse_hashes.get(&filename) == Some(&hash) {
                self.perf.browse_rsc_deduped = self.perf.browse_rsc_deduped.saturating_add(1);
                return Ok(false);
            }
            let evicted = peer
                .browse_cache
                .insert(filename.clone(), Arc::clone(&data), hash);
            for old_name in evicted {
                peer.sent_browse_hashes.remove(&old_name);
            }
            if peer.sent_browse_hashes.len() >= MAX_SENT_BROWSE_HASHES_PER_PEER
                && !peer.sent_browse_hashes.contains_key(&filename)
            {
                peer.sent_browse_hashes.clear();
            }
            peer.sent_browse_hashes.insert(filename.clone(), hash);
        }
        // Mirror an `Arc` handle (zero payload copy) in the shared fallback cache so a single
        // large asset never orphans earlier pending requests on the same peer.
        let _ = self
            .global_browse_cache
            .insert(filename.clone(), Arc::clone(&data), hash);
        let wire = MsgBrowseResource {
            filename,
            data_hash: hash,
        }
        .encode(self.schema)?;
        self.queue_reliable(peer_id, &wire)?;
        self.perf.browse_rsc_sent = self.perf.browse_rsc_sent.saturating_add(1);
        Ok(true)
    }

    /// Cache a `browse_rsc` file with a precomputed BLAKE2b-256 `hash` for `peer_id`
    /// and notify `OpenDreamClient` via `MsgBrowseResource` ONLY if `(filename, hash)`
    /// differs from what was already sent to this peer.
    ///
    /// Returns `Ok(true)` if `MsgBrowseResource` was transmitted, or `Ok(false)` if
    /// deduplicated as a 0-byte no-op.
    pub fn send_browse_resource_shared(
        &mut self,
        peer_id: PeerId,
        filename: String,
        data: Arc<[u8]>,
        hash: [u8; 32],
    ) -> Result<bool> {
        let queued = self.queue_browse_resource_shared(peer_id, filename, data, hash)?;
        if queued {
            self.lidgren.flush_peer_now(peer_id);
        }
        Ok(queued)
    }

    /// Batched variant of [`Self::send_browse_resource`] without immediately flushing UDP.
    pub fn queue_browse_resource(
        &mut self,
        peer_id: PeerId,
        filename: String,
        data: Arc<[u8]>,
    ) -> Result<()> {
        let cached_hash = self
            .peers
            .get(&peer_id)
            .and_then(|p| p.browse_cache.get(&filename))
            .filter(|(cached, _)| Arc::ptr_eq(cached, &data))
            .map(|(_, h)| h)
            .or_else(|| {
                self.global_browse_cache
                    .get(&filename)
                    .filter(|(cached, _)| Arc::ptr_eq(cached, &data))
                    .map(|(_, h)| h)
            });
        let data_hash = cached_hash.unwrap_or_else(|| blake2b_256_bytes(&data));
        let _ = self.queue_browse_resource_shared(peer_id, filename, data, data_hash)?;
        Ok(())
    }

    /// Cache a `browse_rsc` file for `peer_id` and notify `OpenDreamClient` via `MsgBrowseResource`,
    /// deduplicating unchanged `(filename, hash)` notifications and reusing cached hashes when
    /// the same `Arc<[u8]>` buffer is shared across peers.
    pub fn send_browse_resource(
        &mut self,
        peer_id: PeerId,
        filename: String,
        data: Arc<[u8]>,
    ) -> Result<()> {
        let cached_hash = self
            .peers
            .get(&peer_id)
            .and_then(|p| p.browse_cache.get(&filename))
            .filter(|(cached, _)| Arc::ptr_eq(cached, &data))
            .map(|(_, h)| h)
            .or_else(|| {
                self.global_browse_cache
                    .get(&filename)
                    .filter(|(cached, _)| Arc::ptr_eq(cached, &data))
                    .map(|(_, h)| h)
            });
        let data_hash = cached_hash.unwrap_or_else(|| blake2b_256_bytes(&data));
        let _ = self.send_browse_resource_shared(peer_id, filename, data, data_hash)?;
        Ok(())
    }

    /// Store a file in the server-wide fallback `browse_rsc` cache (computing and caching its
    /// BLAKE2b-256 hash once).
    pub fn register_global_browse_resource(&mut self, filename: String, data: Arc<[u8]>) {
        if let Some((existing, _)) = self.global_browse_cache.get(&filename) {
            if Arc::ptr_eq(existing, &data) {
                return;
            }
        }
        let hash = blake2b_256_bytes(&data);
        let _ = self.global_browse_cache.insert(filename, data, hash);
    }

    /// Store a file with a precomputed BLAKE2b-256 hash in the server-wide fallback `browse_rsc` cache.
    pub fn register_global_browse_resource_with_hash(
        &mut self,
        filename: String,
        data: Arc<[u8]>,
        hash: [u8; 32],
    ) {
        let _ = self.global_browse_cache.insert(filename, data, hash);
    }

    /// Queue `MsgSound` onto `peer_id` on `ReliableOrdered` channel 0 without flushing UDP.
    pub fn queue_sound(&mut self, peer_id: PeerId, msg: &MsgSound) -> Result<()> {
        let wire = msg.encode(self.schema)?;
        self.queue_reliable(peer_id, &wire)
    }

    pub fn send_sound(&mut self, peer_id: PeerId, msg: &MsgSound) -> Result<()> {
        self.queue_sound(peer_id, msg)?;
        self.lidgren.flush_peer_now(peer_id);
        Ok(())
    }

    pub fn send_sound_query(&mut self, peer_id: PeerId, prompt_id: i32) -> Result<()> {
        let wire = MsgSoundQuery { prompt_id }.encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    /// Queue `MsgUpdateStatPanels` onto `peer_id` without flushing UDP.
    pub fn queue_stat_panels(&mut self, peer_id: PeerId, msg: &MsgUpdateStatPanels) -> Result<()> {
        let wire = msg.encode(self.schema)?;
        self.queue_reliable(peer_id, &wire)
    }

    pub fn send_stat_panels(&mut self, peer_id: PeerId, msg: &MsgUpdateStatPanels) -> Result<()> {
        self.queue_stat_panels(peer_id, msg)?;
        self.lidgren.flush_peer_now(peer_id);
        Ok(())
    }

    /// Queue `MsgSelectStatPanel` onto `peer_id` without flushing UDP.
    pub fn queue_select_stat_panel(&mut self, peer_id: PeerId, panel: String) -> Result<()> {
        let wire = MsgSelectStatPanel { stat_panel: panel }.encode(self.schema)?;
        self.queue_reliable(peer_id, &wire)
    }

    pub fn send_select_stat_panel(&mut self, peer_id: PeerId, panel: String) -> Result<()> {
        self.queue_select_stat_panel(peer_id, panel)?;
        self.lidgren.flush_peer_now(peer_id);
        Ok(())
    }

    /// Queue `MsgWinSet` onto `peer_id` without flushing UDP.
    pub fn queue_winset(
        &mut self,
        peer_id: PeerId,
        control_id: String,
        params: String,
    ) -> Result<()> {
        let wire = MsgWinSet { control_id, params }.encode(self.schema)?;
        self.queue_reliable(peer_id, &wire)
    }

    pub fn send_winset(&mut self, peer_id: PeerId, control_id: String, params: String) -> Result<()> {
        self.queue_winset(peer_id, control_id, params)?;
        self.lidgren.flush_peer_now(peer_id);
        Ok(())
    }

    pub fn send_winget(
        &mut self,
        peer_id: PeerId,
        prompt_id: i32,
        control_id: String,
        query_value: String,
    ) -> Result<()> {
        let wire = MsgWinGet {
            prompt_id,
            control_id,
            query_value,
        }
        .encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    /// Queue `MsgWinClone` onto `peer_id` without flushing UDP.
    pub fn queue_winclone(
        &mut self,
        peer_id: PeerId,
        control_id: String,
        clone_id: String,
    ) -> Result<()> {
        let wire = MsgWinClone {
            control_id,
            clone_id,
        }
        .encode(self.schema)?;
        self.queue_reliable(peer_id, &wire)
    }

    pub fn send_winclone(
        &mut self,
        peer_id: PeerId,
        control_id: String,
        clone_id: String,
    ) -> Result<()> {
        self.queue_winclone(peer_id, control_id, clone_id)?;
        self.lidgren.flush_peer_now(peer_id);
        Ok(())
    }

    pub fn send_winexists(
        &mut self,
        peer_id: PeerId,
        prompt_id: i32,
        control_id: String,
    ) -> Result<()> {
        let wire = MsgWinExists {
            prompt_id,
            control_id,
        }
        .encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    pub fn send_alert(&mut self, peer_id: PeerId, msg: &MsgAlert) -> Result<()> {
        let wire = msg.encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    pub fn send_prompt(&mut self, peer_id: PeerId, msg: &MsgPrompt) -> Result<()> {
        let wire = msg.encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    pub fn send_prompt_list(&mut self, peer_id: PeerId, msg: &MsgPromptList) -> Result<()> {
        let wire = msg.encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    pub fn send_link(&mut self, peer_id: PeerId, url: String) -> Result<()> {
        let wire = MsgLink { url }.encode(self.schema)?;
        self.send_reliable_unordered(peer_id, &wire)
    }

    pub fn send_ftp(
        &mut self,
        peer_id: PeerId,
        resource_id: i32,
        suggested_name: String,
    ) -> Result<()> {
        let wire = MsgFtp {
            resource_id,
            suggested_name,
        }
        .encode(self.schema)?;
        self.send_reliable_unordered(peer_id, &wire)
    }

    pub fn send_add_client_image(
        &mut self,
        peer_id: PeerId,
        event: &AddClientImageEvent,
    ) -> Result<()> {
        let Some(peer) = self.peers.get_mut(&peer_id) else {
            return Ok(());
        };
        if !peer.is_in_game() {
            return Ok(());
        }
        let seq = peer.next_event_seq();
        let wire = event
            .into_msg_entity(self.current_tick, seq, self.schema, &self.mapped_strings)
            .encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    pub fn send_remove_client_image(
        &mut self,
        peer_id: PeerId,
        event: &RemoveClientImageEvent,
    ) -> Result<()> {
        let Some(peer) = self.peers.get_mut(&peer_id) else {
            return Ok(());
        };
        if !peer.is_in_game() {
            return Ok(());
        }
        let seq = peer.next_event_seq();
        let remove_tick = self.current_tick.saturating_sub(1);
        let wire = event
            .into_msg_entity(remove_tick, seq, self.schema, &self.mapped_strings)
            .encode(self.schema)?;
        self.send_reliable(peer_id, &wire)
    }

    /// Queue a `FlickEvent` onto `peer_id` on `ReliableOrdered` channel 0 without flushing UDP.
    pub fn queue_flick(&mut self, peer_id: PeerId, event: &FlickEvent) -> Result<()> {
        let Some(peer) = self.peers.get_mut(&peer_id) else {
            return Ok(());
        };
        if !peer.is_in_game() {
            return Ok(());
        }
        let seq = peer.next_event_seq();
        let payload = event.encode_payload(self.schema, &self.mapped_strings);
        let wire = MsgEntity::system_message(self.current_tick, seq, payload).encode(self.schema)?;
        self.queue_reliable(peer_id, &wire)
    }

    /// Queue a batch of `FlickEvent`s onto `peer_id` without flushing UDP.
    /// Returns the number of events queued (`0` if peer is unknown or not `InGame`).
    pub fn queue_flicks(&mut self, peer_id: PeerId, events: &[FlickEvent]) -> Result<usize> {
        if events.is_empty() || !self.peers.get(&peer_id).is_some_and(Ss14Peer::is_in_game) {
            return Ok(0);
        }
        let tick = self.current_tick;
        for ev in events {
            let seq = self.peers.get_mut(&peer_id).unwrap().next_event_seq();
            let payload = ev.encode_payload(self.schema, &self.mapped_strings);
            let wire = MsgEntity::system_message(tick, seq, payload).encode(self.schema)?;
            self.queue_reliable(peer_id, &wire)?;
        }
        Ok(events.len())
    }

    pub fn send_flick(&mut self, peer_id: PeerId, event: &FlickEvent) -> Result<()> {
        if !self.peers.get(&peer_id).is_some_and(Ss14Peer::is_in_game) {
            return Ok(());
        }
        self.queue_flick(peer_id, event)?;
        self.lidgren.flush_peer_now(peer_id);
        Ok(())
    }

    /// Queue an `AnimationEvent` onto `peer_id` WITHOUT flushing UDP, ensuring
    /// `event.target_appearance_id` (and any recursively referenced overlay/underlay IDs)
    /// is queued via `NewAppearancesEvent` (`source_tick = 0`) strictly beforehand on
    /// `ReliableOrdered` channel 0.
    pub fn queue_animation(&mut self, peer_id: PeerId, event: &AnimationEvent) -> Result<()> {
        let Some(peer) = self.peers.get(&peer_id) else {
            return Ok(());
        };
        if !peer.is_in_game() {
            return Ok(());
        }
        let tick = self.current_tick;
        if let Some(new_apps) = self
            .appearances
            .drain_new_for_client(peer_id.0, [event.target_appearance_id])?
        {
            let apps_seq = self.peers.get_mut(&peer_id).unwrap().next_event_seq();
            let apps_wire = new_apps
                .into_msg_entity(0, apps_seq, self.schema, &self.mapped_strings)
                .encode(self.schema)?;
            self.queue_reliable(peer_id, &apps_wire)?;
        }
        let anim_seq = self.peers.get_mut(&peer_id).unwrap().next_event_seq();
        let anim_payload = event.encode_payload(self.schema, &self.mapped_strings);
        let anim_wire =
            MsgEntity::system_message(tick, anim_seq, anim_payload).encode(self.schema)?;
        self.queue_reliable(peer_id, &anim_wire)
    }

    /// Queue a batch of `AnimationEvent`s onto `peer_id` WITHOUT flushing UDP, coalescing
    /// ALL unsent `target_appearance_id`s (and recursive overlay/underlay children) into
    /// at most ONE Deflate-compressed `NewAppearancesEvent` (`source_tick = 0`) queued
    /// strictly before all `AnimationEvent`s on `ReliableOrdered` channel 0.
    ///
    /// Returns the number of `AnimationEvent`s queued (`0` if peer is unknown/not `InGame`).
    pub fn queue_animations(&mut self, peer_id: PeerId, events: &[AnimationEvent]) -> Result<usize> {
        if events.is_empty() || !self.peers.get(&peer_id).is_some_and(Ss14Peer::is_in_game) {
            return Ok(0);
        }
        let tick = self.current_tick;
        if let Some(new_apps) = self
            .appearances
            .drain_new_for_client(peer_id.0, events.iter().map(|e| e.target_appearance_id))?
        {
            let apps_seq = self.peers.get_mut(&peer_id).unwrap().next_event_seq();
            let apps_wire = new_apps
                .into_msg_entity(0, apps_seq, self.schema, &self.mapped_strings)
                .encode(self.schema)?;
            self.queue_reliable(peer_id, &apps_wire)?;
        }
        for ev in events {
            let anim_seq = self.peers.get_mut(&peer_id).unwrap().next_event_seq();
            let anim_payload = ev.encode_payload(self.schema, &self.mapped_strings);
            let anim_wire =
                MsgEntity::system_message(tick, anim_seq, anim_payload).encode(self.schema)?;
            self.queue_reliable(peer_id, &anim_wire)?;
        }
        Ok(events.len())
    }

    /// Send an `AnimationEvent` to `peer_id`, ensuring `event.target_appearance_id` (and any
    /// recursively referenced overlay/underlay appearance IDs) is transmitted via
    /// `NewAppearancesEvent` strictly beforehand on `ReliableOrdered` channel 0, coalescing
    /// both frames into a single UDP flush when possible.
    pub fn send_animation(&mut self, peer_id: PeerId, event: &AnimationEvent) -> Result<()> {
        if !self.peers.get(&peer_id).is_some_and(Ss14Peer::is_in_game) {
            return Ok(());
        }
        self.queue_animation(peer_id, event)?;
        self.lidgren.flush_peer_now(peer_id);
        Ok(())
    }

    /// Update a peer's `MsgUpdateClientInfo` (e.g. when `client.view` or `show_popup_menus` changes).
    pub fn update_client_info(
        &mut self,
        peer_id: PeerId,
        info: MsgUpdateClientInfo,
    ) -> Result<()> {
        let Some(peer) = self.peers.get_mut(&peer_id) else {
            return Ok(());
        };
        if peer.client_info == info {
            return Ok(());
        }
        peer.client_info = info;
        if peer.is_in_game() {
            let wire = info.encode(self.schema)?;
            self.send_reliable(peer_id, &wire)?;
        }
        Ok(())
    }

    /// Gracefully disconnect all peers and stop background HTTP and Hub threads.
    pub fn shutdown(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        let peer_ids: Vec<PeerId> = self.peers.keys().copied().collect();
        for peer_id in peer_ids {
            let _ = self.lidgren.disconnect(peer_id, "Server shutting down");
        }
        self.peers.clear();
        // Close auth worker channel and wait bounded before detaching any stalled HTTP checks.
        let _ = self.auth_req_tx.take();
        if !self.auth_workers.is_empty() {
            let (lock, cvar) = &*self.auth_done_state;
            let deadline = Instant::now() + AUTH_SHUTDOWN_WAIT;
            let mut rem = match lock.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            while *rem > 0 {
                let Some(wait) = deadline.checked_duration_since(Instant::now()) else {
                    break;
                };
                if wait.is_zero() {
                    break;
                }
                let (next_rem, _) = match cvar.wait_timeout(rem, wait) {
                    Ok(res) => res,
                    Err(poisoned) => poisoned.into_inner(),
                };
                rem = next_rem;
            }
            let all_exited = *rem == 0;
            drop(rem);
            if all_exited {
                for handle in self.auth_workers.drain(..) {
                    let _ = handle.join();
                }
            } else {
                self.auth_workers.clear();
            }
        }
        if let Some(hub) = self.hub.take() {
            hub.stop();
        }
        if let Some(http) = self.http.take() {
            http.shutdown();
        }
    }

    // ------------------------------------------------------------------------
    // Internal Protocol Handshake & Dispatch
    // ------------------------------------------------------------------------

    fn send_reliable(&mut self, peer_id: PeerId, payload: &[u8]) -> Result<()> {
        self.send_reliable_channel(peer_id, 0, payload)
    }

    fn send_reliable_channel(
        &mut self,
        peer_id: PeerId,
        channel: u8,
        payload: &[u8],
    ) -> Result<()> {
        self.lidgren
            .send_bytes(peer_id, NetDeliveryMethod::ReliableOrdered, channel, payload)
    }

    fn queue_reliable(&mut self, peer_id: PeerId, payload: &[u8]) -> Result<()> {
        self.lidgren
            .queue_bytes(peer_id, NetDeliveryMethod::ReliableOrdered, 0, payload)
    }

    fn send_reliable_unordered(&mut self, peer_id: PeerId, payload: &[u8]) -> Result<()> {
        self.lidgren
            .send_bytes(peer_id, NetDeliveryMethod::ReliableUnordered, 0, payload)
    }

    fn current_time_ticks_100ns(&self) -> i64 {
        let elapsed = self.start_time.elapsed();
        let secs = elapsed.as_secs() as i64;
        let sub_100ns = (elapsed.subsec_nanos() / 100) as i64;
        secs.saturating_mul(10_000_000).saturating_add(sub_100ns)
    }

    fn sync_player_count(&self) {
        let count = self.in_game_peer_count() as u32;
        if let Ok(mut guard) = self.status.write() {
            guard.players = count;
        }
    }

    fn handle_peer_data(
        &mut self,
        peer_id: PeerId,
        payload: &[u8],
        now: Instant,
        out_events: &mut Vec<Ss14ClientEvent>,
    ) {
        let state_tag = match self.peers.get(&peer_id).map(|p| &p.lifecycle) {
            Some(PeerLifecycle::AwaitingLoginStart) => 0,
            Some(PeerLifecycle::AwaitingEncryptionResponse { .. }) => 1,
            Some(PeerLifecycle::AwaitingAuthVerify { .. }) => 2,
            Some(PeerLifecycle::Bootstrapping { .. }) => 3,
            Some(PeerLifecycle::AwaitingInterfaceAck) => 4,
            Some(PeerLifecycle::InGame) => 5,
            None => return,
        };

        match state_tag {
            0 => self.handle_login_start(peer_id, payload, now),
            1 => self.handle_encryption_response(peer_id, payload, now),
            2 => {
                // Ignore spurious packets until background auth verification completes.
            }
            3..=5 => self.handle_post_login_message(peer_id, payload, now, out_events),
            _ => {}
        }
    }

    fn handle_login_start(&mut self, peer_id: PeerId, payload: &[u8], now: Instant) {
        let login = match MsgLoginStart::decode(payload) {
            Ok(m) => m,
            Err(e) => {
                self.disconnect_peer_internal(peer_id, &format!("Malformed MsgLoginStart: {e}"), false);
                return;
            }
        };

        if login.can_auth && self.auth_mode != AuthMode::Disabled {
            let verify_token = random_verify_token();
            let enc_req = MsgEncryptionRequest {
                verify_token: verify_token.to_vec(),
                public_key: if login.need_pub_key {
                    self.keypair.public_key_bytes().to_vec()
                } else {
                    Vec::new()
                },
                want_hwid: false,
            };
            let wire = enc_req.encode();
            if self.send_reliable(peer_id, &wire).is_err() {
                self.disconnect_peer_internal(peer_id, "Failed to send MsgEncryptionRequest", false);
                return;
            }
            if let Some(peer) = self.peers.get_mut(&peer_id) {
                peer.set_lifecycle(
                    PeerLifecycle::AwaitingEncryptionResponse {
                        login,
                        verify_token,
                    },
                    now,
                );
            }
            return;
        }

        if self.auth_mode == AuthMode::Required {
            self.disconnect_peer_internal(
                peer_id,
                "SS14 account authentication is required",
                false,
            );
            return;
        }

        // Guest login path: sanitize username & enforce guest@ prefix under AuthMode::Optional
        let guest_name = sanitize_guest_username(
            &login.user_name,
            peer_id,
            self.auth_mode == AuthMode::Optional,
        );
        let guest_uid = Uuid::new_v4();
        self.kick_duplicate_user_id(peer_id, guest_uid);

        let success = MsgLoginSuccess {
            is_guest_branch: true,
            user_name: guest_name.clone(),
            user_id: guest_uid,
            patron_tier: None,
            login_type: LoginType::Guest,
        };
        if self.send_reliable(peer_id, &success.encode()).is_err() {
            self.disconnect_peer_internal(peer_id, "Failed to send MsgLoginSuccess", false);
            return;
        }

        if let Some(peer) = self.peers.get_mut(&peer_id) {
            peer.username = guest_name.clone();
            peer.user_id = guest_uid;
            peer.patron_tier = None;
            peer.auth_verified = false;
            peer.hwids.clear();
            peer.scene = Ss14PlayerScene::new(guest_uid, guest_name, 1);
        }

        self.send_post_login_bootstrap(peer_id, now);
    }

    fn handle_encryption_response(&mut self, peer_id: PeerId, payload: &[u8], now: Instant) {
        let resp = match MsgEncryptionResponse::decode(payload) {
            Ok(r) => r,
            Err(e) => {
                self.disconnect_peer_internal(
                    peer_id,
                    &format!("Malformed MsgEncryptionResponse: {e}"),
                    false,
                );
                return;
            }
        };

        let (login, verify_token) = match self.peers.get(&peer_id).map(|p| &p.lifecycle) {
            Some(PeerLifecycle::AwaitingEncryptionResponse {
                login,
                verify_token,
            }) => (login.clone(), *verify_token),
            _ => return,
        };

        let shared_secret = match self
            .keypair
            .unseal_encryption_response(&resp.sealed_data, &verify_token)
        {
            Ok(s) => s,
            Err(e) => {
                // Structured redial JSON tells SS14 Launcher to refresh `/info` (new X25519 key) and reconnect.
                let redial_json = serde_json::json!({
                    "reason": format!("Encryption handshake failed: {e}"),
                    "redial": true,
                })
                .to_string();
                self.disconnect_peer_internal(peer_id, &redial_json, false);
                return;
            }
        };

        let auth_hash = auth_hash_b64url(&shared_secret, &self.keypair.public_key_bytes());
        let user_id = resp.user_id;

        let req = AuthVerifyRequest {
            peer_id,
            user_id,
            auth_hash,
            server_url: self.public_address.clone(),
        };
        let enqueue_res = match &self.auth_req_tx {
            Some(tx) => tx.try_send(req),
            None => {
                self.disconnect_peer_internal(peer_id, "Authentication service unavailable", false);
                return;
            }
        };
        match enqueue_res {
            Ok(()) => {
                if let Some(peer) = self.peers.get_mut(&peer_id) {
                    peer.set_lifecycle(
                        PeerLifecycle::AwaitingAuthVerify {
                            login,
                            shared_secret,
                            requested_user_id: user_id,
                        },
                        now,
                    );
                }
            }
            Err(mpsc::TrySendError::Full(_)) => {
                self.disconnect_peer_internal(
                    peer_id,
                    "Server auth queue busy, please retry",
                    false,
                );
            }
            Err(mpsc::TrySendError::Disconnected(_)) => {
                self.disconnect_peer_internal(peer_id, "Authentication service unavailable", false);
            }
        }
    }

    fn handle_auth_verify_outcome(&mut self, outcome: AuthVerifyOutcome, now: Instant) {
        let peer_id = outcome.peer_id;
        let (login, shared_secret, requested_user_id) =
            match self.peers.get(&peer_id).map(|p| &p.lifecycle) {
                Some(PeerLifecycle::AwaitingAuthVerify {
                    login,
                    shared_secret,
                    requested_user_id,
                }) => (login.clone(), *shared_secret, *requested_user_id),
                _ => return,
            };

        let verified = match outcome.result {
            Ok(v) if v.user_id == requested_user_id => v,
            Ok(_) => {
                self.disconnect_peer_internal(peer_id, "Authentication userId mismatch", false);
                return;
            }
            Err(err) => {
                self.disconnect_peer_internal(
                    peer_id,
                    &format!("Authentication failed: {err}"),
                    false,
                );
                return;
            }
        };

        // Kick any previously logged-in session sharing this SS14 user_id before completing login.
        self.kick_duplicate_user_id(peer_id, verified.user_id);

        // Enable XChaCha20-Poly1305 AEAD transport BEFORE sending MsgLoginSuccess when requested!
        if login.encrypt {
            if let Err(e) = self
                .lidgren
                .enable_encryption(peer_id, NetEncryption::new_server(&shared_secret))
            {
                self.disconnect_peer_internal(
                    peer_id,
                    &format!("Failed to enable transport encryption: {e}"),
                    false,
                );
                return;
            }
        }

        let clean_username = sanitize_verified_username(&verified.user_name, verified.user_id);
        let success = MsgLoginSuccess {
            is_guest_branch: false,
            user_name: clean_username.clone(),
            user_id: verified.user_id,
            patron_tier: verified.patron_tier.clone(),
            login_type: LoginType::LoggedIn,
        };
        if self.send_reliable(peer_id, &success.encode()).is_err() {
            self.disconnect_peer_internal(peer_id, "Failed to send MsgLoginSuccess", false);
            return;
        }

        if let Some(peer) = self.peers.get_mut(&peer_id) {
            peer.username = clean_username.clone();
            peer.user_id = verified.user_id;
            peer.patron_tier = verified.patron_tier;
            peer.auth_verified = true;
            peer.hwids = verified.hwids;
            peer.scene = Ss14PlayerScene::new(verified.user_id, clean_username, 1);
        }

        self.send_post_login_bootstrap(peer_id, now);
    }

    fn send_post_login_bootstrap(&mut self, peer_id: PeerId, now: Instant) {
        let st_wire = MsgStringTableEntries::from_schema(self.schema).encode();
        let mapstr_wire = match MsgMapStrServerHandshake::from_dict(&self.mapped_strings)
            .encode(self.schema)
        {
            Ok(w) => w,
            Err(e) => {
                self.disconnect_peer_internal(
                    peer_id,
                    &format!("Encode MsgMapStrServerHandshake failed: {e}"),
                    false,
                );
                return;
            }
        };
        let transfer_wire = match MsgTransferInit::disabled().encode(self.schema) {
            Ok(w) => w,
            Err(e) => {
                self.disconnect_peer_internal(
                    peer_id,
                    &format!("Encode MsgTransferInit failed: {e}"),
                    false,
                );
                return;
            }
        };

        if self.queue_reliable(peer_id, &st_wire).is_err()
            || self.queue_reliable(peer_id, &mapstr_wire).is_err()
            || self.queue_reliable(peer_id, &transfer_wire).is_err()
        {
            self.disconnect_peer_internal(peer_id, "Failed to send bootstrap messages", false);
            return;
        }
        self.lidgren.flush_peer_now(peer_id);

        if let Some(peer) = self.peers.get_mut(&peer_id) {
            peer.set_lifecycle(
                PeerLifecycle::Bootstrapping {
                    mapstr_done: false,
                    transfer_done: false,
                    bootstrap_sent: false,
                    player_list_requested: false,
                },
                now,
            );
        }
    }

    fn maybe_finish_bootstrap(&mut self, peer_id: PeerId, now: Instant) {
        let (should_send_sync, should_send_player_list) =
            match self.peers.get_mut(&peer_id).map(|p| &mut p.lifecycle) {
                Some(PeerLifecycle::Bootstrapping {
                    mapstr_done,
                    transfer_done,
                    bootstrap_sent,
                    player_list_requested,
                }) => {
                    if *mapstr_done && *transfer_done && !*bootstrap_sent {
                        *bootstrap_sent = true;
                        (true, *player_list_requested)
                    } else {
                        (false, false)
                    }
                }
                _ => return,
            };

        if !should_send_sync {
            return;
        }

        let hostname = self
            .status
            .read()
            .map(|s| s.name.clone())
            .unwrap_or_else(|_| "DMRun Server".to_string());

        let sync = MsgSyncTimeBase {
            tick: self.current_tick,
            time_ticks_100ns: self.current_time_ticks_100ns(),
        };
        let convars = MsgConVars {
            tick: self.current_tick,
            vars: vec![
                ("net.tickrate".into(), CvarValue::Int(i32::from(self.tick_rate))),
                ("game.hostname".into(), CvarValue::String(hostname)),
                (
                    "net.max_connections".into(),
                    CvarValue::Int(self.max_peers as i32),
                ),
                ("game.time_scale".into(), CvarValue::Float(1.0)),
            ],
        };

        let sync_wire = match sync.encode(self.schema) {
            Ok(w) => w,
            Err(_) => return,
        };
        let cvar_wire = match convars.encode(self.schema) {
            Ok(w) => w,
            Err(_) => return,
        };
        if self.queue_reliable(peer_id, &sync_wire).is_err()
            || self.queue_reliable(peer_id, &cvar_wire).is_err()
        {
            self.disconnect_peer_internal(peer_id, "Failed to send timebase/convars", false);
            return;
        }
        self.lidgren.flush_peer_now(peer_id);

        if should_send_player_list {
            self.send_player_list_and_interface(peer_id, now);
        }
    }

    fn send_player_list_and_interface(&mut self, peer_id: PeerId, now: Instant) {
        let players: Vec<PlayerListEntry> = self
            .peers
            .values()
            .filter(|p| {
                matches!(
                    p.lifecycle,
                    PeerLifecycle::Bootstrapping { .. }
                        | PeerLifecycle::AwaitingInterfaceAck
                        | PeerLifecycle::InGame
                )
            })
            .map(|p| PlayerListEntry {
                user_id: p.user_id,
                name: p.username.clone(),
                status: if p.is_in_game() {
                    SessionStatus::InGame
                } else {
                    SessionStatus::Connected
                },
            })
            .collect();

        let plist_wire = match (MsgPlayerList { players }).encode(self.schema) {
            Ok(w) => w,
            Err(_) => return,
        };

        if self.queue_reliable(peer_id, &plist_wire).is_err()
            || self
                .lidgren
                .queue_bytes(
                    peer_id,
                    NetDeliveryMethod::ReliableOrdered,
                    0,
                    &self.cached_load_interface_wire,
                )
                .is_err()
        {
            self.disconnect_peer_internal(peer_id, "Failed to send player list or interface", false);
            return;
        }
        self.lidgren.flush_peer_now(peer_id);

        if let Some(peer) = self.peers.get_mut(&peer_id) {
            peer.set_lifecycle(PeerLifecycle::AwaitingInterfaceAck, now);
        }
    }

    fn handle_ack_load_interface(
        &mut self,
        peer_id: PeerId,
        now: Instant,
        out_events: &mut Vec<Ss14ClientEvent>,
    ) {
        if !matches!(
            self.peers.get(&peer_id).map(|p| &p.lifecycle),
            Some(PeerLifecycle::AwaitingInterfaceAck)
        ) {
            return;
        }

        let apps_wire = match self.appearances.encode_all_for_client(peer_id.0, self.schema) {
            Ok(w) => w,
            Err(_) => return,
        };

        let (info_wire, verbs_wire, update_verbs_wire, joined_ev) = {
            let Some(peer) = self.peers.get_mut(&peer_id) else {
                return;
            };
            let info_wire = match peer.client_info.encode(self.schema) {
                Ok(w) => w,
                Err(_) => return,
            };

            let all_verbs = AllVerbsEvent {
                verbs: self.verbs.clone(),
            };
            let seq1 = peer.next_event_seq();
            let verbs_wire = match all_verbs
                .into_msg_entity(self.current_tick, seq1, self.schema, &self.mapped_strings)
                .encode(self.schema)
            {
                Ok(w) => w,
                Err(_) => return,
            };

            // Grant ONLY initial startup verbs (movement + initial world catalog), never
            // dynamically registered admin/item verbs from other players!
            let verb_ids: Vec<i32> = (0..self.initial_verb_count as i32).collect();
            peer.verb_ids = verb_ids.clone();
            let seq2 = peer.next_event_seq();
            let update_verbs_wire = match (UpdateClientVerbsEvent { verb_ids })
                .into_msg_entity(self.current_tick, seq2, self.schema, &self.mapped_strings)
                .encode(self.schema)
            {
                Ok(w) => w,
                Err(_) => return,
            };

            peer.set_lifecycle(PeerLifecycle::InGame, now);
            peer.joined_emitted = true;
            peer.force_full_state = true;

            let ev = Ss14ClientEvent::Joined {
                peer_id,
                username: peer.username.clone(),
                user_id: peer.user_id,
                ip: peer.addr.ip(),
                auth_verified: peer.auth_verified,
                hwids: peer.hwids.clone(),
            };
            (info_wire, verbs_wire, update_verbs_wire, ev)
        };

        if self.queue_reliable(peer_id, &apps_wire).is_err()
            || self.queue_reliable(peer_id, &info_wire).is_err()
            || self.queue_reliable(peer_id, &verbs_wire).is_err()
            || self.queue_reliable(peer_id, &update_verbs_wire).is_err()
        {
            self.disconnect_peer_internal(peer_id, "Failed to send initial OpenDream game data", false);
            return;
        }
        self.lidgren.flush_peer_now(peer_id);

        self.sync_player_count();
        out_events.push(joined_ev);
    }

    fn handle_post_login_message(
        &mut self,
        peer_id: PeerId,
        payload: &[u8],
        now: Instant,
        out_events: &mut Vec<Ss14ClientEvent>,
    ) {
        let Some(&msg_id) = payload.first() else {
            return;
        };
        let Some(msg_name) = self.schema.msg_name(msg_id) else {
            return;
        };

        match msg_name {
            "MsgMapStrClientHandshake" => {
                let Ok(msg) = MsgMapStrClientHandshake::decode(payload, self.schema) else {
                    return;
                };
                // Only process/reply ONCE during initial bootstrap to prevent string-table amplification.
                let first_handshake = match self.peers.get_mut(&peer_id).map(|p| &mut p.lifecycle) {
                    Some(PeerLifecycle::Bootstrapping { mapstr_done, .. }) if !*mapstr_done => {
                        *mapstr_done = true;
                        true
                    }
                    _ => false,
                };
                if !first_handshake {
                    return;
                }
                if msg.needs_strings {
                    if let Ok(wire) =
                        MsgMapStrStrings::from_dict(&self.mapped_strings).encode(self.schema)
                    {
                        let _ = self.send_reliable(peer_id, &wire);
                    }
                }
                self.maybe_finish_bootstrap(peer_id, now);
            }
            "MsgTransferAckInit" => {
                if MsgTransferAckInit::decode(payload, self.schema).is_err() {
                    return;
                }
                if let Some(peer) = self.peers.get_mut(&peer_id) {
                    if let PeerLifecycle::Bootstrapping { transfer_done, .. } = &mut peer.lifecycle
                    {
                        *transfer_done = true;
                    }
                }
                self.maybe_finish_bootstrap(peer_id, now);
            }
            "MsgPlayerListReq" => {
                if MsgPlayerListReq::decode(payload, self.schema).is_err() {
                    return;
                }
                let ready_now = match self.peers.get_mut(&peer_id).map(|p| &mut p.lifecycle) {
                    Some(PeerLifecycle::Bootstrapping {
                        bootstrap_sent,
                        player_list_requested,
                        ..
                    }) => {
                        *player_list_requested = true;
                        *bootstrap_sent
                    }
                    _ => false,
                };
                if ready_now {
                    self.send_player_list_and_interface(peer_id, now);
                }
            }
            "MsgAckLoadInterface" => {
                if MsgAckLoadInterface::decode(payload, self.schema).is_ok() {
                    self.handle_ack_load_interface(peer_id, now, out_events);
                }
            }
            "MsgStateAck" => {
                if let Ok(ack) = MsgStateAck::decode(payload, self.schema) {
                    if let Some(peer) = self.peers.get_mut(&peer_id) {
                        peer.last_acked_tick = peer.last_acked_tick.max(ack.tick);
                    }
                }
            }
            "MsgStateRequestFull" => {
                if MsgStateRequestFull::decode(payload, self.schema).is_ok() {
                    if let Some(peer) = self.peers.get_mut(&peer_id) {
                        if peer.is_in_game()
                            && peer.last_full_state_request.is_none_or(|prev| {
                                now.saturating_duration_since(prev) >= FULL_STATE_REQUEST_COOLDOWN
                            })
                        {
                            peer.force_full_state = true;
                            peer.last_full_state_request = Some(now);
                        }
                    }
                }
            }
            "MsgRequestResource" => {
                if let Ok(req) = MsgRequestResource::decode(payload, self.schema) {
                    if req.resource_id > 0 {
                        let res_id = req.resource_id as u32;
                        self.resources.touch_dynamic(res_id);
                        if let Some((bytes, path)) = self.resources.get_entry(res_id) {
                            let lane = classify_resource_lane(path, &bytes);
                            if let Some(peer) = self.peers.get_mut(&peer_id) {
                                peer.resource_queue.enqueue(res_id, lane);
                            }
                        } else if let Some(peer) = self.peers.get_mut(&peer_id) {
                            if peer.should_log_missing_resource(now) {
                                eprintln!(
                                    "[dmrun-ss14] peer {:?} requested missing/evicted resource id {res_id}",
                                    peer_id
                                );
                            }
                        }
                    }
                }
            }
            "MsgLookupResource" => {
                if let Ok(req) = MsgLookupResource::decode(payload, self.schema) {
                    let found = self.resources.lookup_path(&req.resource_path_or_ref);
                    if found.is_none() && req.resource_path_or_ref.starts_with("[0x") {
                        out_events.push(Ss14ClientEvent::ResourceRefLookup {
                            peer_id,
                            reference: req.resource_path_or_ref,
                        });
                    } else {
                        let found = found.map(|id| id as i32);
                        self.answer_resource_lookup(peer_id, req.resource_path_or_ref, found);
                    }
                }
            }
            "MsgBrowseResourceRequest" => {
                if let Ok(req) = MsgBrowseResourceRequest::decode(payload, self.schema) {
                    // Pop from per-peer browse_cache once served (falling back to global_browse_cache),
                    // keeping sent_browse_hashes intact so future identical sends stay deduplicated.
                    let data = self
                        .peers
                        .get_mut(&peer_id)
                        .and_then(|p| p.browse_cache.remove(&req.filename).map(|(b, _)| b))
                        .or_else(|| {
                            self.global_browse_cache
                                .get(&req.filename)
                                .map(|(b, _)| Arc::clone(b))
                        })
                        .or_else(|| {
                            let base = req.filename.rsplit(['/', '\\']).next()?;
                            self.peers
                                .get_mut(&peer_id)
                                .and_then(|p| p.browse_cache.remove(base).map(|(b, _)| b))
                                .or_else(|| {
                                    self.global_browse_cache
                                        .get(base)
                                        .map(|(b, _)| Arc::clone(b))
                                })
                        });
                    if let Some(bytes) = data {
                        let resp_name = req.filename.clone();
                        let resp_len = bytes.len();
                        let resp = MsgBrowseResourceResponse {
                            filename: req.filename,
                            data: bytes.to_vec(),
                        };
                        match resp.encode(self.schema) {
                            Ok(wire) => {
                                if let Err(e) = self.send_reliable_channel(
                                    peer_id,
                                    BROWSE_RESOURCE_CHANNEL,
                                    &wire,
                                ) {
                                    eprintln!(
                                        "[ss14] failed to send MsgBrowseResourceResponse \"{resp_name}\" ({resp_len} bytes): {e:#}"
                                    );
                                }
                            }
                            Err(e) => {
                                eprintln!(
                                    "[ss14] failed to encode MsgBrowseResourceResponse \"{resp_name}\": {e:#}"
                                );
                            }
                        }
                    } else {
                        eprintln!(
                            "[ss14] MsgBrowseResourceRequest cache miss for \"{}\" (peer {:?})",
                            req.filename, peer_id
                        );
                    }
                }
            }
            "MsgTopic" => {
                if let Ok(msg) = crate::opendream::MsgTopic::decode(payload, self.schema) {
                    if self.peers.get(&peer_id).is_some_and(Ss14Peer::is_in_game) {
                        out_events.push(Ss14ClientEvent::Topic {
                            peer_id,
                            query: msg.query,
                        });
                    }
                }
            }
            "MsgPromptResponse" => {
                if let Ok(msg) = MsgPromptResponse::decode(payload, self.schema) {
                    if self.peers.get(&peer_id).is_some_and(Ss14Peer::is_in_game) {
                        out_events.push(Ss14ClientEvent::PromptResponse {
                            peer_id,
                            prompt_id: msg.prompt_id,
                            value: msg.value,
                        });
                    }
                }
            }
            "MsgSelectStatPanel" => {
                if let Ok(msg) = MsgSelectStatPanel::decode(payload, self.schema) {
                    if self.peers.get(&peer_id).is_some_and(Ss14Peer::is_in_game) {
                        out_events.push(Ss14ClientEvent::SelectStatPanel {
                            peer_id,
                            stat_panel: msg.stat_panel,
                        });
                    }
                }
            }
            "MsgSoundQueryResponse" => {
                if let Ok(msg) = MsgSoundQueryResponse::decode(payload, self.schema) {
                    if self.peers.get(&peer_id).is_some_and(Ss14Peer::is_in_game) {
                        out_events.push(Ss14ClientEvent::SoundQueryResponse {
                            peer_id,
                            prompt_id: msg.prompt_id,
                            sounds: msg.sounds,
                        });
                    }
                }
            }
            "MsgCommandRepeatStart" => {
                if let Ok(msg) = MsgCommandRepeat::decode(payload, true, self.schema) {
                    if self.peers.get(&peer_id).is_some_and(Ss14Peer::is_in_game) {
                        out_events.push(Ss14ClientEvent::CommandRepeat {
                            peer_id,
                            start: true,
                            command: msg.command,
                        });
                    }
                }
            }
            "MsgCommandRepeatStop" => {
                if let Ok(msg) = MsgCommandRepeat::decode(payload, false, self.schema) {
                    if self.peers.get(&peer_id).is_some_and(Ss14Peer::is_in_game) {
                        out_events.push(Ss14ClientEvent::CommandRepeat {
                            peer_id,
                            start: false,
                            command: msg.command,
                        });
                    }
                }
            }
            "MsgEntity" => {
                let Ok(ent_msg) = MsgEntity::decode(payload, self.schema) else {
                    return;
                };
                if !self.peers.get(&peer_id).is_some_and(Ss14Peer::is_in_game) {
                    return;
                }
                if ent_msg.payload.is_empty() {
                    return;
                }
                let Ok(ev) = ClientEntityEvent::decode_payload(
                    &ent_msg.payload,
                    self.schema,
                    &self.mapped_strings,
                ) else {
                    return;
                };
                match ev {
                    ClientEntityEvent::AtomClicked(event) => {
                        out_events.push(Ss14ClientEvent::AtomClicked { peer_id, event });
                    }
                    ClientEntityEvent::AtomDragged(event) => {
                        out_events.push(Ss14ClientEvent::AtomDragged { peer_id, event });
                    }
                    ClientEntityEvent::StatClicked(event) => {
                        out_events.push(Ss14ClientEvent::StatClicked { peer_id, event });
                    }
                    ClientEntityEvent::MouseEntered(event) => {
                        out_events.push(Ss14ClientEvent::MouseEntered { peer_id, event });
                    }
                    ClientEntityEvent::MouseExited(event) => {
                        out_events.push(Ss14ClientEvent::MouseExited { peer_id, event });
                    }
                    ClientEntityEvent::MouseMove(event) => {
                        out_events.push(Ss14ClientEvent::MouseMove { peer_id, event });
                    }
                    ClientEntityEvent::ExecuteVerb(event) => {
                        let verb_name = self.verb_name(event.verb_id).map(str::to_string);
                        out_events.push(Ss14ClientEvent::ExecuteVerb {
                            peer_id,
                            event,
                            verb_name,
                        });
                    }
                    ClientEntityEvent::RegisterRepeatVerb(event) => {
                        let verb_name = self.verb_name(event.verb_id).map(str::to_string);
                        out_events.push(Ss14ClientEvent::RegisterRepeatVerb {
                            peer_id,
                            event,
                            verb_name,
                        });
                    }
                    ClientEntityEvent::UnregisterRepeatVerb(event) => {
                        let verb_name = self.verb_name(event.verb_id).map(str::to_string);
                        out_events.push(Ss14ClientEvent::UnregisterRepeatVerb {
                            peer_id,
                            event,
                            verb_name,
                        });
                    }
                    ClientEntityEvent::Unknown { .. } => {}
                }
            }
            // Benign client messages that require no action on our pure-Rust server.
            "MsgConVars" | "MsgConCmd" | "MsgInputCmds" | "MsgConCompletion" => {}
            _ => {}
        }
    }
}

impl Drop for Ss14Server {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

fn missing_pack_hint(path: &Path) -> String {
    format!(
        "SS14 client pack '{}' is missing or empty.\n\
         Build the static MIT OpenDreamClient pack first with:\n  \
           ./tools/ss14-client-pack/build-client-pack.sh --out /tmp/ss14-client-pack-out\n\
         Then pass `--ss14-client-pack /tmp/ss14-client-pack-out/Content.Client.zip` (or the directory).",
        path.display()
    )
}

fn load_client_pack_into_manifest(
    path: &Path,
    builder: &mut crate::http::ManifestBuilder,
) -> Result<()> {
    if !path.exists() {
        bail!("{}", missing_pack_hint(path));
    }

    let before = builder.len();
    if path.is_file() {
        builder
            .add_zip_file(path)
            .with_context(|| format!("failed to load SS14 client pack zip '{}'", path.display()))?;
    } else if path.is_dir() {
        let nested_zip = path.join("Content.Client.zip");
        let use_nested_zip = nested_zip.is_file() && !path.join("Assemblies").is_dir();
        if use_nested_zip {
            builder.add_zip_file(&nested_zip).with_context(|| {
                format!(
                    "failed to load SS14 client pack zip '{}'",
                    nested_zip.display()
                )
            })?;
        } else {
            builder.add_directory(path).with_context(|| {
                format!(
                    "failed to load SS14 client pack directory '{}'",
                    path.display()
                )
            })?;
        }
    } else {
        bail!("{}", missing_pack_hint(path));
    }

    if builder.len() == before {
        bail!("{}", missing_pack_hint(path));
    }
    Ok(())
}

fn bind_shared_http_and_udp(
    bind_ip: IpAddr,
    port: u16,
    status: Arc<RwLock<Ss14StatusSnapshot>>,
    manifest: Arc<ManifestStore>,
    lidgren_cfg: LidgrenConfig,
) -> Result<(Ss14HttpServer, LidgrenServer, SocketAddr)> {
    let attempts = if port == 0 { 8 } else { 1 };
    let mut last_err: Option<anyhow::Error> = None;

    for _ in 0..attempts {
        let http_cfg = Ss14HttpConfig::new(
            SocketAddr::new(bind_ip, port),
            Arc::clone(&status),
            Arc::clone(&manifest),
        );
        let http = Ss14HttpServer::start(http_cfg)?;
        let bound_addr = http.local_addr();
        match LidgrenServer::bind(bound_addr, lidgren_cfg.clone()) {
            Ok(lidgren) => return Ok((http, lidgren, bound_addr)),
            Err(err) => {
                http.shutdown();
                last_err = Some(err);
                if port != 0 {
                    break;
                }
                thread::sleep(Duration::from_millis(2));
            }
        }
    }

    Err(last_err.unwrap_or_else(|| anyhow!("failed to bind shared SS14 TCP+UDP port {port}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guest_username_sanitization_enforces_prefix_bounds_and_strips_unsafe_chars() {
        let p = PeerId(42);
        assert_eq!(
            sanitize_guest_username("GuestAssistant", p, true),
            "guest@GuestAssistant"
        );
        // No double guest@ prefix
        assert_eq!(
            sanitize_guest_username("guest@GuestAssistant", p, true),
            "guest@GuestAssistant"
        );
        assert_eq!(sanitize_guest_username("GUEST@Bob", p, true), "guest@Bob");
        // HTML/control/newline stripping
        let dirty = sanitize_guest_username("<script>\r\n\t\"Bob\"</script>", p, true);
        assert!(dirty.starts_with("guest@"));
        assert!(!dirty.contains(['<', '>', '\r', '\n', '\t', '"', '/']));
        assert!(dirty.chars().count() <= 32);
        // Too short or only unsafe chars falls back cleanly
        assert_eq!(sanitize_guest_username("a", p, true), "guest@player42");
        assert_eq!(
            sanitize_guest_username("<>\r\n", p, true),
            "guest@player42"
        );
        // Length capped to 32 chars including guest@ prefix
        let long = sanitize_guest_username(&"X".repeat(80), p, true);
        assert_eq!(long.chars().count(), 32);
        assert!(long.starts_with("guest@"));
        // Multibyte UTF-8 safety (must never panic on prefix check)
        let utf8 = sanitize_guest_username("你好空间站测试名", p, true);
        assert_eq!(utf8, "guest@你好空间站测试名");
        // AuthMode::Disabled preserves clean non-prefixed names
        assert_eq!(sanitize_guest_username("Crew_01", p, false), "Crew_01");
    }

    #[test]
    fn resource_registry_dynamic_lru_evicts_oldest_dynamic_without_touching_static() {
        let mut reg = ResourceRegistry::with_max_dynamic_bytes(20);
        reg.insert_static(1, "icons/static.dmi", Arc::from(&b"STATIC-PERMANENT-DATA-12345"[..]));
        assert_eq!(reg.dynamic_bytes(), 0);

        let d1 = reg.register_dynamic(Some("dyn/1.dmi"), vec![1u8; 10]);
        let d2 = reg.register_dynamic(Some("dyn/2.dmi"), vec![2u8; 10]);
        assert_eq!(reg.dynamic_bytes(), 20);
        assert!(reg.get_bytes(d1).is_some());
        assert!(reg.get_bytes(d2).is_some());

        // Touch d1 so d2 becomes the least-recently-used dynamic entry
        reg.touch_dynamic(d1);

        // Inserting d3 (10 bytes) exceeds 20B cap -> evicts d2, keeps d1, d3, and static 1!
        let d3 = reg.register_dynamic(Some("dyn/3.dmi"), vec![3u8; 10]);
        assert_eq!(reg.dynamic_bytes(), 20);
        assert!(reg.get_bytes(1).is_some(), "static entry must never be evicted");
        assert!(reg.get_bytes(d1).is_some(), "touched d1 must survive");
        assert!(reg.get_bytes(d2).is_none(), "LRU d2 must be evicted");
        assert!(reg.lookup_path("dyn/2.dmi").is_none());
        assert!(reg.get_bytes(d3).is_some());
    }

    #[test]
    fn browse_cache_evicts_lru_entries_over_budget() {
        let mut cache = BrowseCache::new(16);
        let h = [0u8; 32];
        assert!(cache.insert("a.js".into(), Arc::from(&[1u8; 8][..]), h).is_empty());
        assert!(cache.insert("b.js".into(), Arc::from(&[2u8; 8][..]), h).is_empty());
        let evicted = cache.insert("c.js".into(), Arc::from(&[3u8; 8][..]), h);
        assert_eq!(evicted, vec!["a.js".to_string()]);
        assert!(cache.get("a.js").is_none());
        assert!(cache.get("b.js").is_some());
        assert!(cache.get("c.js").is_some());
    }

    #[test]
    fn oversized_browse_rsc_above_fragment_cap_is_skipped_cleanly() {
        let pack = std::env::temp_dir().join(format!(
            "dmrun_ss14_oversized_browse_test_{}_{}",
            std::process::id(),
            Uuid::new_v4()
        ));
        std::fs::create_dir_all(&pack).unwrap();
        std::fs::write(pack.join("dummy.txt"), b"ok").unwrap();
        let cfg = Ss14ServerConfig::new(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), 0, &pack);
        let mut server = Ss14Server::start(cfg).unwrap();
        let oversized: Arc<[u8]> = Arc::from(vec![0u8; crate::lidgren::MAX_FRAGMENTED_BYTES]);
        let sent = server
            .send_browse_resource_shared(PeerId(999), "huge.bin".into(), oversized, [7u8; 32])
            .unwrap();
        assert!(!sent, "files exceeding MAX_FRAGMENTED_BYTES must not emit MsgBrowseResource");
        assert!(server.global_browse_cache.get("huge.bin").is_none());
        server.shutdown();
        let _ = std::fs::remove_dir_all(&pack);
    }

    #[test]
    fn resource_priority_lane0_tiny_dmi_preempts_queued_2mb_ogg() {
        use std::net::UdpSocket;
        use crate::lidgren::{
            decode_datagram, encode_connect_frame, encode_connection_established_frame,
            FragmentReassembler, LidgrenFrame, NetMessageType, DEFAULT_APP_ID,
        };

        // Verify lane classification across extensions, sizes, and magic-byte fallback.
        assert_eq!(
            classify_resource_lane(Some("icons/gags_hat.dmi"), &[0u8; 4096]),
            ResourceLane::UrgentSmallVisual
        );
        assert_eq!(
            classify_resource_lane(Some("icons/huge_sheet.dmi"), &[0u8; 128 * 1024]),
            ResourceLane::LargeVisualOrUi
        );
        assert_eq!(
            classify_resource_lane(Some("tgui/bundle.js"), &[0u8; 1024]),
            ResourceLane::LargeVisualOrUi
        );
        assert_eq!(
            classify_resource_lane(Some("sound/bgm.ogg"), &[0u8; 1024]),
            ResourceLane::AudioMediaBulk
        );
        assert_eq!(
            classify_resource_lane(None, b"OggS\x00\x02audio"),
            ResourceLane::AudioMediaBulk
        );

        let pack = std::env::temp_dir().join(format!(
            "dmrun_ss14_res_prio_test_{}_{}",
            std::process::id(),
            Uuid::new_v4()
        ));
        std::fs::create_dir_all(&pack).unwrap();
        std::fs::write(pack.join("dummy.txt"), b"ok").unwrap();
        let cfg = Ss14ServerConfig::new(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), 0, &pack);
        let mut server = Ss14Server::start(cfg).unwrap();
        let srv_addr = server.local_addr();

        let ogg_id = server.register_dynamic_resource(
            Some("sound/theme.ogg"),
            vec![0x5Au8; 2 * 1024 * 1024],
        );
        let dmi_id = server.register_dynamic_resource(
            Some("icons/gags_hat.dmi"),
            vec![0x89u8; 4 * 1024],
        );
        let dmi2_id = server.register_dynamic_resource(
            Some("icons/gags_coat.dmi"),
            vec![0x77u8; 4 * 1024],
        );
        let ogg2_id = server.register_dynamic_resource(
            Some("sound/ambience.ogg"),
            vec![0x33u8; 1024 * 1024],
        );

        // Complete minimal Lidgren handshake over loopback UDP to obtain a live PeerId.
        let client = UdpSocket::bind("127.0.0.1:0").unwrap();
        client
            .set_read_timeout(Some(Duration::from_millis(50)))
            .unwrap();
        let connect = encode_connect_frame(DEFAULT_APP_ID, 0xCAFE, 0.0, &[]).unwrap();
        client.send_to(&connect.encode().unwrap(), srv_addr).unwrap();
        let mut buf = [0u8; 65_536];
        let mut got_resp = false;
        for _ in 0..40 {
            let _ = server.poll();
            if let Ok((len, _)) = client.recv_from(&mut buf) {
                if decode_datagram(&buf[..len])
                    .unwrap()
                    .iter()
                    .any(|f| f.msg_type == NetMessageType::ConnectResponse)
                {
                    got_resp = true;
                    break;
                }
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert!(got_resp, "expected ConnectResponse");
        let est = encode_connection_established_frame(0.01);
        client.send_to(&est.encode().unwrap(), srv_addr).unwrap();
        for _ in 0..40 {
            let _ = server.poll();
            if !server.peers.is_empty() {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        let peer_id = *server.peers.keys().next().expect("peer connected");
        server.peers.get_mut(&peer_id).unwrap().lifecycle = PeerLifecycle::InGame;

        let now = Instant::now();
        let mut out_events = Vec::new();

        // Request 2 MiB .ogg FIRST, then tiny 4 KiB .dmi SECOND (+ duplicate .dmi to verify dedup).
        let req_ogg = MsgRequestResource {
            resource_id: ogg_id as i32,
        }
        .encode(server.schema)
        .unwrap();
        let req_dmi = MsgRequestResource {
            resource_id: dmi_id as i32,
        }
        .encode(server.schema)
        .unwrap();
        server.handle_post_login_message(peer_id, &req_ogg, now, &mut out_events);
        server.handle_post_login_message(peer_id, &req_dmi, now, &mut out_events);
        server.handle_post_login_message(peer_id, &req_dmi, now, &mut out_events);

        {
            let q = &server.peers[&peer_id].resource_queue;
            assert_eq!(q.lane0_urgent.len(), 1, "duplicate Lane 0 request must deduplicate");
            assert_eq!(q.lane2_audio.len(), 1);
        }

        // First pump MUST dispatch Lane 0 tiny .dmi and hold Lane 2 2 MiB .ogg back!
        server.pump_all_resource_queues(now);
        assert!(server.peers[&peer_id].resource_queue.lane0_urgent.is_empty());
        assert_eq!(
            server.peers[&peer_id].resource_queue.lane2_audio.len(),
            1,
            "Lane 2 2 MiB .ogg must wait while Lane 0 dispatches"
        );

        let mut reassembler = FragmentReassembler::default();
        let mut first_msg: Option<MsgResource> = None;
        let mut ack_payload = Vec::new();
        while let Ok((len, _)) = client.recv_from(&mut buf) {
            for frame in decode_datagram(&buf[..len]).unwrap() {
                if frame.msg_type == NetMessageType::UserReliableUnordered {
                    ack_payload.push(frame.msg_type.to_u8());
                    ack_payload.extend_from_slice(&frame.seq.to_le_bytes());
                    let raw = if frame.is_fragment {
                        match reassembler
                            .insert(&frame.payload, frame.payload_bit_len, now)
                            .unwrap()
                        {
                            Some(m) => m.payload,
                            None => continue,
                        }
                    } else {
                        frame.payload
                    };
                    first_msg = Some(MsgResource::decode(&raw, server.schema).unwrap());
                }
            }
            if first_msg.is_some() {
                break;
            }
        }
        let first_msg = first_msg.expect("tiny .dmi must arrive immediately ahead of 2 MiB .ogg");
        assert_eq!(first_msg.resource_id, dmi_id as i32);
        assert_eq!(first_msg.resource_data.len(), 4 * 1024);

        // ACK the tiny .dmi so rel_unordered drains to 0 and Lane 2 starts streaming the 2 MiB .ogg.
        let ack = LidgrenFrame {
            msg_type: NetMessageType::Acknowledge,
            is_fragment: false,
            seq: 0,
            payload_bit_len: (ack_payload.len() * 8) as u16,
            payload: ack_payload,
        };
        client.send_to(&ack.encode().unwrap(), srv_addr).unwrap();
        for _ in 0..40 {
            let _ = server.poll_at(now);
            if server.peers[&peer_id].resource_queue.lane2_audio.is_empty() {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert!(
            server.peers[&peer_id].resource_queue.lane2_audio.is_empty(),
            "2 MiB .ogg should begin once Lane 0 is empty and rel_unordered is clear"
        );
        assert!(
            server
                .lidgren
                .peer(peer_id)
                .unwrap()
                .rel_unordered_pending_frames()
                >= RESOURCE_LANE2_MAX_PENDING_FRAMES
        );

        // While 2 MiB .ogg is actively saturating rel_unordered, queue another 1 MiB .ogg AND
        // another 4 KiB .dmi: the tiny .dmi MUST still dispatch immediately while the 2nd .ogg waits!
        let req_ogg2 = MsgRequestResource {
            resource_id: ogg2_id as i32,
        }
        .encode(server.schema)
        .unwrap();
        let req_dmi2 = MsgRequestResource {
            resource_id: dmi2_id as i32,
        }
        .encode(server.schema)
        .unwrap();
        server.handle_post_login_message(peer_id, &req_ogg2, now, &mut out_events);
        server.handle_post_login_message(peer_id, &req_dmi2, now, &mut out_events);
        server.pump_all_resource_queues(now);

        assert!(
            server.peers[&peer_id].resource_queue.lane0_urgent.is_empty(),
            "Lane 0 tiny .dmi must dispatch even while a 2 MiB .ogg is in flight"
        );
        assert_eq!(
            server.peers[&peer_id].resource_queue.lane2_audio.len(),
            1,
            "second Lane 2 .ogg must remain deferred while rel_unordered pending depth >= 32"
        );

        server.shutdown();
        let _ = std::fs::remove_dir_all(&pack);
    }
}
