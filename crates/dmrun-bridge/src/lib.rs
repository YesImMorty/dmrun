//! Browser gateway to an original BYOND 516 server, with transparent
//! `BYOND.world.<id>` Hub resolution, a build-time configurable
//! DreamSeeker-consistent BYOND ad splash gate, and an optional embedded
//! loopback HTTP+WebSocket server (`feature = "loopback"`).

pub mod ad_gate;
mod browser_resources;
mod click;
mod ddmi;
mod entry;
pub mod http_preload;
#[cfg(feature = "loopback")]
pub mod loopback;
pub mod profiles;
pub mod resources;
pub mod static_cache;
pub mod transport;
pub mod view;

pub use ad_gate::{is_public_byond_target, AdCooldownTracker, AdDecision, AdPolicy, ReadyGate};
pub use http_preload::parse_url as parse_preload_url;
pub use profiles::{AuthMode, Credentials, HubCred, Lease};
pub use resources::validate_dmi;
pub use static_cache::StaticCache;
pub use transport::{BridgeCacheEntry, BridgeOut, BridgeSink, BridgeWireCaps, CLOSE};

use browser_resources::{BrowserResources, PushStep};
use resources::{ReceiveStep, ResourceSession};

use std::borrow::Cow;
use std::collections::{BTreeMap, VecDeque};
use std::hash::BuildHasher as _;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use dmrun_protocol::byond_client::{
    encode_verb, le_u16, le_u32, parse_verb, read_cstring, NativeClient, NativeReader,
    NativeWriter, VerbArg, VerbInfo,
};
use dmrun_protocol::byond_media::{FlickTarget, SoundPacket, StatPanelState, NULL_SLOT};
use serde_json::{json, Value};

pub(crate) fn trace_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| dmrun_core::settings::env_var_os("DMRUN_BRIDGE_TRACE").is_some())
}

/// A stock login page skin is not available without a DM world, so the bridge
/// serves the browser an empty but valid skin. The browser falls back to its
/// built-in output pane.
pub const EMPTY_SKIN: &str = r#"{"windows":{},"macros":{},"fonts":[]}"#;
const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

type SharedBrowserResources = Arc<Mutex<BrowserResources>>;

#[derive(Clone)]
pub struct CacheSources {
    files: SharedBrowserResources,
    state: Arc<Mutex<NativeState>>,
}

pub type CacheSessions = Arc<Mutex<std::collections::HashMap<String, CacheSources>>>;

pub struct SessionCache {
    id: String,
    sessions: CacheSessions,
    files: SharedBrowserResources,
}

impl SessionCache {
    fn register(
        sessions: CacheSessions,
        id: String,
        state: Arc<Mutex<NativeState>>,
    ) -> io::Result<Self> {
        let files = Arc::new(Mutex::new(BrowserResources::new()?));
        sessions.lock().unwrap().insert(
            id.clone(),
            CacheSources {
                files: files.clone(),
                state,
            },
        );
        Ok(Self {
            id,
            sessions,
            files,
        })
    }

    pub fn open(sessions: &CacheSessions, path: &str) -> io::Result<Option<BridgeCacheEntry>> {
        let Some((scope, alias)) = path.split_once('/') else {
            return Ok(None);
        };
        let Some(sources) = sessions.lock().unwrap().get(scope).cloned() else {
            return Ok(None);
        };
        {
            let mut files = sources.files.lock().unwrap();
            if let Some(file) = files.open(alias)? {
                return Ok(Some(BridgeCacheEntry::File(file)));
            }
            // Promote any actively requested pending browser alias so visible
            // UI images download ahead of off-screen icons.
            files.prioritize_alias(alias);
        }
        if let Some(digits) = alias.strip_prefix("[0xc").and_then(|s| s.strip_suffix(']')) {
            if digits.len() == 6 {
                if let Ok(slot) = u32::from_str_radix(digits, 16) {
                    let mut state = sources.state.lock().unwrap();
                    if let Some(path) = state.icons.as_ref().and_then(|icons| icons.local_path(slot)) {
                        return Ok(Some(BridgeCacheEntry::Icon(path)));
                    }
                    if let Some(icons) = state.icons.as_mut() {
                        icons.prioritize_slots([slot]);
                    }
                }
            }
        }
        Ok(Some(BridgeCacheEntry::Unpublished))
    }
}

impl Drop for SessionCache {
    fn drop(&mut self) {
        self.sessions.lock().unwrap().remove(&self.id);
    }
}

/// Allow a complete announced table to start transfer if the upstream omits
/// the native entry boundary (0x00cd).
const READY_FALLBACK: Duration = Duration::from_millis(400);

/// Input messages delivered from the browser WebSocket into a running bridge session.
pub enum InputCmd {
    Message(String),
    Close,
}

/// Per-session configuration options for [`run_session`].
#[derive(Clone)]
pub struct SessionOptions {
    pub allow_deltas: bool,
    pub preload_rsc: Option<url::Url>,
    pub ad_policy: AdPolicy,
    pub cooldown: Option<Arc<AdCooldownTracker>>,
    pub ad_active: Option<Arc<AtomicBool>>,
    pub is_member_override: Option<bool>,
    /// Skip the BYOND ad splash gate when reconnecting inside an already-open
    /// session (e.g. in-game Reconnect button or round reboot on the same server).
    pub same_session_reconnect: bool,
    /// Allow HTTP `preload_rsc` downloads to honor system/environment proxies
    /// (enabled for desktop `LoopbackBridge`, disabled for server-side bridge).
    pub http_preload_use_env_proxy: bool,
    #[cfg(test)]
    pub(crate) force_public_for_test: bool,
}

impl Default for SessionOptions {
    fn default() -> Self {
        Self {
            allow_deltas: false,
            preload_rsc: None,
            ad_policy: AdPolicy::compiled(),
            cooldown: None,
            ad_active: None,
            is_member_override: None,
            same_session_reconnect: false,
            http_preload_use_env_proxy: false,
            #[cfg(test)]
            force_public_for_test: false,
        }
    }
}

/// Both stock skin flag values can accompany inline DMF text.
/// Legacy BYOND `.dmf` skins may contain non-UTF-8 Latin-1 bytes; fall back to
/// ISO-8859-1 decoding (matching `crates/dmrun-protocol/src/skin.rs`).
fn custom_skin(body: &[u8]) -> Result<Option<Cow<'_, str>>, &'static str> {
    if body.len() > dmrun_protocol::skin::MAX_SKIN_BYTES + 4 {
        return Err("native DMF exceeds size limit");
    }
    let mut fields = body.splitn(3, |&b| b == 0);
    let text = fields.next().unwrap_or_default();
    fields.next().ok_or("invalid native DMF header")?;
    match fields.next() {
        Some([0, 0]) if text.is_empty() => Ok(None),
        Some([0 | 1, 0]) if !text.is_empty() => Ok(Some(match std::str::from_utf8(text) {
            Ok(s) => Cow::Borrowed(s),
            Err(_) => Cow::Owned(text.iter().copied().map(char::from).collect()),
        })),
        _ => Err("unsupported native DMF flags"),
    }
}

fn extract_host_part(addr: &str) -> String {
    let mut s = addr.trim();
    if s.len() >= 8 && s[..8].eq_ignore_ascii_case("byond://") {
        s = &s[8..];
    }
    s = s.split(['/', '?']).next().unwrap_or("").trim();
    if let Some(rest) = s.strip_prefix('[') {
        if let Some((ip, _)) = rest.split_once(']') {
            return ip.to_owned();
        }
    } else if s.matches(':').count() == 1 {
        if let Some((h, _)) = s.rsplit_once(':') {
            return h.to_owned();
        }
    }
    s.to_owned()
}

fn resolve_upstream_target(
    upstream: &str,
    timeout: Duration,
) -> Result<(String, String, String), String> {
    let trimmed = upstream.trim();
    if dmrun_protocol::byond_auth::is_byond_world_ref(trimmed) {
        let resolved = dmrun_protocol::byond_auth::resolve_byond_world(trimmed, timeout)?;
        let connect_addr = if resolved.host.contains(':') && !resolved.host.starts_with('[') {
            format!("[{}]:{}", resolved.host, resolved.port)
        } else {
            format!("{}:{}", resolved.host, resolved.port)
        };
        let target_url = format!("byond://{}", resolved.world_ref);
        return Ok((connect_addr, resolved.host, target_url));
    }
    let target_url = if trimmed.len() >= 8 && trimmed[..8].eq_ignore_ascii_case("byond://") {
        format!("byond://{}", &trimmed[8..])
    } else {
        format!("byond://{trimmed}")
    };
    let connect_host = extract_host_part(trimmed);
    Ok((trimmed.to_owned(), connect_host, target_url))
}

fn release_ready_gate(
    gate: &Arc<Mutex<ReadyGate>>,
    writer: &Arc<Mutex<NativeWriter>>,
    ready_sent: &Arc<AtomicBool>,
    out: &BridgeOut,
) {
    let released = gate.lock().unwrap().try_release(Instant::now());
    if let Some(hide_msg) = released {
        if let Some(msg) = hide_msg {
            let _ = out.send(msg.to_string());
        }
        send_ready(writer, ready_sent);
    }
}

fn complete_resources_and_try_ready(
    gate: &Arc<Mutex<ReadyGate>>,
    writer: &Arc<Mutex<NativeWriter>>,
    ready_sent: &Arc<AtomicBool>,
    out: &BridgeOut,
) {
    {
        let mut g = gate.lock().unwrap();
        g.mark_resources_done();
        if let Some(hide_msg) = g.try_release(Instant::now()) {
            drop(g);
            if let Some(msg) = hide_msg {
                let _ = out.send(msg.to_string());
            }
            send_ready(writer, ready_sent);
            return;
        }
    }
}

fn on_client_ad_done_and_try_ready(
    gate: &Arc<Mutex<ReadyGate>>,
    writer: &Arc<Mutex<NativeWriter>>,
    ready_sent: &Arc<AtomicBool>,
    out: &BridgeOut,
) {
    let released = {
        let mut g = gate.lock().unwrap();
        g.on_client_ad_done();
        g.try_release(Instant::now())
    };
    if let Some(hide_msg) = released {
        if let Some(msg) = hide_msg {
            let _ = out.send(msg.to_string());
        }
        send_ready(writer, ready_sent);
    }
}

/// Run one native BYOND 516 bridge session to completion.
#[allow(clippy::too_many_arguments)]
pub fn run_session(
    upstream: String,
    auth: Lease,
    out: BridgeOut,
    inputs: Receiver<InputCmd>,
    input_wakeup: Sender<InputCmd>,
    resource_root: PathBuf,
    caches: CacheSessions,
    static_cache: Option<StaticCache>,
    packages: Arc<http_preload::Packages>,
    opts: SessionOptions,
) {
    let hub_cred = auth.hub_cred().cloned();
    let is_guest = auth.is_guest();
    let (connect_addr, connect_host, original_target_url) =
        match resolve_upstream_target(&upstream, DEFAULT_CONNECT_TIMEOUT) {
            Ok(resolved) => resolved,
            Err(error) => {
                eprintln!("[bridge] resolve {upstream}: {error}");
                let msg = format!("cannot resolve BYOND world {upstream}: {error}");
                notify(&out, &msg);
                drop(auth);
                let _ = out.send(
                    json!({"t":"denied","reason":"connect_failed","message":msg}).to_string(),
                );
                let _ = out.send(CLOSE.to_string());
                return;
            }
        };

    let client =
        match NativeClient::connect_and_login(&connect_addr, auth.bytes(), DEFAULT_CONNECT_TIMEOUT) {
            Ok(client) => client,
            Err(error) => {
                eprintln!("[bridge] {upstream}: {error:#}");
                let msg = format!("cannot log in to native upstream {upstream}: {error:#}");
                notify(&out, &msg);
                drop(auth);
                let _ = out.send(
                    json!({"t":"denied","reason":"connect_failed","message":msg}).to_string(),
                );
                let _ = out.send(CLOSE.to_string());
                return;
            }
        };

    let map_version = client.server_version().0;
    let wide_verbs = client.wide();
    let peer = client.peer_ip().ok();
    if trace_enabled() {
        let (ver, build) = client.server_version();
        eprintln!("[bridge-trace] connect_and_login ok: version={ver} build={build}");
    }

    #[cfg(test)]
    let is_public = opts.force_public_for_test || is_public_byond_target(&connect_host, peer);
    #[cfg(not(test))]
    let is_public = is_public_byond_target(&connect_host, peer);

    let ready_sent = Arc::new(AtomicBool::new(false));
    let ready_gate = Arc::new(Mutex::new(if opts.same_session_reconnect {
        ReadyGate::for_same_session_reconnect(opts.ad_active)
    } else {
        let (is_byond_member, member_checked) =
            if let Some(m) = opts.is_member_override.or_else(|| auth.is_member()) {
                (m, true)
            } else if auth.is_guest() {
                (false, true)
            } else if is_public && opts.ad_policy.enabled {
                match auth.ckey() {
                    Some(ckey) => {
                        match dmrun_protocol::byond_auth::fetch_byond_member_status(
                            &ckey,
                            Duration::from_secs(5),
                        ) {
                            Ok(info) => (info.is_member, true),
                            Err(_) => (false, false),
                        }
                    }
                    None => (false, false),
                }
            } else {
                (false, false)
            };
        ReadyGate::new(
            opts.ad_policy,
            is_public,
            is_byond_member,
            member_checked,
            original_target_url,
            opts.cooldown,
            opts.ad_active,
        )
    }));

    let (reader, writer) = client.split();
    let writer = Arc::new(Mutex::new(writer));
    let id = uuid::Uuid::new_v4().to_string();
    let mut icons = match ResourceSession::new(&resource_root, &id) {
        Ok(icons) => icons,
        Err(error) => {
            notify(&out, &format!("cannot create native resource cache: {error}"));
            writer.lock().unwrap().shutdown();
            drop(auth);
            let _ = out.send(CLOSE.to_string());
            return;
        }
    };
    let static_cache = static_cache.map(|cache| cache.scope_for_server(&connect_addr).unwrap_or(cache));
    icons.set_static_cache(static_cache);
    let state = Arc::new(Mutex::new(NativeState {
        map_version,
        wide_verbs,
        allow_deltas: opts.allow_deltas,
        icons: Some(icons),
        map: view::MapView::with_wide_verbs(wide_verbs),
        map_control: Some("mapwindow.map".into()),
        ..NativeState::default()
    }));

    let cache = match SessionCache::register(caches, id, state.clone()) {
        Ok(cache) => cache,
        Err(error) => {
            notify(&out, &format!("cannot create native browser cache: {error}"));
            writer.lock().unwrap().shutdown();
            drop(auth);
            let _ = out.send(CLOSE.to_string());
            return;
        }
    };

    let closing = Arc::new(AtomicBool::new(false));
    let preload = PreloadContext {
        packages,
        explicit_url: opts.preload_rsc,
        use_env_proxy: opts.http_preload_use_env_proxy,
        peer,
        closing: closing.clone(),
    };
    let _ = out.send(json!({"t":"cache_scope","id":cache.id}).to_string());
    let _ = out.send(json!({"t":"clock","wt":state.lock().unwrap().map.time_ds()}).to_string());

    // Activate BYOND ad splash gate immediately so the countdown runs in parallel
    // with resource preload while 0x00b7 READY is withheld.
    if let Some(show_msg) = ready_gate.lock().unwrap().activate(Instant::now()) {
        let _ = out.send(show_msg.to_string());
        let gate_w = Arc::clone(&ready_gate);
        let writer_w = Arc::clone(&writer);
        let ready_w = Arc::clone(&ready_sent);
        let state_w = Arc::clone(&state);
        let out_w = out.clone();
        let closing_w = Arc::clone(&closing);
        let _ = thread::Builder::new()
            .name("dmrun-ad-gate".into())
            .spawn(move || {
                let mut last_progress = Instant::now();
                while !closing_w.load(Ordering::Acquire) && !ready_w.load(Ordering::Acquire) {
                    thread::sleep(Duration::from_millis(200));
                    if closing_w.load(Ordering::Acquire) || ready_w.load(Ordering::Acquire) {
                        break;
                    }
                    release_ready_gate(&gate_w, &writer_w, &ready_w, &out_w);
                    if ready_w.load(Ordering::Acquire) {
                        break;
                    }
                    if last_progress.elapsed() >= Duration::from_secs(1) {
                        last_progress = Instant::now();
                        let (loaded, total) = state_w
                            .lock()
                            .ok()
                            .and_then(|s| s.icons.as_ref().map(|i| i.progress()))
                            .unwrap_or((0, 0));
                        let progress = gate_w
                            .lock()
                            .unwrap()
                            .progress_event(Instant::now(), loaded, total);
                        if let Some(msg) = progress {
                            let _ = out_w.send(msg.to_string());
                        }
                    }
                }
            });
    }

    let read_writer = writer.clone();
    let read_state = state.clone();
    let read_out = out.clone();
    let read_ready = ready_sent.clone();
    let read_gate = ready_gate.clone();
    let read_thread = thread::spawn(move || {
        let end = read_loop(
            reader,
            read_writer,
            read_state,
            read_out,
            cache,
            hub_cred,
            is_guest,
            &preload,
            read_ready,
            read_gate,
        );
        preload.closing.store(true, Ordering::Release);
        let _ = input_wakeup.send(InputCmd::Close);
        end
    });

    for input in inputs {
        if closing.load(Ordering::Acquire) {
            break;
        }
        let keep_going = match input {
            InputCmd::Message(raw) => {
                handle_browser_message(&raw, &writer, &state, &ready_sent, &ready_gate, &out)
            }
            InputCmd::Close => false,
        };
        if !keep_going {
            break;
        }
    }

    closing.store(true, Ordering::Release);
    if let Ok(writer) = writer.lock() {
        writer.shutdown();
    }
    // The old native socket is closed before another browser can claim this identity.
    drop(auth);
    if let Ok(Some(message)) = read_thread.join() {
        let _ = out.send(message.to_string());
    }
    drop(ready_gate);
    let _ = out.send(CLOSE.to_string());
}

/// Shared runner for the ignored stock equipment Chromium pixel-parity test
/// (invoked by both `dmrun-bridge` and `server/src/bridge.rs`'s CI entrypoint
/// `bridge::view::equipment_tests::stock_equipment_browser_pixels`).
pub fn run_stock_equipment_browser_pixels(native_dir: &Path) {
    use std::io::Write as _;
    use std::process::{Command, Stdio};

    let frames_raw =
        std::fs::read_to_string(native_dir.join("reverse-equipment/516.1689.frames"))
            .expect("read 516.1689.frames fixture");
    let script = native_dir.join("reverse-equipment/pixels.mjs");

    let source = dmrun_protocol::byond_resources::Resources::load(
        native_dir,
        vec!["equipment.dmi".into(), "garments.dmi".into()],
        &native_dir.join("reverse-equipment/icons-516.1689.rsc.bin"),
        true,
    )
    .unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let mut resources = ResourceSession::new(tmp.path(), "outfit").unwrap();
    resources.announce(&source.announcement()).unwrap();
    let mut transfer = source
        .transfer(&resources.request().unwrap().unwrap())
        .unwrap();
    let mut body = transfer.offer();
    while let resources::TransferStep::Ack(ack) = resources.receive(&body).unwrap() {
        body = transfer.chunk(&ack).unwrap();
    }
    for (slot, name) in ["equipment.dmi", "garments.dmi"].into_iter().enumerate() {
        let installed = resources.icon_path(slot as u32).unwrap();
        assert_eq!(
            std::fs::read(tmp.path().join(installed)).unwrap(),
            std::fs::read(native_dir.join(name)).unwrap()
        );
    }

    let mut map = view::MapView::default();
    let views: Vec<Value> = frames_raw
        .lines()
        .filter_map(|line| {
            let (kind, hex) = line.split_once(' ').unwrap();
            let bytes: Vec<u8> = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                .collect();
            map.apply(kind.parse().unwrap(), &bytes).unwrap();
            map.publish(true, |slot| resources.icon_path(slot))
        })
        .collect();

    let mut node = Command::new("node")
        .arg(&script)
        .arg(tmp.path())
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    node.stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(&views).unwrap())
        .unwrap();
    assert!(node.wait().unwrap().success());
}

#[cfg(test)]
#[test]
#[ignore = "requires Chromium, the browser bundle and a built dmrun HTTP server"]
fn stock_equipment_browser_pixels() {
    let native_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/native");
    run_stock_equipment_browser_pixels(&native_dir);
}

fn notify(out: &BridgeOut, message: &str) {
    eprintln!("[bridge] {message}");
    let _ = out.send(
        json!({ "t": "msg", "text": format!("native bridge: {message}") }).to_string(),
    );
}

const WINGET_QUERY_TTL: Duration = Duration::from_secs(60);
const MAX_WINGET_QUERIES: usize = 512;
const MAX_MEASURE_QUERIES: usize = 256;
const MAX_DEFERRED_UI_BYTES: usize = 32 << 20;
const MAX_DEFERRED_UI_FRAMES: usize = 4096;
const MAX_COALESCED_VIEW_FRAMES: usize = 2048;
const VIEW_COALESCE_POLL_WAIT: Duration = Duration::from_millis(2);
const MAX_VIEW_COALESCE_BATCH_WAIT: Duration = Duration::from_millis(3);
const BRIDGE_APP_SLOTS: usize = 1024;
const BRIDGE_LAYER_SLOTS: usize = 2048;
const BRIDGE_CACHE_WAYS: usize = 16;

#[derive(Clone, Copy, Default)]
struct ViewWireCaps {
    compact_views: bool,
    layer_cache: bool,
    order_runs: bool,
    pose_deltas: bool,
}

impl ViewWireCaps {
    fn of(out: &BridgeOut) -> Self {
        Self {
            compact_views: out.compact_views(),
            layer_cache: out.layer_cache(),
            order_runs: out.order_runs(),
            pose_deltas: out.pose_deltas(),
        }
    }
}

#[derive(Default)]
struct JsonSlotCache {
    entries: Vec<Option<Box<[u8]>>>,
    hashes: Vec<u64>,
    epochs: Vec<u32>,
    clock: u32,
}

impl JsonSlotCache {
    fn reset(&mut self, slots: usize) {
        if self.entries.len() != slots {
            self.entries = vec![None; slots];
            self.hashes = vec![0; slots];
            self.epochs = vec![0; slots];
        } else {
            self.entries.fill(None);
            self.hashes.fill(0);
            self.epochs.fill(0);
        }
        self.clock = 1;
    }

    fn lookup_or_insert_bytes(&mut self, key: &[u8], slots: usize) -> (usize, bool) {
        if self.entries.len() != slots {
            self.reset(slots);
        }
        if self.clock > 0xF000_0000 {
            for e in &mut self.epochs {
                if *e != 0 {
                    *e = 1;
                }
            }
            self.clock = 2;
        }
        let sets = slots / BRIDGE_CACHE_WAYS;
        let hash = foldhash::fast::FixedState::default().hash_one(key);
        let base = ((hash as usize) & (sets - 1)) * BRIDGE_CACHE_WAYS;
        for way in 0..BRIDGE_CACHE_WAYS {
            let idx = base + way;
            if self.epochs[idx] != 0
                && self.hashes[idx] == hash
                && self.entries[idx].as_deref() == Some(key)
            {
                self.clock = self.clock.wrapping_add(1).max(2);
                self.epochs[idx] = self.clock;
                return (idx, true);
            }
        }
        let mut victim = base;
        let mut best_epoch = self.epochs[base];
        if best_epoch != 0 {
            for way in 1..BRIDGE_CACHE_WAYS {
                let idx = base + way;
                let e = self.epochs[idx];
                if e < best_epoch {
                    best_epoch = e;
                    victim = idx;
                    if e == 0 {
                        break;
                    }
                }
            }
        }
        self.clock = self.clock.wrapping_add(1).max(2);
        self.entries[victim] = Some(key.into());
        self.hashes[victim] = hash;
        self.epochs[victim] = self.clock;
        (victim, false)
    }
}

/// Wire-level view compressor matching DMRun's browser `ViewAppearances` (`ac: 1`),
/// `expandOrder` (`atom_runs`/`screen_runs`), and `applyPoses` (`poses`) decoder.
#[derive(Default)]
struct BridgeViewCompressor {
    apps: JsonSlotCache,
    layers: JsonSlotCache,
    atom_order: Vec<u64>,
    screen_order: Vec<u64>,
    key_buf: Vec<u8>,
    order_pos: dmrun_core::fast::HashMap<u64, usize>,
}

fn encode_order_runs(
    prev: &[u64],
    next: &[u64],
    prev_pos: &mut dmrun_core::fast::HashMap<u64, usize>,
) -> Value {
    if prev == next {
        return Value::Null;
    }
    if prev.is_empty() {
        return Value::Array(next.iter().map(|&id| json!(id)).collect());
    }
    prev_pos.clear();
    prev_pos.reserve(prev.len());
    for (idx, &id) in prev.iter().enumerate() {
        prev_pos.insert(id, idx);
    }
    let mut runs = Vec::new();
    let mut i = 0usize;
    while i < next.len() {
        let id = next[i];
        if let Some(&start) = prev_pos.get(&id) {
            let mut len = 1usize;
            while i + len < next.len()
                && start + len < prev.len()
                && next[i + len] == prev[start + len]
            {
                len += 1;
            }
            runs.push(json!([start, len]));
            i += len;
        } else {
            runs.push(json!(id));
            i += 1;
        }
    }
    Value::Array(runs)
}

fn same_app_except_dir(old: &Value, new: &Value) -> Option<u64> {
    let (old_obj, new_obj) = (old.as_object()?, new.as_object()?);
    if old_obj.len() != new_obj.len()
        || old_obj.contains_key("step")
        || new_obj.contains_key("step")
    {
        return None;
    }
    // `applyPoses` drops zero `x`/`y` properties; only use a pose delta when
    // neither app carries an explicit zero offset that would differ structurally.
    for axis in ["x", "y"] {
        if old_obj.get(axis).and_then(Value::as_i64) == Some(0)
            || new_obj.get(axis).and_then(Value::as_i64) == Some(0)
        {
            return None;
        }
    }
    let dir = new_obj.get("d")?.as_u64()?;
    if dir > 255 || !old_obj.contains_key("d") {
        return None;
    }
    for (k, v) in new_obj {
        if k == "d" {
            continue;
        }
        if old_obj.get(k) != Some(v) {
            return None;
        }
    }
    Some(dir)
}

fn collect_pose_deltas(prev: Option<&CachedView>, msg: &Value) -> Vec<(usize, Value)> {
    let Some(prev) = prev else { return Vec::new() };
    let Some(rows) = msg["atoms"].as_array() else { return Vec::new() };
    let mut poses = Vec::new();
    for (idx, row) in rows.iter().enumerate() {
        let Some(arr) = row.as_array() else { continue };
        if arr.len() != 7 {
            continue;
        }
        let Some(id) = arr[0].as_u64() else { continue };
        let Some(prev_arr) = prev.atoms.get(&id).and_then(Value::as_array) else { continue };
        if prev_arr.len() != 7 || prev_arr[3] != arr[3] || prev_arr[4] != arr[4] {
            continue;
        }
        let Some(dir) = same_app_except_dir(&prev_arr[5], &arr[5]) else { continue };
        poses.push((
            idx,
            Value::Array(vec![
                arr[0].clone(),
                arr[1].clone(),
                arr[2].clone(),
                json!(0),
                json!(0),
                json!(dir),
                arr[6].clone(),
            ]),
        ));
    }
    poses
}

impl BridgeViewCompressor {
    fn compress_app(&mut self, val: &mut Value, layer_cache: bool) {
        if !val.is_object() {
            return;
        }
        self.key_buf.clear();
        if serde_json::to_writer(&mut self.key_buf, val).is_err() {
            return;
        }
        let (slot, hit) = self
            .apps
            .lookup_or_insert_bytes(&self.key_buf, BRIDGE_APP_SLOTS);
        if hit {
            *val = json!(slot);
            return;
        }
        let mut layered = false;
        if layer_cache {
            if let Some(obj) = val.as_object_mut() {
                for (field, list) in obj.iter_mut() {
                    if field != "o" && field != "u" {
                        continue;
                    }
                    if let Some(items) = list.as_array_mut() {
                        for item in items.iter_mut() {
                            if !item.is_object() {
                                continue;
                            }
                            self.key_buf.clear();
                            if serde_json::to_writer(&mut self.key_buf, item).is_err() {
                                continue;
                            }
                            let (lslot, lhit) = self
                                .layers
                                .lookup_or_insert_bytes(&self.key_buf, BRIDGE_LAYER_SLOTS);
                            layered = true;
                            if lhit {
                                *item = json!(lslot);
                            } else {
                                let owned = std::mem::replace(item, Value::Null);
                                *item = Value::Array(vec![json!(lslot), owned]);
                            }
                        }
                    }
                }
            }
        }
        let owned = std::mem::replace(val, Value::Null);
        *val = if layered {
            Value::Array(vec![json!(slot), owned, json!(1)])
        } else {
            Value::Array(vec![json!(slot), owned])
        };
    }

    fn compress(&mut self, msg: &mut Value, poses: Vec<(usize, Value)>, caps: ViewWireCaps) {
        let is_full = msg["t"] == "view";
        if !is_full && !poses.is_empty() {
            if let Some(atoms) = msg["atoms"].as_array_mut() {
                let mut pose_values = Vec::with_capacity(poses.len());
                let mut skip = poses.iter().map(|(i, _)| *i).peekable();
                let mut out_atoms = Vec::with_capacity(atoms.len() - poses.len());
                for (idx, row) in atoms.drain(..).enumerate() {
                    if skip.peek() == Some(&idx) {
                        skip.next();
                    } else {
                        out_atoms.push(row);
                    }
                }
                *atoms = out_atoms;
                for (_, p) in poses {
                    pose_values.push(p);
                }
                msg["poses"] = Value::Array(pose_values);
            }
        }
        if !caps.compact_views {
            return;
        }
        msg["ac"] = json!(1);
        if is_full {
            self.apps.reset(BRIDGE_APP_SLOTS);
            self.layers.reset(BRIDGE_LAYER_SLOTS);
            self.atom_order.clear();
            if let Some(rows) = msg["atoms"].as_array() {
                self.atom_order
                    .extend(rows.iter().filter_map(|r| r.get(0).and_then(Value::as_u64)));
            }
            self.screen_order.clear();
            if let Some(rows) = msg["screen"].as_array() {
                self.screen_order
                    .extend(rows.iter().filter_map(|r| r.get(0).and_then(Value::as_u64)));
            }
        } else {
            let new_atom_order: Vec<u64> = msg["atom_order"]
                .as_array()
                .map(|arr| arr.iter().filter_map(Value::as_u64).collect())
                .unwrap_or_default();
            let new_screen_order: Vec<u64> = msg["screen_order"]
                .as_array()
                .map(|arr| arr.iter().filter_map(Value::as_u64).collect())
                .unwrap_or_default();
            if caps.order_runs {
                if let Some(obj) = msg.as_object_mut() {
                    obj.remove("atom_order");
                    let atom_runs = encode_order_runs(
                        &self.atom_order,
                        &new_atom_order,
                        &mut self.order_pos,
                    );
                    obj.insert("atom_runs".into(), atom_runs);
                    obj.remove("screen_order");
                    let screen_runs = encode_order_runs(
                        &self.screen_order,
                        &new_screen_order,
                        &mut self.order_pos,
                    );
                    obj.insert("screen_runs".into(), screen_runs);
                }
            }
            self.atom_order = new_atom_order;
            self.screen_order = new_screen_order;
        }
        if let Some(rows) = msg["atoms"].as_array_mut() {
            for row in rows {
                if let Some(app) = row.get_mut(5) {
                    self.compress_app(app, caps.layer_cache);
                }
            }
        }
        if let Some(rows) = msg["screen"].as_array_mut() {
            for row in rows {
                if let Some(app) = row.get_mut(3) {
                    self.compress_app(app, caps.layer_cache);
                }
            }
        }
    }
}

#[derive(Clone)]
struct WingetQuery {
    controls: Vec<String>,
    props: Vec<String>,
    created: Instant,
}

/// Complete client view state reconstructed from published `"view"` / `"view_delta"`
/// frames so `publish_map` can always emit a `Kind::Full` `"view"` resync after
/// WebSocket backpressure even when the underlying map has no new changes.
#[derive(Clone, Default)]
struct CachedView {
    cx: Value,
    cy: Value,
    rx: Value,
    ry: Value,
    tl: Option<Value>,
    mob_id: Option<Value>,
    eye_pixel: Option<Value>,
    pipeline: bool,
    atoms: dmrun_core::fast::HashMap<u64, Value>,
    atom_order: Vec<u64>,
    screen: dmrun_core::fast::HashMap<u64, Value>,
    screen_order: Vec<u64>,
    keep_scratch: dmrun_core::fast::HashSet<u64>,
}

impl CachedView {
    fn update(&mut self, msg: &Value) {
        self.cx = msg["cx"].clone();
        self.cy = msg["cy"].clone();
        self.rx = msg["rx"].clone();
        self.ry = msg["ry"].clone();
        self.tl = msg.get("tl").cloned();
        self.mob_id = msg.get("mobId").cloned();
        self.eye_pixel = msg.get("eyePixel").cloned();
        self.pipeline = msg.get("pipeline").and_then(Value::as_bool).unwrap_or(false);

        let is_full = msg["t"] == "view";
        if is_full {
            self.atoms.clear();
            self.atom_order.clear();
            self.screen.clear();
            self.screen_order.clear();
        }
        if let Some(rows) = msg["atoms"].as_array() {
            for row in rows {
                if let Some(id) = row.get(0).and_then(Value::as_u64) {
                    self.atoms.insert(id, row.clone());
                    if is_full {
                        self.atom_order.push(id);
                    }
                }
            }
        }
        if !is_full {
            if let Some(order) = msg["atom_order"].as_array() {
                let order_unchanged = order.len() == self.atom_order.len()
                    && order
                        .iter()
                        .zip(&self.atom_order)
                        .all(|(v, &id)| v.as_u64() == Some(id));
                if !order_unchanged {
                    self.atom_order.clear();
                    self.atom_order.extend(order.iter().filter_map(Value::as_u64));
                    if self.atoms.len() > self.atom_order.len()
                        || self.atom_order.iter().any(|id| !self.atoms.contains_key(id))
                    {
                        self.keep_scratch.clear();
                        self.keep_scratch.extend(self.atom_order.iter().copied());
                        let keep = &self.keep_scratch;
                        self.atoms.retain(|id, _| keep.contains(id));
                    }
                }
            }
        }
        if let Some(rows) = msg["screen"].as_array() {
            for row in rows {
                if let Some(id) = row.get(0).and_then(Value::as_u64) {
                    self.screen.insert(id, row.clone());
                    if is_full {
                        self.screen_order.push(id);
                    }
                }
            }
        }
        if !is_full {
            if let Some(order) = msg["screen_order"].as_array() {
                let order_unchanged = order.len() == self.screen_order.len()
                    && order
                        .iter()
                        .zip(&self.screen_order)
                        .all(|(v, &id)| v.as_u64() == Some(id));
                if !order_unchanged {
                    self.screen_order.clear();
                    self.screen_order.extend(order.iter().filter_map(Value::as_u64));
                    if self.screen.len() > self.screen_order.len() {
                        self.keep_scratch.clear();
                        self.keep_scratch.extend(self.screen_order.iter().copied());
                        let keep = &self.keep_scratch;
                        self.screen.retain(|id, _| keep.contains(id));
                    }
                }
            }
        }
    }

    fn to_full_view(&self) -> Value {
        let rows: Vec<&Value> = self
            .atom_order
            .iter()
            .filter_map(|id| self.atoms.get(id))
            .collect();
        let screen: Vec<&Value> = self
            .screen_order
            .iter()
            .filter_map(|id| self.screen.get(id))
            .collect();
        let mut msg = json!({
            "t": "view",
            "cx": self.cx,
            "cy": self.cy,
            "rx": self.rx,
            "ry": self.ry,
            "atoms": rows,
            "screen": screen,
        });
        if let Some(tl) = &self.tl {
            msg["tl"] = tl.clone();
        }
        if let Some(mob_id) = &self.mob_id {
            msg["mobId"] = mob_id.clone();
        }
        if let Some(eye_pixel) = &self.eye_pixel {
            msg["eyePixel"] = eye_pixel.clone();
        }
        if self.pipeline {
            msg["pipeline"] = true.into();
        }
        msg
    }
}

#[derive(Default)]
struct NativeState {
    verbs: BTreeMap<u32, VerbInfo>,
    wide_verbs: bool,
    self_ref: Option<u32>,
    icons: Option<ResourceSession>,
    downloading: bool,
    demand_load: bool,
    preload_url: Option<url::Url>,
    http_pending: bool,
    skin_resource: Option<u32>,
    map_control: Option<String>,
    allow_deltas: bool,
    pending_full_resync: bool,
    last_view: Option<CachedView>,
    view_compressor: BridgeViewCompressor,
    map: view::MapView,
    map_version: u32,
    /// `0x0072` server information, preserved for later native-map work.
    server_info: Option<Vec<u8>>,
    config_flags: u32,
    movement_mode: u8,
    init_complete: bool,
    announced_slots: usize,
    expected_slots: Option<usize>,
    winget_queries: BTreeMap<u32, WingetQuery>,
    measure_queries: BTreeMap<u32, Instant>,
    input_prompts: BTreeMap<u32, dmrun_protocol::byond_ui::Prompt>,
    resolving_lists: std::collections::BTreeSet<u32>,
    mouse_press: Option<MousePress>,
    hovered: Option<u64>,
    stat_control: Option<String>,
    stat_panels: StatPanelState,
    cues: PendingCues,
}

#[derive(Clone)]
struct PreloadContext {
    packages: Arc<http_preload::Packages>,
    explicit_url: Option<url::Url>,
    use_env_proxy: bool,
    peer: Option<std::net::IpAddr>,
    closing: Arc<AtomicBool>,
}

struct MousePress {
    id: u64,
    target: Option<click::Target>,
    screen_loc: Option<String>,
    button: String,
}

fn stat_control(skin: &Value) -> Option<String> {
    let infos = skin["windows"].as_object()?.iter().flat_map(|(window, value)| {
        value["elems"].as_array().into_iter().flatten().filter_map(move |elem| {
            elem["type"].as_str()?.eq_ignore_ascii_case("INFO").then_some(())?;
            let default = elem["is-default"].as_str().is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
            Some((default, window, elem["id"].as_str()?))
        })
    });
    let (_, window, elem) = infos.max_by_key(|(default, _, _)| *default)?;
    Some(format!("{window}.{elem}"))
}

impl NativeState {
    fn record_view(&mut self, msg: &Value) {
        self.last_view
            .get_or_insert_with(CachedView::default)
            .update(msg);
    }

    fn prune_winget_queries(&mut self, now: Instant) {
        self.winget_queries
            .retain(|_, q| now.duration_since(q.created) < WINGET_QUERY_TTL);
        while self.winget_queries.len() >= MAX_WINGET_QUERIES {
            let Some(&oldest_id) = self
                .winget_queries
                .iter()
                .min_by_key(|(_, q)| q.created)
                .map(|(id, _)| id)
            else {
                break;
            };
            self.winget_queries.remove(&oldest_id);
        }
    }

    fn prune_measure_queries(&mut self, now: Instant) {
        self.measure_queries
            .retain(|_, created| now.duration_since(*created) < WINGET_QUERY_TTL);
    }

    fn clear_pending_queries(&mut self) {
        self.winget_queries.clear();
        self.measure_queries.clear();
        self.input_prompts.clear();
        self.resolving_lists.clear();
    }

    /// Prune mob-owned verbs from the previous mob on mob switch (`0x0071`),
    /// retaining client-owned verbs (`src_kind == 0x08` or bound to client appearance).
    fn prune_mob_verbs(&mut self) {
        let map = &self.map;
        self.verbs
            .retain(|&id, v| v.src_kind == 0x08 || (v.src_kind == 0 && map.is_client_verb(id)));
    }

    fn set_icon_size(&mut self, body: &[u8]) {
        if let (Some(width), Some(height)) = (
            le_u16(body),
            body.get(2..).and_then(le_u16),
        ) {
            self.map.set_icon_size(width, height);
            if let Some(icons) = self.icons.as_mut() {
                icons.set_icon_size(width, height);
            }
        }
    }

    fn publish_completed_previews(&mut self, files: &Mutex<BrowserResources>) -> bool {
        let Some(icons) = self.icons.as_mut() else { return false };
        let ids = icons.take_completed_previews();
        if ids.is_empty() { return false; }
        files.lock().unwrap().publish_previews(ids, icons);
        self.map.resources_changed();
        true
    }

    fn mouse(&mut self, kind: &str, message: &Value) -> Option<Vec<u8>> {
        let id = message["id"].as_u64()?;
        let sl = message["sl"]
            .as_str()
            .or_else(|| message["screen_loc"].as_str());
        let control = self
            .map_control
            .as_deref()
            .or_else(|| message["control"].as_str())?;
        let wide = self.wide_verbs;
        if matches!(kind, "mouse_exited" | "exit") {
            if self.hovered != Some(id) {
                return None;
            }
            let body = click::encode_mouse(8, None, control, message, wide)?;
            self.hovered = None;
            return Some(body);
        }
        if matches!(kind, "mouse_up" | "mouseup")
            && self.mouse_press.as_ref().is_some_and(|p| Some(p.button.as_str()) == click::button(message))
        {
            self.mouse_press = None;
        }
        let target = if id == 0 { None } else { Some(self.map.pick_at(id, sl)?) };
        match kind {
            "click" | "dblclick" => {
                let sub = if kind == "dblclick" || message["double"] == true { 4 } else { 3 };
                click::encode_mouse(sub, Some(target?), control, message, wide)
            }
            "mouse_down" | "mousedown" => {
                self.mouse_press = None;
                let button = click::button(message)?;
                let body = click::encode_mouse(6, target, control, message, wide)?;
                self.mouse_press = Some(MousePress { id, target, screen_loc: sl.map(str::to_owned), button: button.into() });
                Some(body)
            }
            "mouse_up" | "mouseup" => click::encode_mouse(5, target, control, message, wide),
            "mouse_drag" | "mouse_drop" | "drag" | "drop" => {
                let press = self.mouse_press.as_ref()?;
                if Some(press.button.as_str()) != click::button(message) {
                    return None;
                }
                if press.id != 0 {
                    self.map.pick_at(press.id, press.screen_loc.as_deref())?;
                }
                click::encode_drag(matches!(kind, "mouse_drop" | "drop"), press.target, target, control, message, wide)
            }
            "mouse_wheel" => click::encode_wheel(target, control, message, wide),
            _ => {
                let body = click::encode_mouse(8, target, control, message, wide)?;
                self.hovered = target.map(|_| id);
                Some(body)
            }
        }
    }

    fn stat_click(&self, id: u64) -> Option<Vec<u8>> {
        let (kind, reference, panel) = self.stat_panels.click_target(id)?;
        let (kind, reference) = match kind {
            1 => (3, self.map.stat_turf_reference(reference)?),
            2 | 3 => (kind - 1, reference),
            4 => (4, reference),
            _ => return None,
        };
        let control = self.stat_control.as_deref().unwrap_or("statwindow.stat");
        click::encode_stat_click(kind, reference, panel, control, self.wide_verbs)
    }
}

const CUE_TTL: Duration = Duration::from_secs(5);
const MAX_PENDING_CUES: usize = 128;

enum Cue {
    Sound(SoundPacket),
    Flick { target: FlickTarget, browser_id: u64 },
}

impl Cue {
    fn slot(&self) -> u32 {
        match self {
            Self::Sound(pkt) => pkt.slot,
            Self::Flick { target, .. } => match target {
                FlickTarget::Icon { icon_slot, .. } | FlickTarget::State { icon_slot, .. } => *icon_slot,
            },
        }
    }

    fn message(&self, path: Option<&str>) -> Option<Value> {
        match self {
            Self::Sound(pkt) => {
                let file = if pkt.slot == NULL_SLOT {
                    None
                } else if pkt.status & SOUND_UPDATE != 0 {
                    path
                } else {
                    Some(path?)
                };
                Some(dmrun_protocol::byond_media::sound_to_json(pkt, file.map(str::to_owned)))
            }
            Self::Flick { target, browser_id } => {
                if !matches!(self.slot(), NULL_SLOT | u32::MAX) {
                    path?;
                }
                Some(match target {
                    FlickTarget::State { state, .. } => json!({"t": "flick", "id": browser_id, "kind": "state", "value": state, "icon": path}),
                    FlickTarget::Icon { .. } => json!({"t": "flick", "id": browser_id, "kind": "icon", "value": path?}),
                })
            }
        }
    }
}

const SOUND_UPDATE: u8 = 16;

#[derive(Default)]
struct PendingCues(VecDeque<(Instant, Cue)>);

impl PendingCues {
    fn push(&mut self, cue: Cue, now: Instant) {
        match &cue {
            Cue::Sound(pkt) if pkt.status & SOUND_UPDATE == 0 && (pkt.slot == NULL_SLOT || !pkt.wait) => {
                if pkt.slot == NULL_SLOT || pkt.channel != 0 {
                    self.0.retain(|(_, earlier)| {
                        !matches!(earlier, Cue::Sound(old) if old.channel == pkt.channel
                            || (pkt.slot == NULL_SLOT && pkt.channel == 0))
                    });
                }
            }
            Cue::Flick { browser_id, .. } => {
                self.0.retain(|(_, earlier)| !matches!(earlier, Cue::Flick { browser_id: old, .. } if old == browser_id));
            }
            _ => {}
        }
        if self.0.len() == MAX_PENDING_CUES {
            self.0.pop_front();
        }
        self.0.push_back((now, cue));
    }

    fn clear(&mut self) {
        self.0.clear();
    }

    fn flush<'a>(
        &mut self,
        now: Instant,
        path: impl Fn(&Cue) -> Option<&'a str>,
        live: impl Fn(&Cue) -> bool,
        mut send: impl FnMut(Value),
    ) {
        let mut waiting = std::collections::BTreeSet::new();
        self.0.retain(|(created, cue)| {
            if now.duration_since(*created) >= CUE_TTL || !live(cue) {
                return false;
            }
            let channel = match cue {
                Cue::Sound(pkt) if pkt.channel != 0 && pkt.status & SOUND_UPDATE == 0 => Some(pkt.channel),
                _ => None,
            };
            if channel.is_some_and(|channel| waiting.contains(&channel)) {
                return true;
            }
            if let Some(message) = cue.message(path(cue)) {
                send(message);
                return false;
            }
            waiting.extend(channel);
            true
        });
    }
}

fn flick_entity(target: &FlickTarget) -> (u8, u32) {
    match target {
        FlickTarget::Icon { atom_kind, atom_id, .. } | FlickTarget::State { atom_kind, atom_id, .. } => (*atom_kind, *atom_id),
    }
}

fn flush_cues(session: &mut NativeState, out: &BridgeOut) {
    if session.cues.0.is_empty() {
        return;
    }
    let icons = session.icons.as_ref();
    let map = &session.map;
    session.cues.flush(
        Instant::now(),
        |cue| match cue {
            Cue::Sound(_) => icons?.sound_path(cue.slot()),
            Cue::Flick { .. } => icons?.icon_path(cue.slot()),
        },
        |cue| match cue {
            Cue::Sound(_) => true,
            Cue::Flick { target, browser_id } => {
                let (kind, reference) = flick_entity(target);
                map.entity_browser_id(kind, reference) == Some(*browser_id)
            }
        },
        |mut message| {
            let _ = out.send(message.to_string());
            if let Some(screen_id) = message["id"].as_u64().and_then(|id| map.screen_flick_id(id)) {
                message["id"] = json!(screen_id);
                let _ = out.send(message.to_string());
            }
        },
    );
}

fn read_loop(
    mut reader: NativeReader,
    writer: Arc<Mutex<NativeWriter>>,
    state: Arc<Mutex<NativeState>>,
    out: BridgeOut,
    cache: SessionCache,
    hub_cred: Option<HubCred>,
    is_guest: bool,
    preload: &PreloadContext,
    ready_sent: Arc<AtomicBool>,
    ready_gate: Arc<Mutex<ReadyGate>>,
) -> Option<Value> {
    let mut ready_due = false;
    let mut entry = entry::Entry::default();
    // Stock DreamSeeker sends its first keepalive after the 25th 0x0007
    // worldstate frame, then one every 1000.
    let mut ping_count = 975u16;
    let mut ping_outstanding = false;

    let mut verbs_changed = false;
    let mut map_notices = std::collections::HashSet::new();
    let mut list_queue = std::collections::VecDeque::<(u32, Value)>::new();
    let mut trace_unhandled: std::collections::HashSet<u16> = std::collections::HashSet::new();
    let mut deferred_ui = std::collections::VecDeque::<dmrun_protocol::byond_client::Frame>::new();
    let mut deferred_bytes = 0;

    let mut end = None;
    let mut certificate_sent = false;
    let mut pending_cert_key: Option<String> = None;
    while !preload.closing.load(Ordering::Acquire) {
        let (allow_media, pump_batches) = {
            let mut session = state.lock().unwrap();
            let batches = if session.downloading {
                session
                    .icons
                    .as_mut()
                    .map(|icons| icons.pump_declarations(Instant::now()))
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            (!session.http_pending, batches)
        };
        let mut send_ok = true;
        let pre_ready = !ready_sent.load(Ordering::Acquire);
        for batch in pump_batches {
            let body = batch.wire_body(pre_ready);
            if !send_native(&writer, &out, |w| w.send(0x003c, &body)) {
                send_ok = false;
                break;
            }
        }
        if !send_ok { break; }
        let (request, awaiting_files, waiting_for_ui) = {
            let mut files = cache.files.lock().unwrap();
            let request = ready_sent.load(Ordering::Acquire).then(|| files.next_request_with_media(allow_media)).flatten();
            (request, !files.ready(), files.waiting_for_ui_files())
        };
        if let Some(slot) = request {
            if !request_asset(&writer, &out, slot) { break; }
        }
        let next = if waiting_for_ui { None } else { deferred_ui.pop_front() };
        let from_deferred = next.is_some();
        let read = match next {
            Some(frame) => {
                deferred_bytes -= frame.body.len();
                Ok(frame)
            }
            None => reader.recv(),
        };
        let mut frame = match read {
            Ok(frame) => frame,
            Err(_) if preload.closing.load(Ordering::Acquire) => break,
            Err(error) => {
                let msg = if error.kind() == io::ErrorKind::UnexpectedEof {
                    let phase = if state.lock().unwrap().downloading {
                        " during resource preload"
                    } else if awaiting_files {
                        " during a resource transfer"
                    } else {
                        ""
                    };
                    format!("the native upstream closed the connection{phase}")
                } else {
                    format!("native upstream read failed: {error}")
                };
                notify(&out, &msg);
                if !entry.entered() {
                    end = Some(json!({
                        "t": "denied",
                        "reason": "upstream_closed",
                        "message": msg,
                    }));
                }
                break;
            }
        };
        if frame.kind == 0x009f {
            let step = cache.files.lock().unwrap().receive_push(&frame.body);
            match step {
                Ok(None) => {}
                Ok(Some(PushStep::Ack(ack))) => {
                    if !send_native(&writer, &out, |w| w.send(0x009f, &ack)) { break; }
                    continue;
                }
                Ok(Some(PushStep::Complete(Some(message)))) => {
                    let (kind, body) = dmrun_protocol::byond_ui::encode_display(&message).unwrap();
                    frame = dmrun_protocol::byond_client::Frame { kind, body };
                }
                Ok(Some(PushStep::Complete(None))) => continue,
                Err(error) => {
                    notify(&out, &format!("invalid native server-pushed file: {error}"));
                    break;
                }
            }
        }
        // A page can synchronously request its script or style as soon as
        // the browser receives it. Keep subsequent UI calls in wire order,
        // while allowing independent WINGET/MEASURE_TEXT probes through when
        // no window mutation is deferred ahead of them.
        let defer_this = waiting_for_ui
            && is_deferred_ui_frame(frame.kind)
            && (!matches!(
                frame.kind,
                dmrun_protocol::byond_ui::WINGET | dmrun_protocol::byond_ui::MEASURE_TEXT
            ) || deferred_ui.iter().any(|f| {
                matches!(
                    f.kind,
                    dmrun_protocol::byond_ui::WINSET
                        | dmrun_protocol::byond_ui::WINCLONE
                        | dmrun_protocol::byond_ui::WINSHOW
                        | dmrun_protocol::byond_ui::BROWSE
                        | 0x00af
                )
            }));
        if defer_this {
            deferred_bytes += frame.body.len();
            if deferred_bytes > MAX_DEFERRED_UI_BYTES || deferred_ui.len() >= MAX_DEFERRED_UI_FRAMES {
                notify(&out, "native UI exceeded its pending resource queue");
                break;
            }
            deferred_ui.push_back(frame);
            continue;
        }

        if is_view_frame(frame.kind) {
            // Coalesce raw view frames BEFORE locking `state`, so `input_loop`
            // clicks/moves/topics never wait on socket coalescing polls.
            let mut batch = vec![frame];
            let mut read_error: Option<io::Error> = None;
            if !from_deferred && !preload.closing.load(Ordering::Acquire) {
                let mut wait_deadline: Option<Instant> = None;
                while batch.len() <= MAX_COALESCED_VIEW_FRAMES {
                    let last = batch.last().unwrap();
                    let next_kind = reader.next_available_kind().or_else(|| {
                        if !is_partial_tick_view_frame(last.kind, &last.body) {
                            return None;
                        }
                        let now = Instant::now();
                        let deadline =
                            *wait_deadline.get_or_insert(now + MAX_VIEW_COALESCE_BATCH_WAIT);
                        let remaining = deadline.saturating_duration_since(now);
                        if remaining.is_zero() {
                            return None;
                        }
                        reader.wait_next_available_kind(remaining.min(VIEW_COALESCE_POLL_WAIT))
                    });
                    if !next_kind.is_some_and(is_view_frame) {
                        break;
                    }
                    match reader.recv() {
                        Ok(next_frame) => batch.push(next_frame),
                        Err(error) => {
                            read_error = Some(error);
                            break;
                        }
                    }
                }
            }
            let need_drain = {
                let mut session = state.lock().unwrap();
                if session.map_version == 516 {
                    for current in batch {
                        if current.kind == 0x0007 {
                            bump_ping_count(&mut ping_count, &mut ping_outstanding, &writer);
                        }
                        if let Err(reason) = session.map.apply(current.kind, &current.body) {
                            if map_notices.insert((current.kind, reason)) {
                                notify(
                                    &out,
                                    &format!("native map type {}: {reason}", current.kind),
                                );
                            }
                        }
                    }
                    let need_drain =
                        publish_map_inner(&mut session, &out, &mut map_notices, &cache.files, false);
                    flush_cues(&mut session, &out);
                    need_drain
                } else {
                    for current in batch {
                        if current.kind == 0x0007 {
                            bump_ping_count(&mut ping_count, &mut ping_outstanding, &writer);
                        }
                    }
                    if map_notices.insert((0, "version")) {
                        notify(&out, "map decoding requires a 516 upstream");
                    }
                    flush_cues(&mut session, &out);
                    false
                }
            };
            if need_drain {
                drain_and_republish(&state, &out, &mut map_notices, &cache.files);
            }
            if let Some(error) = read_error {
                if !preload.closing.load(Ordering::Acquire) {
                    if error.kind() == io::ErrorKind::UnexpectedEof {
                        notify(&out, "the native upstream closed the connection");
                    } else {
                        notify(&out, &format!("native upstream read failed: {error}"));
                    }
                }
                break;
            }
            continue;
        }

        match frame.kind {
            0x000e => {
                if let Err(error) = cache.files.lock().unwrap().handle(frame.kind, &frame.body) {
                    notify(&out, &format!("invalid native browser resource table: {error}"));
                    break;
                }
                let need_drain = {
                    let mut session = state.lock().unwrap();
                    if session.init_complete {
                        let (slots, reused) = match session.icons.as_mut().unwrap().announce_late(&frame.body) {
                            Ok(slots) => slots,
                            Err(error) => {
                                notify(&out, &format!("invalid late native resource table: {error}"));
                                break;
                            }
                        };
                        let mut relevant_icon = false;
                        let mut files = cache.files.lock().unwrap();
                        for slot in slots {
                            if session.icons.as_ref().unwrap().is_icon_slot(slot) {
                                if session.map.uses_slot(slot) {
                                    relevant_icon = true;
                                }
                            } else if !session.demand_load {
                                files.queue_media(slot);
                            }
                        }
                        drop(files);
                        // Only rebuild/republish when a reused slot or an icon referenced
                        // by our current view appeared; ignore unrelated players' late slots.
                        if reused || relevant_icon {
                            session.map.resources_changed();
                        }
                        let need_drain = if session.publish_completed_previews(&cache.files)
                            || reused
                            || relevant_icon
                        {
                            publish_map_inner(&mut session, &out, &mut map_notices, &cache.files, false)
                        } else {
                            false
                        };
                        flush_cues(&mut session, &out);
                        Some(need_drain)
                    } else {
                        None
                    }
                };
                if let Some(need_drain) = need_drain {
                    if need_drain {
                        drain_and_republish(&state, &out, &mut map_notices, &cache.files);
                    }
                    continue;
                }
                let mut session = state.lock().unwrap();
                let icons = session.icons.as_mut().unwrap();
                if let Err(error) = icons.announce(&frame.body) {
                    notify(&out, &format!("unsupported native resource table: {error}"));
                    break;
                }
                session.publish_completed_previews(&cache.files);
                // Stock servers can announce dynamic icons used elsewhere in
                // the world. Request startup recipes only when a view uses them.
                session.announced_slots += frame.body.len() / 5;
                if trace_enabled() {
                    eprintln!(
                        "[bridge-trace] 0x000e table: frag_slots={} total_slots={} expected={:?} init_complete={}",
                        frame.body.len() / 5,
                        session.announced_slots,
                        session.expected_slots,
                        session.init_complete
                    );
                }
                let complete = session.expected_slots.is_some_and(|count| count == session.announced_slots);
                if !ready_due && (complete || (session.expected_slots.is_none() && frame.body.is_empty())) {
                    ready_due = true;
                    let state = state.clone();
                    let writer = writer.clone();
                    let ready = ready_sent.clone();
                    let out = out.clone();
                    let files = cache.files.clone();
                    let preload = preload.clone();
                    let gate = ready_gate.clone();
                    thread::spawn(move || {
                        thread::sleep(READY_FALLBACK);
                        if !begin_preload(&state, &writer, &ready, &gate, &out, &files, &preload) {
                            if let Ok(w) = writer.lock() { w.shutdown(); }
                        }
                    });
                }
            }
            0x00cd => {
                if trace_enabled() { eprintln!("[bridge-trace] 0x00cd entry boundary"); }
                if !begin_preload(&state, &writer, &ready_sent, &ready_gate, &out, &cache.files, preload) { break; }
            }
            0x0071 => {
                if trace_enabled() { eprintln!("[bridge-trace] 0x0071 self_ref={:?}", le_u32(&frame.body)); }
                // The client's own mob reference, plus a trailing flag byte.
                if let Some(value) = le_u32(&frame.body) {
                    if let Ok(mut state) = state.lock() {
                        let mob_switched = state.self_ref.is_some_and(|prev| prev != value);
                        if mob_switched {
                            state.prune_mob_verbs();
                            verbs_changed = true;
                            if reader.next_available_kind() != Some(0x0011) {
                                let list = visible_verb_list(&state.verbs);
                                let _ = out.send(json!({ "t":"verbs", "list":list }).to_string());
                                verbs_changed = false;
                            }
                        }
                        state.self_ref = Some(value);
                        state.map.set_controlled_mob(value);
                        if entry.entered() {
                            publish_map(&mut state, &out, &mut map_notices, &cache.files);
                        }
                    }
                    if entry.enter(&out) {
                        if let Ok(mut writer) = writer.lock() {
                            // glitz mode 0x007f, then one world refresh.
                            let _ = writer.send(0x000d, &[0x7f, 0x00]);
                            let _ = writer.send(0x0019, &[]);
                        }
                    }
                }
            }
            0x003b => {
                // Global config: the FormatFlags word at [12:16], and the
                // extra/extended_mouse word at [16:20] only when bit 31 is set.
                if frame.body.len() >= 16 {
                    let flags = le_u32(&frame.body[12..]).unwrap_or(0);
                    let has_extra = (flags & 0x8000_0000) != 0 && frame.body.len() >= 20;
                    let extra = if has_extra {
                        le_u32(&frame.body[16..]).unwrap_or(0)
                    } else {
                        0
                    };
                    if let Ok(mut state) = state.lock() {
                        state.config_flags = flags;
                        // Byte 6 is set by stock 516 when
                        // preload_rsc is 0 or a URL. New() may set a URL later.
                        if !state.init_complete {
                            state.demand_load |= frame.body[6] == 1;
                        }
                        state.expected_slots = le_u32(&frame.body[8..12]).map(|n| n as usize);
                        if trace_enabled() {
                            eprintln!(
                                "[bridge-trace] 0x003b config: flags={flags:#x} expected_slots={:?} body_len={}",
                                state.expected_slots,
                                frame.body.len()
                            );
                        }
                        state.movement_mode = if has_extra {
                            ((extra >> 2) & 3) as u8
                        } else {
                            0
                        };
                    }
                }
                if let Some(url) = http_preload::advertised_url(&frame.body) {
                    if preload.explicit_url.is_none() {
                        let start = {
                            let mut state = state.lock().unwrap();
                            let changed = state.preload_url.as_ref() != Some(&url);
                            state.preload_url = Some(url.clone());
                            state.demand_load = true;
                            changed && state.init_complete
                        };
                        if start { start_http_preload(url, &state, &writer, &ready_sent, &out, &cache.files, preload); }
                    }
                }
            }
            0x0037 => {
                if let Some(tick_ms) = le_u32(&frame.body).filter(|_| frame.body.len() >= 8) {
                    let mut session = state.lock().unwrap();
                    session.map.set_tick_ms(tick_ms);
                    if !reader.next_available_kind().is_some_and(is_view_frame) {
                        publish_map(&mut session, &out, &mut map_notices, &cache.files);
                    }
                }
            }
            0x00c8 => {
                if let Ok(mut state) = state.lock() {
                    state.set_icon_size(&frame.body);
                }
            }
            0x0072 => {
                if let Ok(mut state) = state.lock() {
                    state.server_info = Some(frame.body.clone());
                }
            }
            0x00af => match custom_skin(&frame.body) {
                Ok(Some(source)) => {
                    let skin = match dmrun_protocol::skin::parse(&source) {
                        Ok(skin) => skin,
                        Err(reason) => {
                            notify(&out, reason);
                            continue;
                        }
                    };
                    {
                        let mut session = state.lock().unwrap();
                        session.map_control = dmrun_protocol::skin::default_map(&skin);
                        session.stat_control = stat_control(&skin);
                    }
                    let _ = out.send(json!({"t":"skin", "skin":skin}).to_string());
                }
                Ok(None) => {}
                Err(reason) => notify(&out, reason),
            },
            0x00ef => {
                if let Some(resource) = le_u32(&frame.body) {
                    if let Ok(mut state) = state.lock() {
                        state.skin_resource = Some(resource);
                    }
                }
            }
            0x008f => {
                if trace_enabled() { eprintln!("[bridge-trace] 0x008f idle probe len={}", frame.body.len()); }
                // Idle probe: answer with the same body as 0x0090 or the
                // server times the connection out.
                if let Ok(mut writer) = writer.lock() {
                    let _ = writer.send(0x0090, &frame.body);
                }
            }
            0x0016 => {
                ping_outstanding = false;
                ping_count = 0;
            }
            0x0011 => {
                let mut session = state.lock().unwrap();
                if let Some(verb) = parse_verb(&frame.body, session.wide_verbs) {
                    session.verbs.insert(verb.id, verb);
                    verbs_changed = true;
                }
                if verbs_changed && reader.next_available_kind() != Some(0x0011) {
                    let list = visible_verb_list(&session.verbs);
                    let _ = out.send(json!({ "t":"verbs", "list":list }).to_string());
                    verbs_changed = false;
                }
            }
            dmrun_protocol::byond_ui::WORLD_REBOOT => {
                if let Ok(mut session) = state.lock() {
                    session.cues.clear();
                    session.clear_pending_queries();
                }
                end = dmrun_protocol::byond_ui::decode_display(frame.kind, &frame.body);
                if end.is_none() {
                    notify(&out, "invalid native reboot notice");
                }
                break;
            }
            182 => entry.notice(&frame.body),
            0x0000 => {
                if !entry.entered() && frame.body == [9, 0] {
                    end = Some(profiles::hub_certificate_failed());
                } else {
                    end = Some(entry.quit(&frame.body, is_guest, &out));
                }
                break;
            }
            0x001c => {
                let certificate = hub_cred.as_ref().filter(|_| !certificate_sent).and_then(|cred| {
                    if let Some(secret) = cred.key_secret.filter(|&s| s != 0 && cred.key_id != 0) {
                        match dmrun_protocol::byond_client::request_certificate_authenticated(
                            cred.key_id,
                            secret,
                            DEFAULT_CONNECT_TIMEOUT,
                        ) {
                            Ok(cert) => Some(cert),
                            Err(err) => {
                                eprintln!("[bridge] authenticated Hub cert request failed: {err}");
                                None
                            }
                        }
                    } else {
                        match dmrun_protocol::byond_client::request_certificate_with_key(
                            cred.key_id,
                            &cred.password_hash,
                            DEFAULT_CONNECT_TIMEOUT,
                        ) {
                            Ok(cert) => Some(cert),
                            Err(err) => {
                                eprintln!("[bridge] Hub cert request failed: {err}");
                                None
                            }
                        }
                    }
                });
                if preload.closing.load(Ordering::Acquire) {
                    break;
                }
                if let Some((cert_id, cert_key)) = certificate {
                    certificate_sent = true;
                    pending_cert_key = (!cert_key.is_empty()).then_some(cert_key);
                    let mut body = [0u8; 5];
                    body[1..].copy_from_slice(&cert_id.to_le_bytes());
                    if !send_native(&writer, &out, |w| w.send(0x0036, &body)) {
                        break;
                    }
                    continue;
                }
                end = Some(if hub_cred.is_some() {
                    profiles::hub_certificate_failed()
                } else {
                    json!({"t":"denied","reason":"hub_certificate_required"})
                });
                if let Ok(mut writer) = writer.lock() {
                    let _ = writer.send(dmrun_protocol::byond_client::QUIT, &[]);
                }
                break;
            }
            0x0036 => {
                // Stock BYOND 516 DreamDaemon & DreamSeeker both advance the
                // RUNSUB session key immediately after `S>C 0x0036` using the
                // Hub-returned certificate key string.
                if let Some(cert_key) = pending_cert_key.take() {
                    reader.rekey_after_cert(&cert_key);
                    if let Ok(mut writer) = writer.lock() {
                        writer.rekey_after_cert(&cert_key);
                    }
                }
            }
            0x00a9 => {
                if let Some((id, query)) = parse_winget_query(&frame.body) {
                    if let Ok(mut state) = state.lock() {
                        state.prune_winget_queries(Instant::now());
                        state.winget_queries.insert(id, query.clone());
                    }
                    let _ = out.send(json!({
                        "t": "winget",
                        "id": id,
                        "controls": query.controls,
                        "props": query.props,
                    }).to_string());
                }
            }
            dmrun_protocol::byond_ui::MEASURE_TEXT => {
                if let Some((id, message)) = dmrun_protocol::byond_ui::decode_measure_text(&frame.body) {
                    let now = Instant::now();
                    let mut session = state.lock().unwrap();
                    session.prune_measure_queries(now);
                    if session.measure_queries.len() < MAX_MEASURE_QUERIES
                        && session.measure_queries.insert(id, now).is_none()
                    {
                        let _ = out.send(message.to_string());
                    }
                }
            }
            dmrun_protocol::byond_ui::INPUT | dmrun_protocol::byond_ui::ALERT => {
                if let Some((id, dialog, mut prompt)) = dmrun_protocol::byond_ui::decode_prompt(frame.kind, &frame.body) {
                    if frame.kind == dmrun_protocol::byond_ui::INPUT && input_prompt_is_cancelable(&frame.body) {
                        prompt["cancelable"] = json!(true);
                    }
                    if matches!(dialog, dmrun_protocol::byond_ui::Prompt::List(_)) {
                        if list_queue.len() >= 64 { break; }
                        if list_queue.is_empty() {
                            if !send_native(&writer, &out, |w| w.send(100, &dmrun_protocol::byond_ui::list_query(id))) { break; }
                        }
                        list_queue.push_back((id, prompt));
                        continue;
                    }
                    if let Ok(mut state) = state.lock() {
                        state.input_prompts.insert(id, dialog);
                    }
                    let _ = out.send(prompt.to_string());
                } else {
                    notify(&out, "the upstream sent an unsupported native prompt");
                }
            }
            63 if !list_queue.is_empty() => {
                let Some(choices) = dmrun_protocol::byond_ui::list_choices(&frame.body) else { break };
                let (id, mut prompt) = list_queue.pop_front().unwrap();
                prompt["choices"] = json!(choices);
                if let Ok(mut state) = state.lock() {
                    state.input_prompts.insert(id, dmrun_protocol::byond_ui::Prompt::List(choices));
                }
                let _ = out.send(prompt.to_string());
                if let Some((next, _)) = list_queue.front() {
                    if !send_native(&writer, &out, |w| w.send(100, &dmrun_protocol::byond_ui::list_query(*next))) { break; }
                }
            }
            57 if frame.body.len() == 9 => {
                let id = le_u32(&frame.body[5..]).unwrap();
                if state.lock().is_ok_and(|mut state| state.resolving_lists.remove(&id)) {
                    let mut body = vec![0];
                    body.extend(&frame.body);
                    if !send_native(&writer, &out, |w| w.send(dmrun_protocol::byond_ui::INPUT, &body)) { break; }
                }
            }
            0x00fe => {
                let slot_opt = le_u32(&frame.body);
                let mut dynamic_error: Option<anyhow::Error> = None;
                if let Some(slot) = slot_opt {
                    let queued = {
                        let mut session = state.lock().unwrap();
                        session.icons.as_mut().map(|icons| icons.prepare_dynamic_no_replay(slot))
                    };
                    match queued {
                        Some(Err(error)) => dynamic_error = Some(error),
                        Some(Ok(Some(false))) => {
                            if let Err(error) = drain_ready_recipes(&state) {
                                dynamic_error = Some(error);
                            }
                        }
                        _ => {}
                    }
                }
                let mut session = state.lock().unwrap();
                let preloaded = slot_opt.and_then(|slot| {
                    if let Some(error) = dynamic_error.take() {
                        if map_notices.insert((38, "unsupported dynamic icon")) {
                            notify(&out, &format!("cannot render preloaded native icon: {error}"));
                        }
                        return Some((slot, None));
                    }
                    let icons = session.icons.as_ref()?;
                    match icons.dynamic_status(slot) {
                        Some(_) => Some((slot, icons.local_path(slot))),
                        None => icons.browser_media_path(slot).map(|path| (slot, Some(path))),
                    }
                });
                let static_cache = session.icons.as_ref().and_then(|icons| icons.static_cache().cloned());
                let mut files = cache.files.lock().unwrap();
                if let Some((slot, path)) = preloaded {
                    files.reuse_preloaded(slot, path);
                } else if let (Some(slot), Some(sc)) = (slot_opt, static_cache.as_ref()) {
                    if !files.restore_from_static_cache(slot, sc) && session.downloading {
                        if let Some(icons) = session.icons.as_mut() {
                            icons.prioritize_slots([slot]);
                        }
                    }
                } else if let Some(slot) = slot_opt {
                    if session.downloading {
                        if let Some(icons) = session.icons.as_mut() {
                            icons.prioritize_slots([slot]);
                        }
                    }
                }
                if let Err(error) = files.handle(frame.kind, &frame.body) {
                    notify(&out, &format!("invalid native browser resource alias: {error}"));
                    break;
                }
                drop(files);
                if session.publish_completed_previews(&cache.files) {
                    out.notify_cache();
                    publish_map(&mut session, &out, &mut map_notices, &cache.files);
                }
            }
            0x009f if awaiting_files && cache.files.lock().unwrap().downloading() => {
                if trace_enabled() { eprintln!("[bridge-trace] 0x009f routed to browser_resources len={}", frame.body.len()); }
                let step = cache.files.lock().unwrap().handle(frame.kind, &frame.body);
                match step {
                    Ok(Some(ack)) => {
                        if !send_native(&writer, &out, |w| w.send(0x009f, &ack)) { break; }
                    }
                    Ok(None) => {
                        let (media, png, cacheable) = {
                            let mut files = cache.files.lock().unwrap();
                            (files.take_media(), files.take_png(), files.take_cacheable_file())
                        };
                        if let Some((kind, id, path)) = cacheable {
                            let sc = state
                                .lock()
                                .unwrap()
                                .icons
                                .as_ref()
                                .and_then(|icons| icons.static_cache().cloned());
                            if let Some(sc) = sc {
                                resources::store_live_in_cache(&sc, (kind, id), &path);
                            }
                        }
                        if let Some((id, path)) = png {
                            let mut session = state.lock().unwrap();
                            let used_by_map = session.icons.as_mut().unwrap().register_png(id, path);
                            if used_by_map {
                                session.map.resources_changed();
                            }
                            if session.publish_completed_previews(&cache.files) || used_by_map {
                                publish_map(&mut session, &out, &mut map_notices, &cache.files);
                            }
                        }
                        out.notify_cache();
                        if let Some(browser_resources::MediaDownload { kind, id, sound_ext, file }) = media {
                            let target = state.lock().unwrap().icons.as_ref().unwrap().live_target();
                            if kind == resources::SOUND {
                                let prepared = match target.prepare_live_sound(id, sound_ext, file) {
                                    Ok(prepared) => prepared,
                                    Err(error) => {
                                        notify(&out, &format!("invalid live native sound: {error}"));
                                        break;
                                    }
                                };
                                let to_store = {
                                    let mut session = state.lock().unwrap();
                                    let (path, to_store) = match session.icons.as_mut().unwrap().commit_live_sound(prepared) {
                                        Ok(res) => res,
                                        Err(error) => {
                                            notify(&out, &format!("invalid live native sound: {error}"));
                                            break;
                                        }
                                    };
                                    cache.files.lock().unwrap().publish_sound(id, path);
                                    out.notify_cache();
                                    flush_cues(&mut session, &out);
                                    to_store
                                };
                                if let Some((sc, key, full_path)) = to_store {
                                    resources::store_live_in_cache(&sc, key, &full_path);
                                }
                                continue;
                            }
                            let prepared = match target.prepare_live_icon(kind, id, file) {
                                Ok(prepared) => prepared,
                                Err(error) => {
                                    notify(&out, &format!("invalid live native icon: {error}"));
                                    break;
                                }
                            };
                            let (mut installed, to_store) = {
                                let mut session = state.lock().unwrap();
                                match session.icons.as_mut().unwrap().commit_live_icon_no_replay(prepared) {
                                    Ok(res) => res,
                                    Err(error) => {
                                        notify(&out, &format!("invalid live native icon: {error}"));
                                        break;
                                    }
                                }
                            };
                            if let Some((sc, key, full_path)) = to_store {
                                resources::store_live_in_cache(&sc, key, &full_path);
                            }
                            if let Err(error) = drain_ready_recipes(&state) {
                                notify(&out, &format!("invalid live native icon: {error}"));
                                break;
                            }
                            let mut session = state.lock().unwrap();
                            if kind == resources::DYNAMIC_ICON {
                                installed = session.icons.as_ref().unwrap().path_for_key((kind, id)).is_some();
                            }
                            if installed {
                                session.map.resources_changed();
                                if let Some(path) = session.icons.as_ref().unwrap().path_for_key((kind, id)) {
                                    cache.files.lock().unwrap().publish_preloaded(kind, id, path);
                                    out.notify_cache();
                                }
                            } else if kind == resources::DYNAMIC_ICON
                                && session.icons.as_ref().unwrap().dynamic_icon_omitted(id)
                                && map_notices.insert((38, "unsupported dynamic icon"))
                            {
                                notify(&out, "some generated icons use unsupported native operations or sources");
                            }
                            if session.publish_completed_previews(&cache.files) || installed {
                                out.notify_cache();
                                publish_map(&mut session, &out, &mut map_notices, &cache.files);
                            }
                        }
                    }
                    Err(error) => {
                        notify(&out, &format!("invalid native browser resource transfer: {error}"));
                        break;
                    }
                }
            }
            0x009f => {
                let step = {
                    let mut session = state.lock().unwrap();
                    let can_accept = session.downloading
                        || session
                            .icons
                            .as_ref()
                            .is_some_and(|icons| icons.can_accept_pump_transfer());
                    if !can_accept {
                        if trace_enabled() { eprintln!("[bridge-trace] 0x009f ignored (downloading=false, len={})", frame.body.len()); }
                        continue;
                    }
                    session.icons.as_mut().unwrap().receive_chunk(&frame.body)
                };
                match step {
                    Ok(ReceiveStep::Ack(bytes)) => {
                        if !send_native(&writer, &out, |w| w.send(0x009f, &bytes)) { break; }
                    }
                    Ok(ReceiveStep::ReadyToInstall(pending)) => {
                        // Run decompression, DMI validation, disk writes, and StaticCache
                        // hard-linking completely outside `state.lock()`.
                        let installed = match pending.execute() {
                            Ok(installed) => installed,
                            Err(error) => {
                                notify(&out, &format!("invalid native resource transfer: {error}"));
                                break;
                            }
                        };
                        let commit = {
                            let mut session = state.lock().unwrap();
                            session.icons.as_mut().unwrap().commit_install_no_replay(installed)
                        };
                        if let Err(error) = commit {
                            notify(&out, &format!("invalid native resource transfer: {error}"));
                            break;
                        }
                        if let Err(error) = drain_ready_recipes(&state) {
                            notify(&out, &format!("invalid native resource transfer: {error}"));
                            break;
                        }
                        let (next_batches, done) = {
                            let mut session = state.lock().unwrap();
                            let icons = session.icons.as_mut().unwrap();
                            let next_batches = icons.pump_declarations(Instant::now());
                            let still_pending = icons.has_pending_preload();
                            let was_downloading = session.downloading;
                            session.downloading = still_pending;
                            session.map.resources_changed();
                            publish_map(&mut session, &out, &mut map_notices, &cache.files);
                            (next_batches, was_downloading && !still_pending)
                        };
                        let pre_ready = !ready_sent.load(Ordering::Acquire);
                        let mut pump_ok = true;
                        for batch in next_batches {
                            let body = batch.wire_body(pre_ready);
                            if !send_native(&writer, &out, |w| w.send(0x003c, &body)) {
                                pump_ok = false;
                                break;
                            }
                        }
                        if !pump_ok { break; }
                        if done {
                            complete_resources_and_try_ready(&ready_gate, &writer, &ready_sent, &out);
                        }
                    }
                    Err(error) => {
                        notify(&out, &format!("invalid native resource transfer: {error}"));
                        break;
                    }
                }
            }
            0x0027 | dmrun_protocol::byond_ui::LINK | 0x00a7 | 0x00a8 | dmrun_protocol::byond_ui::WINCLONE | dmrun_protocol::byond_ui::WINSHOW | 0x0084 => {
                if let Some(message) = dmrun_protocol::byond_ui::decode_display(frame.kind, &frame.body) {
                    let _ = out.send(message.to_string());
                }
            }
            dmrun_protocol::byond_media::SOUND => {
                if let Some(pkt) = dmrun_protocol::byond_media::decode_sound(&frame.body) {
                    let mut session = state.lock().unwrap();
                    if pkt.status & SOUND_UPDATE == 0 && session.icons.as_ref().is_some_and(|icons| {
                        icons.is_sound_slot(pkt.slot) && icons.sound_path(pkt.slot).is_none()
                    }) {
                        if let Some(icons) = session.icons.as_mut() {
                            icons.prioritize_slots([pkt.slot]);
                        }
                        cache.files.lock().unwrap().queue_media(pkt.slot);
                    }
                    session.cues.push(Cue::Sound(pkt), Instant::now());
                }
            }
            dmrun_protocol::byond_media::STATPANELS => {
                let mut session = state.lock().unwrap();
                let NativeState { map, stat_panels, .. } = &mut *session;
                if let Some(msg) = stat_panels.apply(&frame.body, |app_id| map.app_name(app_id)) {
                    let _ = out.send(msg.to_string());
                }
            }
            dmrun_protocol::byond_media::FLICK => {
                if let Some(target) = dmrun_protocol::byond_media::decode_flick(&frame.body) {
                    let (kind, reference) = flick_entity(&target);
                    let mut session = state.lock().unwrap();
                    if let Some(browser_id) = session.map.entity_browser_id(kind, reference) {
                        session.cues.push(Cue::Flick { target, browser_id }, Instant::now());
                        publish_map(&mut session, &out, &mut map_notices, &cache.files);
                    }
                }
            }
            other => {
                if trace_enabled() && !is_view_frame(other) && trace_unhandled.insert(other) {
                    eprintln!("[bridge-trace] unhandled frame kind={other:#06x} ({other}) body_len={}", frame.body.len());
                }
            }
        }
        flush_cues(&mut state.lock().unwrap(), &out);
    }

    if let Ok(mut session) = state.lock() {
        session.clear_pending_queries();
    }
    if let Ok(writer) = writer.lock() {
        writer.shutdown();
    }
    end
}

fn bump_ping_count(ping_count: &mut u16, ping_outstanding: &mut bool, writer: &Arc<Mutex<NativeWriter>>) {
    // Keepalive cadence: with no ping outstanding, an empty 0x0016 every 1000 frames.
    if !*ping_outstanding && *ping_count + 1 == 1000 {
        *ping_count = 0;
        *ping_outstanding = true;
        if let Ok(mut writer) = writer.lock() {
            let _ = writer.send(0x0016, &[]);
        }
    } else {
        *ping_count = ping_count.wrapping_add(1);
    }
}

fn drain_ready_recipes(state: &Arc<Mutex<NativeState>>) -> anyhow::Result<()> {
    let mut first_error = None;
    loop {
        let (jobs, take_err) = {
            let mut session = state.lock().unwrap();
            let Some(icons) = session.icons.as_mut() else {
                break;
            };
            icons.take_ready_recipe_jobs()
        };
        if let Some(error) = take_err {
            first_error.get_or_insert(error);
        }
        if jobs.is_empty() {
            break;
        }
        let completed: Vec<_> = jobs.into_iter().map(|job| job.execute()).collect();
        let commit_res = {
            let mut session = state.lock().unwrap();
            session
                .icons
                .as_mut()
                .map(|icons| icons.commit_ready_recipes(completed))
        };
        if let Some(Err(error)) = commit_res {
            first_error.get_or_insert(error);
        }
    }
    first_error.map_or(Ok(()), Err)
}

fn begin_preload(state: &Arc<Mutex<NativeState>>, writer: &Arc<Mutex<NativeWriter>>, ready: &Arc<AtomicBool>, ready_gate: &Arc<Mutex<ReadyGate>>, out: &BridgeOut, files: &SharedBrowserResources, preload: &PreloadContext) -> bool {
    if preload.closing.load(Ordering::Acquire) { return true; }
    let (url, demand_load, plan) = {
        let mut state = state.lock().unwrap();
        if state.init_complete { return true; }
        state.init_complete = true;
        let url = preload.explicit_url.clone().or_else(|| state.preload_url.clone());
        state.demand_load |= url.is_some();
        state.preload_url = url.clone();
        let demand_load = state.demand_load;
        let plan = state.icons.as_mut().unwrap().plan_request();
        (url, demand_load, plan)
    };
    let plan = match plan {
        Ok(plan) => plan,
        Err(error) => {
            notify(out, &format!("cannot request native resources: {error}"));
            return false;
        }
    };
    // Restore static cache files via hard-link / copy completely outside `state.lock()`.
    let outcome = match plan.execute() {
        Ok(outcome) => outcome,
        Err(error) => {
            notify(out, &format!("cannot request native resources: {error}"));
            return false;
        }
    };
    let batches = {
        let mut state = state.lock().unwrap();
        let batches = state
            .icons
            .as_mut()
            .unwrap()
            .commit_batched_request_no_replay(outcome, demand_load);
        state.downloading = state.icons.as_ref().is_some_and(|i| i.has_pending_preload());
        batches
    };
    if let Err(error) = drain_ready_recipes(state) {
        notify(out, &format!("cannot request native resources: {error}"));
        return false;
    }
    {
        let mut state = state.lock().unwrap();
        state.publish_completed_previews(files);
    }
    if !batches.is_empty() {
        for batch in batches {
            let slots = batch.wire_body(true);
            if trace_enabled() {
                eprintln!(
                    "[bridge-trace] begin_preload: requesting batch #{} ({} slots, urgent={}) via 0x003c",
                    batch.seq,
                    batch.slots.len(),
                    batch.urgent
                );
            }
            if !send_native(writer, out, |w| w.send(0x003c, &slots)) {
                return false;
            }
        }
        true
    } else {
        if trace_enabled() { eprintln!("[bridge-trace] begin_preload: no preload slots, signaling ReadyGate"); }
        if let Some(url) = url { start_http_preload(url, state, writer, ready, out, files, preload); }
        complete_resources_and_try_ready(ready_gate, writer, ready, out);
        true
    }
}

fn start_http_preload(url: url::Url, state: &Arc<Mutex<NativeState>>, writer: &Arc<Mutex<NativeWriter>>, ready: &Arc<AtomicBool>, out: &BridgeOut, files: &SharedBrowserResources, preload: &PreloadContext) {
    let Some(peer) = preload.peer else { return; };
    let (root, wanted, static_cache) = {
        let mut state = state.lock().unwrap();
        let expected_slots = state.expected_slots;
        let plan = state.icons.as_ref().unwrap().http_plan(expected_slots, &url);
        state.http_pending = !plan.1.is_empty();
        plan
    };
    if wanted.is_empty() { return; }
    let (state, writer, ready, out, files, preload) = (state.clone(), writer.clone(), ready.clone(), out.clone(), files.clone(), preload.clone());
    thread::spawn(move || {
        let result = (|| {
            if trace_enabled() { eprintln!("[bridge-trace] HTTP preload from {}", url.origin().ascii_serialization()); }
            let (package, bytes, reused) = preload.packages.get(&url, peer, preload.explicit_url.is_some(), preload.use_env_proxy, &preload.closing)?;
            let imported = http_preload::Imported::read(package, bytes, &root, &wanted, &preload.closing)?;
            if trace_enabled() {
                eprintln!("[bridge-trace] HTTP preload: {bytes} archive bytes (reused={reused}), {} installed, {} unavailable in archive", imported.paths.len(), wanted.len() - imported.paths.len());
            }
            if let Some(cache) = static_cache {
                let mut stored = 0usize;
                for (&key, name) in &imported.paths {
                    if preload.closing.load(Ordering::Acquire) { break; }
                    if cache.store_verified(key, &imported.dir.path().join(name)).unwrap_or(false) {
                        stored += 1;
                    }
                }
                if stored > 0 {
                    let _ = cache.flush_index();
                }
                cache.record_imported_http_preload(url.as_str());
                let _ = cache.prune();
            }
            Ok::<_, anyhow::Error>(imported)
        })();
        if preload.closing.load(Ordering::Acquire) { return; }
        let installed_ok = {
            let mut session = state.lock().unwrap();
            if session.preload_url.as_ref() != Some(&url) { return; }
            session.http_pending = false;
            match result {
                Ok(imported) => {
                    let keys: Vec<_> = imported.paths.keys().copied().collect();
                    let icons = session.icons.as_mut().unwrap();
                    if let Err(error) = icons.install_http_no_replay(imported) {
                        notify(&out, &format!("cannot install HTTP preload resources: {error}"));
                    }
                    let mut files = files.lock().unwrap();
                    for key @ (kind, id) in keys {
                        if let Some(path) = icons.path_for_key(key) {
                            files.publish_preloaded(kind, id, path);
                        }
                    }
                    drop(files);
                    out.notify_cache();
                    session.map.resources_changed();
                    true
                }
                Err(error) => {
                    notify(&out, &format!("HTTP resource preload failed, fetching needed game assets via BYOND: {error}"));
                    false
                }
            }
        };
        if installed_ok {
            if let Err(error) = drain_ready_recipes(&state) {
                notify(&out, &format!("cannot replay dynamic icons after HTTP preload: {error}"));
            }
        }
        let mut session = state.lock().unwrap();
        publish_map(&mut session, &out, &mut Default::default(), &files);
        flush_cues(&mut session, &out);
        drop(session);
        if ready.load(Ordering::Acquire) {
            let request = files.lock().unwrap().next_request_with_media(true);
            if let Some(slot) = request {
                let _ = request_asset(&writer, &out, slot);
            }
        }
    });
}

fn request_asset(writer: &Arc<Mutex<NativeWriter>>, out: &BridgeOut, slot: [u8; 4]) -> bool {
    if trace_enabled() {
        eprintln!("[bridge-trace] requesting BYOND resource slot {} on demand", u32::from_le_bytes(slot));
    }
    send_native(writer, out, |writer| writer.send(0x003c, &slot))
}

fn send_ready(writer: &Arc<Mutex<NativeWriter>>, sent: &AtomicBool) {
    if let Ok(mut writer) = writer.lock() {
        if sent.load(Ordering::Acquire) {
            return;
        }
        if trace_enabled() { eprintln!("[bridge-trace] send_ready: sending 0x0069 + 0x00b7 + 0x000b"); }
        // Advertise icon and audio support before stock DreamDaemon starts
        // delivering game traffic. It gates individual resource transfers and
        // sound cues on these client capability bits.
        let _ = writer.send(0x0069, &[0x0e]);
        let _ = writer.send(0x00b7, &[]);
        // Stock 516 follows READY with a u4 list containing mode 3 before
        // tile-mode/refresh messages; preserve that observed ordering.
        let _ = writer.send(0x000b, &3u32.to_le_bytes());
        sent.store(true, Ordering::Release);
    }
}

fn merge_view_deltas(mut first: Value, second: Value) -> Value {
    let mut atoms = BTreeMap::<u64, Value>::new();
    if let Some(arr) = first["atoms"].as_array_mut() {
        for row in arr.drain(..) {
            if let Some(id) = row.get(0).and_then(Value::as_u64) {
                atoms.insert(id, row);
            }
        }
    }
    if let Some(arr) = second["atoms"].as_array() {
        for row in arr {
            if let Some(id) = row.get(0).and_then(Value::as_u64) {
                atoms.insert(id, row.clone());
            }
        }
    }
    let mut screen = BTreeMap::<u64, Value>::new();
    if let Some(arr) = first["screen"].as_array_mut() {
        for row in arr.drain(..) {
            if let Some(id) = row.get(0).and_then(Value::as_u64) {
                screen.insert(id, row);
            }
        }
    }
    if let Some(arr) = second["screen"].as_array() {
        for row in arr {
            if let Some(id) = row.get(0).and_then(Value::as_u64) {
                screen.insert(id, row.clone());
            }
        }
    }
    let mut out = second;
    if let Some(order) = out["atom_order"].as_array() {
        let keep: std::collections::HashSet<u64> =
            order.iter().filter_map(Value::as_u64).collect();
        atoms.retain(|id, _| keep.contains(id));
    }
    out["atoms"] = Value::Array(atoms.into_values().collect());
    let merged_screen: Vec<Value> = if let Some(order) = out["screen_order"].as_array() {
        order
            .iter()
            .filter_map(Value::as_u64)
            .filter_map(|id| screen.remove(&id))
            .collect()
    } else {
        screen.into_values().collect()
    };
    out["screen"] = Value::Array(merged_screen);
    out
}

fn drain_and_republish(
    state: &Arc<Mutex<NativeState>>,
    out: &BridgeOut,
    notices: &mut std::collections::HashSet<(u16, &'static str)>,
    files: &Mutex<BrowserResources>,
) {
    if let Err(error) = drain_ready_recipes(state) {
        if notices.insert((38, "unsupported sprite image")) {
            notify(out, &format!("cannot render native sprite: {error}"));
        }
    }
    let mut session = state.lock().unwrap();
    if session.publish_completed_previews(files) {
        session.map.resources_changed();
        let _ = publish_map_inner(&mut session, out, notices, files, false);
        flush_cues(&mut session, out);
    }
}

fn publish_map(
    session: &mut NativeState,
    out: &BridgeOut,
    notices: &mut std::collections::HashSet<(u16, &'static str)>,
    files: &Mutex<BrowserResources>,
) {
    let _ = publish_map_inner(session, out, notices, files, true);
}

fn publish_map_inner(
    session: &mut NativeState,
    out: &BridgeOut,
    notices: &mut std::collections::HashSet<(u16, &'static str)>,
    files: &Mutex<BrowserResources>,
    sync_replay: bool,
) -> bool {
    if out.take_needs_full_resync() {
        session.pending_full_resync = true;
    }
    let need_full = session.pending_full_resync;
    let allow_deltas = session.allow_deltas && !need_full;

    session.publish_completed_previews(files);
    let icons = session.icons.as_ref();
    let entered = session.self_ref.is_some();
    let mut missing_icons = Vec::new();
    let mut missing = None;
    let mut msg = session.map.publish(allow_deltas, |slot| {
        if matches!(slot, 0xffff | u32::MAX) { return None; }
        let path = icons.and_then(|r| r.icon_path(slot));
        if entered && path.is_none() && icons.is_some_and(|r| r.is_icon_slot(slot)) {
            missing_icons.push(slot);
        }
        if path.is_none() && !icons.is_some_and(|r| r.is_icon_slot(slot)) {
            missing.get_or_insert(slot);
        }
        path
    });
    if entered && !session.downloading {
        missing_icons.extend(session.cues.0.iter().filter_map(|(_, cue)| {
            let slot = cue.slot();
            (matches!(cue, Cue::Flick { .. })
                && icons.is_some_and(|r| r.is_icon_slot(slot) && r.icon_path(slot).is_none())).then_some(slot)
        }));
    }
    if entered && !session.downloading {
        if let Some(icons) = icons { missing_icons.extend(icons.recipe_source_slots()); }
    }
    let mut has_ready_recipes = false;
    if !missing_icons.is_empty() {
        missing_icons.sort_unstable();
        missing_icons.dedup();
        let mut files = files.lock().unwrap();
        let icons = session.icons.as_mut().unwrap();
        icons.prioritize_slots(missing_icons.iter().copied());
        let mut rendered = false;
        for slot in missing_icons {
            if let Some((id, path)) = files.png_path(slot) {
                if sync_replay {
                    icons.register_png(id, path);
                } else {
                    icons.register_png_no_replay(id, path);
                }
            }
            let prep = if sync_replay {
                icons.prepare_sprite(slot)
            } else {
                icons.prepare_sprite_no_replay(slot)
            };
            match prep {
                Ok(None) => files.queue_media(slot),
                Ok(Some(installed)) => rendered |= installed,
                Err(error) => {
                    if notices.insert((38, "unsupported sprite image")) {
                        notify(out, &format!("cannot render native sprite: {error}"));
                    }
                }
            }
        }
        has_ready_recipes = !sync_replay && icons.has_ready_recipes();
        let ids = icons.take_completed_previews();
        rendered |= !ids.is_empty();
        files.publish_previews(ids, icons);
        if rendered {
            session.map.resources_changed();
            // Fold sprite completion into a single outbound frame instead of
            // sending a broken intermediate view followed by a second view.
            let first = msg.take();
            let first_is_full = first.as_ref().is_some_and(|m| m["t"] == "view");
            let second = session
                .map
                .publish(allow_deltas && !first_is_full, |slot| icons.icon_path(slot));
            msg = match (first, second) {
                (Some(first), Some(second)) if first["t"] == "view_delta" && second["t"] == "view_delta" => {
                    Some(merge_view_deltas(first, second))
                }
                (_, Some(second)) => Some(second),
                (Some(first), None) => Some(first),
                (None, None) => None,
            };
        }
    }
    if let Some(slot) = missing.filter(|_| notices.insert((38, "missing icon"))) {
        if trace_enabled() { eprintln!("[bridge-trace] missing visible DMI slot {slot:#x}"); }
        notify(out, "a visible appearance references a DMI that is not installed");
    }
    let caps = ViewWireCaps::of(out);
    if let Some(mut msg) = msg {
        let is_full = msg["t"] == "view";
        let poses = if !is_full && caps.pose_deltas {
            collect_pose_deltas(session.last_view.as_ref(), &msg)
        } else {
            Vec::new()
        };
        session.record_view(&msg);
        if is_full {
            session.pending_full_resync = false;
        }
        session.view_compressor.compress(&mut msg, poses, caps);
        let _ = out.send(msg.to_string());
    } else if need_full {
        if let Some(mut full) = session.last_view.as_ref().map(CachedView::to_full_view) {
            session.pending_full_resync = false;
            session.view_compressor.compress(&mut full, Vec::new(), caps);
            let _ = out.send(full.to_string());
        }
    }
    has_ready_recipes
}

fn is_deferred_ui_frame(kind: u16) -> bool {
    matches!(
        kind,
        dmrun_protocol::byond_ui::MSG
            | dmrun_protocol::byond_ui::INPUT
            | dmrun_protocol::byond_ui::LINK
            | dmrun_protocol::byond_ui::BROWSE
            | dmrun_protocol::byond_ui::ALERT
            | dmrun_protocol::byond_ui::OUTPUT
            | dmrun_protocol::byond_ui::WINSET
            | dmrun_protocol::byond_ui::WINGET
            | 0x00af
            | dmrun_protocol::byond_ui::WINCLONE
            | dmrun_protocol::byond_ui::WINSHOW
            | dmrun_protocol::byond_ui::MEASURE_TEXT
    )
}

fn visible_verb_list(verbs: &BTreeMap<u32, VerbInfo>) -> Vec<&str> {
    verbs
        .values()
        .filter(|v| v.flags & (0x01 | 0x80) == 0)
        .map(|v| v.name.as_str())
        .collect()
}

fn input_prompt_is_cancelable(body: &[u8]) -> bool {
    let mut pos = 0;
    for _ in 0..3 {
        if read_cstring(body, &mut pos).is_none() {
            return false;
        }
    }
    body.get(pos..).and_then(le_u32).is_some_and(|mask| mask & 0x80 != 0)
}

fn encode_prompt_cancel(id: u32) -> (u16, Vec<u8>) {
    let mut body = Vec::with_capacity(10);
    body.extend_from_slice(&[0, 0, 0xff, 0xff, 0, 0]);
    body.extend_from_slice(&id.to_le_bytes());
    (dmrun_protocol::byond_ui::INPUT, body)
}

fn is_partial_tick_view_frame(kind: u16, body: &[u8]) -> bool {
    match kind {
        // Appearance definitions, grid/scroll/area/turf-patch updates, viewport resize,
        // screen membership edits, and private image updates precede the completing
        // movable/camera update within the same tick.
        0x0026 | 0x0020 | 0x0061 | 0x0014 | 0x00f1 | 0x003e | 0x0076
        | 0x0033 | 0x0034 | 0x0035 => true,
        // Type 8 (`T_OBJ_POSITION`) precedes `0x0007` (`T_MOB_POSITION`) when mobs or the
        // camera also update, and precedes continuation `0x0008` chunks when `more == 1`.
        0x0008 => true,
        // Type 7 (`T_MOB_POSITION`) terminates a tick when its trailing `more` byte is 0,
        // so only wait when `more == 1` indicates another `0x0007` chunk follows.
        0x0007 => body.last() == Some(&1),
        _ => false,
    }
}

fn is_view_frame(kind: u16) -> bool {
    matches!(
        kind,
        0x0007
            | 0x0008
            | 0x0009
            | 0x000a
            | 0x0012
            | 0x0014
            | 0x0020
            | 0x0024
            | 0x0026
            | 0x0032
            | 0x0033
            | 0x0034
            | 0x0035
            | 0x0038
            | 0x003e
            | 0x0042
            | 0x0061
            | 0x0076
            | 0x00c7
            | 0x00d8
            | 0x00f0
            | 0x00f1
    )
}

fn parse_winget_query(body: &[u8]) -> Option<(u32, WingetQuery)> {
    let mut pos = 0;
    let control = String::from_utf8_lossy(&read_cstring(body, &mut pos)?).into_owned();
    let props = String::from_utf8_lossy(&read_cstring(body, &mut pos)?).into_owned();
    let request = le_u32(body.get(pos..)?)?;
    let controls = control.split(';').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect::<Vec<_>>();
    let controls = if controls.is_empty() { vec![String::new()] } else { controls };
    let props = if props.is_empty() && body.get(pos + 4) == Some(&1) {
        // Stock uses an empty property and a trailing 1 for winexists().
        vec!["type".to_owned()]
    } else {
        props.split([';', ',']).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()
    };
    Some((request, WingetQuery { controls, props, created: Instant::now() }))
}

fn encode_winget_reply(id: u32, query: &WingetQuery, values: &serde_json::Map<String, Value>) -> Vec<u8> {
    let get = |control: &str, prop: &str| values.get(&format!("{control}.{prop}")).and_then(Value::as_str).unwrap_or("");
    let text = if query.controls.len() == 1 && query.props.len() == 1 {
        get(&query.controls[0], &query.props[0]).to_string()
    } else if query.controls.len() == 1 {
        query.props.iter().map(|prop| format!("{prop}={}", get(&query.controls[0], prop))).collect::<Vec<_>>().join(";")
    } else {
        query.controls.iter().flat_map(|control| query.props.iter().map(move |prop| (control, prop)))
            .map(|(control, prop)| format!("{control}.{prop}={}", get(control, prop))).collect::<Vec<_>>().join(";")
    };
    let mut out = Vec::with_capacity(text.len() + 5);
    out.extend(text.as_bytes().iter().copied().filter(|&b| b != 0));
    out.push(0);
    out.extend_from_slice(&id.to_le_bytes());
    out
}

fn handle_browser_message(
    raw: &str,
    writer: &Arc<Mutex<NativeWriter>>,
    state: &Arc<Mutex<NativeState>>,
    ready_sent: &Arc<AtomicBool>,
    ready_gate: &Arc<Mutex<ReadyGate>>,
    out: &BridgeOut,
) -> bool {
    let message: Value = match serde_json::from_str(raw) {
        Ok(message) => message,
        Err(_) => return true,
    };
    if message["type"].as_str() == Some("byond_ad_done")
        || message["t"].as_str() == Some("byond_ad_done")
    {
        on_client_ad_done_and_try_ready(ready_gate, writer, ready_sent, out);
        return true;
    }
    match message["t"].as_str() {
        Some("ping") => {
            let mut pong = json!({"t": "pong"});
            if let Some(id) = message.get("id") {
                if !id.is_null() {
                    pong["id"] = id.clone();
                }
            }
            if let Some(ts) = message.get("ts") {
                if !ts.is_null() {
                    pong["ts"] = ts.clone();
                }
            }
            let _ = out.send(pong.to_string());
            true
        }
        Some(kind @ ("click" | "dblclick" | "mouse_down" | "mouse_up" | "mouse_drag"
            | "mouse_drop" | "mouse_entered" | "mouse_exited" | "mouse_move" | "mouse_wheel"
            | "mousedown" | "mouseup" | "drag" | "drop" | "hover" | "exit")) => {
            let body = state.lock().ok().and_then(|mut session| session.mouse(kind, &message));
            body.is_none_or(|body| {
                send_native(writer, out, |w| w.send(dmrun_protocol::byond_client::CLIENT_CMD, &body))
            })
        }
        Some("statpanel" | "stat_tab") => {
            let body = message["name"].as_str()
                .and_then(|name| state.lock().ok()?.stat_panels.select_tab(name));
            body.is_none_or(|body| {
                send_native(writer, out, |w| w.send(dmrun_protocol::byond_media::STAT_TAB, &body))
            })
        }
        Some("stat_click") => {
            let body = message["id"].as_u64().and_then(|id| state.lock().ok()?.stat_click(id));
            body.is_none_or(|body| {
                send_native(writer, out, |w| w.send(dmrun_protocol::byond_client::CLIENT_CMD, &body))
            })
        }
        Some("topic") => {
            let Some(href) = message["href"].as_str() else {
                return true;
            };
            send_native(writer, out, |writer| writer.send_topic(href))
        }
        Some("prompt_reply") => {
            let Some(id) = message["id"].as_u64().and_then(|id| u32::try_from(id).ok()) else { return true };
            let reply = match message.get("value") {
                Some(Value::Null) => state.lock().ok().and_then(|mut state| {
                    let prompt = state.input_prompts.get(&id)?;
                    if matches!(prompt, dmrun_protocol::byond_ui::Prompt::Buttons(_)) {
                        return None;
                    }
                    state.input_prompts.remove(&id);
                    Some(encode_prompt_cancel(id))
                }),
                Some(Value::String(value)) => state.lock().ok().and_then(|mut state| {
                    let reply = state.input_prompts.get(&id)?.reply(id, value)?;
                    if reply.0 == 99 {
                        if state.resolving_lists.len() >= 64 { return None; }
                        state.resolving_lists.insert(id);
                    }
                    state.input_prompts.remove(&id);
                    Some(reply)
                }),
                _ => None,
            };
            if let Some((kind, body)) = reply {
                return send_native(writer, out, |writer| writer.send(kind, &body));
            }
            true
        }
        Some("winget_reply") => {
            let Some(id) = message["id"].as_u64().and_then(|id| u32::try_from(id).ok()) else { return true };
            let Some(values) = message["values"].as_object() else { return true };
            if let Some(body) = values.get("size").and_then(Value::as_str)
                .and_then(|size| dmrun_protocol::byond_ui::encode_measure_text_reply(id, size))
            {
                if state.lock().unwrap().measure_queries.remove(&id).is_some() {
                    return send_native(writer, out, |writer| writer.send(dmrun_protocol::byond_ui::MEASURE_TEXT, &body));
                }
            }
            let query = state.lock().ok().and_then(|mut state| {
                state.prune_winget_queries(Instant::now());
                state.winget_queries.remove(&id)
            });
            if let Some(query) = query {
                let body = encode_winget_reply(id, &query, values);
                return send_native(writer, out, |writer| writer.send(0x00a9, &body));
            }
            true
        }
        Some("move") => {
            let Some(dir @ (1 | 2 | 4 | 5 | 6 | 8 | 9 | 10)) = message["dir"].as_u64() else {
                return true;
            };
            send_native(writer, out, |writer| writer.send_move(dir as u8))
        }
        Some("command") => {
            let line: String = message["text"]
                .as_str()
                .unwrap_or("")
                .chars()
                .take(512)
                .collect();
            let line = line.trim();
            if line.is_empty() {
                return true;
            }
            let resolved = match state.lock() {
                Ok(state) => resolve_command_line(&*state, line),
                Err(_) => return false,
            };
            match resolved {
                Ok(body) => send_native(writer, out, |writer| writer.send(0x0002, &body)),
                Err(_) => {
                    let raw = format!("{line}\r\n");
                    send_native(writer, out, |writer| writer.send(58, raw.as_bytes()))
                }
            }
        }
        Some("cmd") => {
            let name = message["verb"].as_str().unwrap_or("");
            let arg: String = message["arg"]
                .as_str()
                .unwrap_or("")
                .chars()
                .take(512)
                .collect();
            if name.is_empty() {
                return true;
            }
            dispatch_verb(name, &arg, writer, state, out)
        }
        _ => true,
    }
}

fn dispatch_verb(
    name: &str,
    argument: &str,
    writer: &Arc<Mutex<NativeWriter>>,
    state: &Arc<Mutex<NativeState>>,
    out: &BridgeOut,
) -> bool {
    let resolved = match state.lock() {
        Ok(state) => resolve_verb(&*state, name, argument),
        Err(_) => return false,
    };
    match resolved {
        Ok(body) => send_native(writer, out, |writer| writer.send(0x0002, &body)),
        Err(reason) => {
            notify(out, &reason);
            true
        }
    }
}

fn split_command_args(argument: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut rest = argument.trim();
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('"') {
            let end = r.find('"').unwrap_or(r.len());
            words.push(r[..end].to_string());
            rest = r.get(end + 1..).unwrap_or("").trim_start();
        } else if let Some(r) = rest.strip_prefix('\'') {
            let end = r.find('\'').unwrap_or(r.len());
            words.push(r[..end].to_string());
            rest = r.get(end + 1..).unwrap_or("").trim_start();
        } else {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            words.push(rest[..end].to_string());
            rest = rest[end..].trim_start();
        }
    }
    words
}

/// Match a verb name prefix against a typed command line, treating spaces and
/// dashes equivalently and ignoring ASCII case. Returns the trimmed remaining
/// argument slice when the prefix ends at the end of `line` or whitespace.
fn match_verb_prefix<'a>(verb_name: &str, line: &'a str) -> Option<&'a str> {
    let mut v_chars = verb_name.chars();
    let mut l_iter = line.char_indices();
    let norm = |c: char| if c == '-' { ' ' } else { c.to_ascii_lowercase() };
    loop {
        match v_chars.next() {
            None => {
                return match l_iter.next() {
                    None => Some(""),
                    Some((idx, c)) if c.is_whitespace() => Some(line[idx..].trim_start()),
                    Some(_) => None,
                };
            }
            Some(vc) => {
                let (_, lc) = l_iter.next()?;
                if norm(vc) != norm(lc) {
                    return None;
                }
            }
        }
    }
}

/// Resolve a full typed command line (supporting multi-word verb names such as
/// `"Ping Me"` or `"Mob Action hello 42"` as well as dash-separated forms).
fn resolve_command_line(state: &NativeState, line: &str) -> Result<Vec<u8>, String> {
    let best = state
        .verbs
        .values()
        .filter_map(|verb| match_verb_prefix(&verb.name, line).map(|rest| (verb, rest)))
        .max_by_key(|(verb, _)| verb.name.len());
    if let Some((verb, rest)) = best {
        return encode_resolved_verb(state, verb, rest);
    }
    let (name, rest) = line.split_once(' ').unwrap_or((line, ""));
    resolve_verb(state, name, rest.trim())
}

/// Resolve a typed command against the advertised verb table.
///
/// Supports 0..=16 scalar arguments (including fewer/optional args when the
/// user omits trailing arguments or clicks a verb in the panel), and sources
/// whose reference the bridge knows: the client (ref 0) and the player's own
/// mob (from 0x0071).
fn resolve_verb(state: &NativeState, name: &str, argument: &str) -> Result<Vec<u8>, String> {
    let verb = state
        .verbs
        .values()
        .find(|verb| dmrun_protocol::byond_ui::name_like(&verb.name, name) == Some(true))
        .ok_or_else(|| format!("Invalid verb \"{name}\"."))?;
    encode_resolved_verb(state, verb, argument)
}

fn encode_resolved_verb(
    state: &NativeState,
    verb: &VerbInfo,
    argument: &str,
) -> Result<Vec<u8>, String> {
    let source_kind = if verb.src_kind == 0 && state.map.is_client_verb(verb.id) {
        0x08
    } else {
        verb.src_kind
    };
    let source_ref = match source_kind {
        0x00 | 0x02 => state.self_ref.ok_or_else(|| {
            "the server has not sent the player mob reference (0x0071) yet"
                .to_string()
        })?,
        0x08 => 0,
        kind => {
            return Err(format!(
                "verb \"{}\" runs on source kind 0x{kind:02x}, \
                 which the bridge cannot address without native world state",
                verb.name
            ))
        }
    };

    let args = match verb.args.len() {
        0 => Vec::new(),
        1 => {
            if argument.trim().is_empty() {
                Vec::new()
            } else {
                vec![argument_for(verb.args[0].type_mask, argument)?]
            }
        }
        count if count <= 16 => {
            let words = split_command_args(argument);
            if words.len() > count {
                return Err(format!(
                    "verb \"{}\" expects at most {count} arguments, got {}",
                    verb.name, words.len()
                ));
            }
            verb.args
                .iter()
                .zip(words.iter())
                .map(|(spec, word)| argument_for(spec.type_mask, word))
                .collect::<Result<Vec<_>, _>>()?
        }
        count => {
            return Err(format!(
                "verb \"{}\" takes {count} arguments (maximum 16 supported)",
                verb.name
            ))
        }
    };
    let wire_src_kind = if source_kind == 0 { 0x02 } else { source_kind };
    Ok(encode_verb(verb.id, wire_src_kind, source_ref, &args, state.wide_verbs))
}

fn argument_for(type_mask: u32, text: &str) -> Result<VerbArg, String> {
    let accepts_text = type_mask & 0x04 != 0;
    let accepts_number = type_mask & 0x08 != 0;
    let accepts_anything = type_mask & 0x1000 != 0;
    if accepts_number && !accepts_text && !accepts_anything {
        text.trim()
            .parse::<f32>()
            .map(VerbArg::Number)
            .map_err(|_| format!("expected a number, got \"{text}\""))
    } else {
        Ok(VerbArg::Text(text_argument(text)))
    }
}

/// The bridge does not implement DreamSeeker's full tokenizer. It does strip
/// one enclosing quote pair, so the common `say "text"` and `'text'` forms
/// reach the server as the typed text rather than as quoted text.
fn text_argument(text: &str) -> String {
    let text = text.trim();
    let bytes = text.as_bytes();
    if bytes.len() >= 2 {
        let first = bytes[0];
        if (first == b'"' || first == b'\'') && bytes[bytes.len() - 1] == first {
            return text[1..text.len() - 1].to_string();
        }
    }
    text.to_string()
}

fn send_native<F>(writer: &Arc<Mutex<NativeWriter>>, out: &BridgeOut, send: F) -> bool
where
    F: FnOnce(&mut NativeWriter) -> io::Result<()>,
{
    match writer.lock() {
        Ok(mut writer) => match send(&mut *writer) {
            Ok(()) => true,
            Err(error) => {
                notify(out, &format!("writing to the native upstream failed: {error}"));
                false
            }
        },
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dmrun_protocol::byond_client::VerbArgSpec;
    use std::sync::mpsc::channel;

    #[test]
    fn blank_ddmi_uses_the_upstream_world_icon_size() -> anyhow::Result<()> {
        use std::io::Write;

        let temp = tempfile::tempdir()?;
        for (width, height) in [(16u16, 16u16), (64, 64), (16, 64)] {
            let mut state = NativeState {
                icons: Some(ResourceSession::new(temp.path(), &format!("{width}-{height}"))?),
                ..NativeState::default()
            };
            let frame = [width, height, 0].into_iter().flat_map(u16::to_le_bytes).collect::<Vec<_>>();
            state.set_icon_size(&frame);
            let icons = state.icons.as_mut().unwrap();
            let mut file = tempfile::NamedTempFile::new()?;
            // The stock blank recipe contains no dimensions.
            file.write_all(b"DDMI\x06\0\0\0\x01\xff\xff\0\0\x01")?;
            assert!(icons.install_live_icon(resources::DYNAMIC_ICON, 1, file)?);
            let (bitmap, metadata) = dmrun_dmi::dmi::Metadata::from_file(&icons.rendered_preview(1).unwrap())?;
            assert_eq!((metadata.width, metadata.height), (u32::from(width), u32::from(height)));
            assert_eq!((bitmap.width, bitmap.height), (usize::from(width), usize::from(height)));
            assert!(metadata.states.is_empty());
            assert!(bitmap.buffer.iter().all(|p| p.a == 0));
        }
        Ok(())
    }

    #[test]
    fn browser_mouse_lifecycle_uses_the_original_press_target() {
        let mut state = NativeState {
            map: view::tests::hello(),
            map_control: Some("screen.map".into()),
            ..NativeState::default()
        };
        let view = state.map.publish(false, |_| Some("probe.dmi")).unwrap();
        let id = view["atoms"].as_array().unwrap().iter().find(|row| row[5]["s"] == "ripleytoy")
            .unwrap()[0].as_u64().unwrap();
        let over_id = view["atoms"].as_array().unwrap().iter().find(|row| row[5]["s"] == "nuketoy")
            .unwrap()[0].as_u64().unwrap();
        let press = json!({"id":id, "button":"left"});
        let over = json!({"id":over_id, "button":"left", "ix":17, "iy":16, "sl":"4:17,6:16"});
        assert!(state.mouse("mouse_drag", &over).is_none());
        assert_eq!(state.mouse("mouse_down", &press).unwrap()[0], 6);
        let drag = state.mouse("mouse_drag", &over).unwrap();
        assert_eq!(drag[..4], [7, 0, 0x93, 0]);
        assert_eq!(drag[10..22], [0, 1, 2, 0, 0, 0, 0, 1, 0, 0, 0, 0]);
        assert!(state.mouse("mouse_drag", &json!({"id":123})).is_none());
        let drop = state.mouse("mouse_drop", &json!({"id":0, "button":"left"})).unwrap();
        assert_eq!(drop[..4], [7, 0, 0x92, 0]);
        assert_eq!(drop[16..22], [0, 0, 255, 255, 0, 0]);
        assert_eq!(state.mouse("mouse_up", &json!({"id":0})).unwrap()[0], 5);
        assert!(state.mouse("mouse_drag", &over).is_none());

        assert_eq!(state.mouse("click", &json!({"id":id, "double":true})).unwrap()[0], 4);
        assert_eq!(state.mouse("mouse_entered", &press).unwrap()[4], 1);
        assert!(state.mouse("mouse_exited", &over).is_none());
        assert_eq!(state.mouse("mouse_exited", &press).unwrap()[4], 0);
        assert!(state.mouse("mouse_exited", &press).is_none());
    }

    #[test]
    fn stat_panel_clicks_use_the_skin_control_and_advertised_rows() {
        let skin = dmrun_protocol::skin::parse(r#"window "menu"
    elem "status"
        type = INFO
        is-default = true"#).unwrap();
        let mut state = NativeState {
            stat_control: stat_control(&skin),
            ..NativeState::default()
        };
        let row = dmrun_protocol::byond_media::StatRow {
            label: "Item:".into(),
            value: dmrun_protocol::byond_media::StatValue::Atom { kind: 2, id: 17, serial: 2, app_id: 6 },
            index: 0,
        };
        let frame = dmrun_protocol::byond_media::encode_statpanels(&["Gear".into()], 0, &[row]);
        let msg = state.stat_panels.apply(&frame, |_| Some("tool".into())).unwrap();
        assert_eq!(msg["panels"][0]["lines"][0], json!(["Item:", "tool", 1]));
        assert_eq!(state.stat_click(1).unwrap(), b"\x03\0\xff\xff\x01\x11\0\0\0\x03\x02Gear\0\x02menu.status\0\x02left=1;button=left\0");
        assert!(state.stat_click(17).is_none());
    }

    #[test]
    fn native_resource_install_replays_queued_sound_and_flicks_once() {
        use std::io::Write;
        let temp = tempfile::tempdir().unwrap();
        let mut icons = ResourceSession::new(temp.path(), "session").unwrap();
        icons.announce(&[8, 0, 0, 0, resources::SOUND, 9, 0, 0, 0, resources::ICON]).unwrap();
        let mut state = NativeState { map: view::tests::hello(), icons: Some(icons), ..NativeState::default() };
        let (tx, rx) = channel();
        let out = BridgeOut::from_channel(tx);
        let now = Instant::now();
        let browser_id = state.map.entity_browser_id(2, 2).unwrap();
        state.cues.push(Cue::Sound(SoundPacket { slot: 0, channel: 5, environment: 3, ..SoundPacket::default() }), now);
        let flick = FlickTarget::Icon { icon_slot: 1, atom_kind: 2, atom_id: 2, serial: 2 };
        state.cues.push(Cue::Flick { target: flick, browser_id }, now);
        let other_id = state.map.entity_browser_id(2, 0).unwrap();
        state.cues.push(Cue::Flick {
            target: FlickTarget::State { state: "body".into(), atom_kind: 2, atom_id: 0, icon_slot: 1, serial: 2 },
            browser_id: other_id,
        }, now);
        flush_cues(&mut state, &out);
        assert!(rx.try_recv().is_err());

        let mut sound = tempfile::NamedTempFile::new().unwrap();
        sound.write_all(include_bytes!("../../../tests/native/protocol-probe/beep.wav")).unwrap();
        state.icons.as_mut().unwrap().install_live_sound(8, "wav", sound).unwrap();
        flush_cues(&mut state, &out);
        let cue: Value = serde_json::from_str(&rx.try_recv().unwrap()).unwrap();
        assert_eq!(cue["t"], "sound");
        assert_eq!(cue["file"], "session/sounds/00000008.wav");
        assert_eq!(cue["environment"], 3);
        assert!(rx.try_recv().is_err());

        let mut icon = tempfile::NamedTempFile::new().unwrap();
        icon.write_all(include_bytes!("../../../tests/native/equipment.dmi")).unwrap();
        assert!(state.icons.as_mut().unwrap().install_live_icon(resources::ICON, 9, icon).unwrap());
        let path = state.icons.as_ref().unwrap().icon_path(1).unwrap().to_owned();
        flush_cues(&mut state, &out);
        let cue: Value = serde_json::from_str(&rx.try_recv().unwrap()).unwrap();
        assert_eq!(cue, json!({"t":"flick", "kind":"icon", "value":path, "id":browser_id}));

        let cue: Value = serde_json::from_str(&rx.try_recv().unwrap()).unwrap();
        assert_eq!(cue, json!({"t":"flick", "kind":"state", "value":"body", "id":other_id, "icon":path}));
        flush_cues(&mut state, &out);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn pending_cues_exclude_stale_channels_and_entities_and_are_bounded() {
        let now = Instant::now();
        let mut cues = PendingCues::default();
        let sound = |slot, channel, wait| Cue::Sound(SoundPacket {
            slot, channel, wait, ..SoundPacket::default()
        });
        let state_flick = || Cue::Flick {
            target: FlickTarget::State { state: "body".into(), atom_kind: 2, atom_id: 2, icon_slot: 3, serial: 2 },
            browser_id: 77,
        };
        for slot in 0..=MAX_PENDING_CUES {
            cues.push(sound(slot as u32, 0, false), now);
        }
        assert_eq!(cues.0.len(), MAX_PENDING_CUES);
        assert_eq!(cues.0.front().unwrap().1.slot(), 1);
        cues.flush(now + CUE_TTL, |_| Some("ready"), |_| true, |_| panic!("expired cue"));
        assert!(cues.0.is_empty());

        cues.push(sound(1, 4, false), now);
        cues.push(sound(2, 4, true), now);
        cues.flush(now, |cue| (cue.slot() == 2).then_some("second"), |_| true, |_| panic!("played out of order"));
        let mut sent = Vec::new();
        cues.flush(now, |cue| ["", "first", "second"].get(cue.slot() as usize).copied(), |_| true, |cue| sent.push(cue));
        assert_eq!(sent.iter().map(|cue| cue["file"].as_str().unwrap()).collect::<Vec<_>>(), ["first", "second"]);

        cues.push(sound(5, 4, false), now);
        cues.push(sound(NULL_SLOT, 4, false), now);
        cues.push(state_flick(), now);
        sent.clear();
        cues.flush(now, |_| Some("ready"), |cue| matches!(cue, Cue::Sound(_)), |cue| sent.push(cue));
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["channel"], 4);
        assert_eq!(sent[0]["file"], "");
        cues.push(sound(6, 0, false), now);
        cues.push(state_flick(), now);
        cues.clear(); // WORLD_REBOOT clears both media types.
        cues.flush(now, |_| Some("ready"), |_| true, |_| panic!("cue survived reboot"));
    }

    #[test]
    fn terminating_either_side_releases_the_profile_before_the_browser_notice() {
        use dmrun_protocol::byond::runsub_encrypt;
        use dmrun_protocol::byond_client::encode_plain_frame;
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let root = tempfile::tempdir().unwrap();
        let credential = root.path().join("auth");
        std::fs::write(&credential, dmrun_protocol::byond_auth::encode_guest_auth([1; 16])).unwrap();
        let ticket = "a".repeat(64);
        let manifest = root.path().join("profiles.json");
        use sha2::{Digest, Sha256};
        std::fs::write(&manifest, json!([{
            "ticket_sha256": format!("{:x}", Sha256::digest(ticket.as_bytes())),
            "auth_file": "auth",
        }]).to_string()).unwrap();
        let profiles = Credentials::load(&AuthMode::Profiles(manifest)).unwrap();

        for (frame, expected) in [
            (Some((0x001c, &[][..])), Some(json!({"t":"denied","reason":"hub_certificate_required"}))),
            (Some((0, &[9, 0])), Some(profiles::hub_certificate_failed())),
            (Some((dmrun_protocol::byond_ui::WORLD_REBOOT, &[])), Some(json!({"t":"reboot"}))),
            (None, None),
        ] {
            let upstream = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = upstream.local_addr().unwrap().to_string();
            let lease = profiles.claim_ticket(&ticket).unwrap();
            assert!(matches!(profiles.claim_ticket(&ticket), Err("bridge_busy")));
            let (tx, rx) = channel();
            let (wake, input) = channel();
            let worker_wake = wake.clone();
            let worker_root = root.path().to_path_buf();
            let worker = thread::spawn(move || {
                run_session(address, lease, BridgeOut::from_channel(tx), input, worker_wake, worker_root,
                    CacheSessions::default(), None, Arc::default(), SessionOptions::default())
            });
            let (mut socket, _) = upstream.accept().unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut handshake = [0; 26];
            socket.read_exact(&mut handshake).unwrap();
            let seed = le_u32(&handshake[12..]).unwrap();
            let base = seed.wrapping_add(276 << 16).wrapping_add(516);
            let mut reply = vec![4, 2, 0, 0, 234, 1, 0, 0, 1, 1, 1];
            reply.extend(0x71bd_632fu32.wrapping_neg().to_le_bytes());
            reply.extend([0; 8]);
            socket.write_all(&encode_plain_frame(1, &runsub_encrypt(&reply, base)).unwrap()).unwrap();
            let mut auth_header = [0; 6];
            socket.read_exact(&mut auth_header).unwrap();
            assert_eq!(&auth_header[2..4], &[0, 26]);
            let len = u16::from_be_bytes(auth_header[4..].try_into().unwrap());
            socket.read_exact(&mut vec![0; usize::from(len)]).unwrap();
            if let Some((kind, body)) = frame {
                socket.write_all(&encode_plain_frame(kind, &runsub_encrypt(body, base)).unwrap()).unwrap();
            } else {
                wake.send(InputCmd::Close).unwrap();
            }

            for initial in ["cache_scope", "clock"] {
                let msg: Value = serde_json::from_str(&rx.recv_timeout(Duration::from_secs(2)).unwrap()).unwrap();
                assert_eq!(msg["t"], initial);
            }
            if let Some(expected) = expected {
                let msg: Value = serde_json::from_str(&rx.recv_timeout(Duration::from_secs(2)).unwrap()).unwrap();
                assert_eq!(msg, expected);
                assert!(profiles.claim_ticket(&ticket).is_ok());
            }
            assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), CLOSE);
            assert!(profiles.claim_ticket(&ticket).is_ok());
            worker.join().unwrap();
        }
    }

    #[test]
    fn bridge_answers_browser_ping_and_emits_terminal_denial_on_quit_zero_and_handshake_eof() {
        use dmrun_protocol::byond::runsub_encrypt;
        use dmrun_protocol::byond_client::encode_plain_frame;
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let root = tempfile::tempdir().unwrap();

        // 1. Handshake EOF -> terminal denied(connect_failed) before CLOSE.
        {
            let upstream = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = upstream.local_addr().unwrap().to_string();
            let (tx, rx) = channel();
            let (wake, input) = channel();
            let worker_root = root.path().to_path_buf();
            let worker = thread::spawn(move || {
                run_session(
                    address,
                    Credentials::claim_guest(),
                    BridgeOut::from_channel(tx),
                    input,
                    wake,
                    worker_root,
                    CacheSessions::default(),
                    None,
                    Arc::default(),
                    SessionOptions::default(),
                )
            });
            let (mut socket, _) = upstream.accept().unwrap();
            let mut handshake = [0; 26];
            let _ = socket.read_exact(&mut handshake);
            drop(socket);

            let mut saw_denied = false;
            let mut saw_close = false;
            while let Ok(raw) = rx.recv_timeout(Duration::from_secs(2)) {
                if raw == CLOSE {
                    saw_close = true;
                    break;
                }
                let msg: Value = serde_json::from_str(&raw).unwrap();
                if msg["t"] == "denied" {
                    assert_eq!(msg["reason"], "connect_failed");
                    assert!(msg["message"]
                        .as_str()
                        .unwrap_or_default()
                        .contains("closed the connection before completing the BYOND handshake"));
                    saw_denied = true;
                }
            }
            worker.join().unwrap();
            assert!(saw_denied, "expected terminal connect_failed denial");
            assert!(saw_close, "expected CLOSE after denial");
        }

        // 2. Live session answers browser ping with pong and turns QUIT(0) into terminal denied(upstream_closed).
        {
            let upstream = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = upstream.local_addr().unwrap().to_string();
            let (tx, rx) = channel();
            let (wake, input) = channel();
            let worker_wake = wake.clone();
            let worker_root = root.path().to_path_buf();
            let worker = thread::spawn(move || {
                run_session(
                    address,
                    Credentials::claim_guest(),
                    BridgeOut::from_channel(tx),
                    input,
                    worker_wake,
                    worker_root,
                    CacheSessions::default(),
                    None,
                    Arc::default(),
                    SessionOptions::default(),
                )
            });
            let (mut socket, _) = upstream.accept().unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut handshake = [0; 26];
            socket.read_exact(&mut handshake).unwrap();
            let seed = le_u32(&handshake[12..]).unwrap();
            let base = seed.wrapping_add(276 << 16).wrapping_add(516);
            let mut reply = vec![4, 2, 0, 0, 234, 1, 0, 0, 1, 1, 1];
            reply.extend(0x71bd_632fu32.wrapping_neg().to_le_bytes());
            reply.extend([0; 8]);
            socket.write_all(&encode_plain_frame(1, &runsub_encrypt(&reply, base)).unwrap()).unwrap();
            let mut auth_header = [0; 6];
            socket.read_exact(&mut auth_header).unwrap();
            let len = u16::from_be_bytes(auth_header[4..].try_into().unwrap());
            socket.read_exact(&mut vec![0; usize::from(len)]).unwrap();

            // Send browser ping and assert pong reply.
            wake.send(InputCmd::Message(r#"{"t":"ping","id":7,"ts":12345}"#.into()))
                .unwrap();
            let mut saw_pong = false;
            for _ in 0..8 {
                let raw = rx.recv_timeout(Duration::from_secs(2)).unwrap();
                let msg: Value = serde_json::from_str(&raw).unwrap();
                if msg["t"] == "pong" {
                    assert_eq!(msg["id"], 7);
                    assert_eq!(msg["ts"], 12345);
                    saw_pong = true;
                    break;
                }
            }
            assert!(saw_pong, "bridge must answer browser ping with pong");

            // Upstream kicks Guest with 0x0000 QUIT (reason 0).
            socket
                .write_all(&encode_plain_frame(0, &runsub_encrypt(&[0, 0], base)).unwrap())
                .unwrap();

            let mut saw_denied = false;
            while let Ok(raw) = rx.recv_timeout(Duration::from_secs(2)) {
                if raw == CLOSE {
                    break;
                }
                let msg: Value = serde_json::from_str(&raw).unwrap();
                if msg["t"] == "denied" {
                    assert_eq!(msg["reason"], "upstream_closed");
                    assert!(msg["message"].as_str().unwrap_or_default().contains("Guest"));
                    saw_denied = true;
                }
            }
            worker.join().unwrap();
            assert!(saw_denied, "QUIT(0) must emit terminal upstream_closed denial");
        }
    }

    #[test]
    fn reads_native_dmf_only_with_a_complete_custom_skin_header() {
        assert_eq!(custom_skin(b"window \"room\"\0Example.Game\0\x01\0").unwrap().as_deref(), Some("window \"room\""));
        assert_eq!(custom_skin(b"\0\0\0\0"), Ok(None));
        assert_eq!(custom_skin(b"window \"room\"\0\0\0\0").unwrap().as_deref(), Some("window \"room\""));
        // Legacy non-UTF-8 Latin-1 DMF skins fall back to ISO-8859-1 decoding.
        assert_eq!(
            custom_skin(b"\xff\0hub\0\x01\0").unwrap().as_deref(),
            Some("\u{00ff}")
        );
        let latin1_dmf = b"window \"caf\xe9\"\n\telem \"main\"\n\t\ttype = MAIN\0\0\x01\0";
        let decoded = custom_skin(latin1_dmf).unwrap().unwrap();
        assert!(decoded.contains("café"));
        let parsed = dmrun_protocol::skin::parse(&decoded).unwrap();
        assert!(parsed["windows"]["café"].is_object());
        for invalid in [&b"room\0hub\0"[..], b"room\0\0\x02\0"] {
            assert!(custom_skin(invalid).is_err());
        }
    }


    #[test]
    fn bridge_dmf_and_winget_reject_malformed_lengths() {
        let skin = b"window \"main\"\0\0\x01\0";
        for end in 0..skin.len() {
            assert!(custom_skin(&skin[..end]).is_err());
        }
        let oversized = vec![0; dmrun_protocol::skin::MAX_SKIN_BYTES + 5];
        assert!(custom_skin(&oversized).is_err());
        for body in [b"".as_slice(), b"control", b"control\0size\0\x01\x02"] {
            assert!(parse_winget_query(body).is_none());
        }
    }

    fn two_strings(first: &[u8], second: &[u8]) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(first);
        body.push(0);
        body.extend_from_slice(second);
        body.push(0);
        body
    }

    #[test]
    fn winget_returns_actual_browser_values() {
        let mut body = two_strings(b"mapwindow.map", b"size");
        body.extend_from_slice(&0x1234_5678u32.to_le_bytes());
        body.push(0);
        let (id, query) = parse_winget_query(&body).unwrap();
        let values = json!({ "mapwindow.map.size": "640x480" });
        assert_eq!(
            encode_winget_reply(id, &query, values.as_object().unwrap()),
            [b"640x480\0".as_slice(), &0x1234_5678u32.to_le_bytes()].concat()
        );

        let mut multi = two_strings(b"chat", b"font-size;is-visible");
        multi.extend_from_slice(&7u32.to_le_bytes());
        let (_, query) = parse_winget_query(&multi).unwrap();
        let values = json!({ "chat.font-size": "12", "chat.is-visible": "true" });
        assert_eq!(
            encode_winget_reply(7, &query, values.as_object().unwrap()),
            [b"font-size=12;is-visible=true\0".as_slice(), &7u32.to_le_bytes()].concat()
        );
        assert!(parse_winget_query(b"only-one\0").is_none());

        let mut exists = two_strings(b"asset_cache_browser", b"");
        exists.extend_from_slice(&9u32.to_le_bytes());
        exists.push(1);
        let (id, query) = parse_winget_query(&exists).unwrap();
        assert_eq!(query.props, ["type"]);
        let values = json!({ "asset_cache_browser.type": "BROWSER" });
        assert_eq!(
            encode_winget_reply(id, &query, values.as_object().unwrap()),
            b"BROWSER\0\x09\0\0\0"
        );
    }

    #[test]
    fn text_arguments_strip_one_enclosing_quote_pair() {
        assert_eq!(text_argument("hello"), "hello");
        assert_eq!(text_argument("\"hello\""), "hello");
        assert_eq!(text_argument("'hello there'"), "hello there");
        assert_eq!(text_argument("\"unterminated"), "\"unterminated");
        assert_eq!(text_argument("  spaced  "), "spaced");
    }

    #[test]
    fn verbs_resolve_to_the_stock_invocation_body() {
        let verb = VerbInfo {
            id: 7,
            name: "say".into(),
            description: String::new(),
            category: String::new(),
            head: 0,
            src_kind: 0x00,
            flags: 0,
            args: vec![VerbArgSpec {
                type_mask: 0x04,
                filter: 0,
                filter_kind: 0,
            }],
        };
        let mut state = NativeState::default();
        state.verbs.insert(verb.id, verb);
        assert!(resolve_verb(&state, "say", "hi").is_err());
        state.self_ref = Some(0);
        assert_eq!(
            resolve_verb(&state, "say", "hi").unwrap(),
            vec![0x02, 0x00, 7, 0, 0x02, 0, 0, 0, 0, 1, 0x02, b'h', b'i', 0]
        );
        assert!(resolve_verb(&state, "wave", "").is_err());
    }

    #[test]
    fn wide_key_macro_uses_the_advertised_client_source() {
        let mut state = NativeState {
            self_ref: Some(3526),
            wide_verbs: true,
            map: view::MapView::with_wide_verbs(true),
            ..NativeState::default()
        };
        let key_down = b"\x4b\x90\0\0keyDown\0\0\0\xff\0\x80\x85\x02\0\0\0\x05\
            \x04\0\0\0\x7d\x01\x08\0\0\0\x7d\x01\x08\0\0\0\x7d\x01\
            \x08\0\0\0\x7d\x01\x08\0\0\0\x7d\x01";
        let verb = parse_verb(key_down, true).unwrap();
        assert_eq!((verb.id, verb.name.as_str(), verb.src_kind), (0x904b, "keyDown", 0));
        state.verbs.insert(verb.id, verb);

        // Client appearance with a wide verb ID, then the client binding.
        state.map.apply(38, b"\x11\0\0\0client\0\0\xff\xff\0\0\0c\0\0\x20\0\x20\0\0\0\0\0\
            \x02\0\0\0\0\0\0\x01\xff\xff\0\0\x01\0\x4b\x90\0\0\0\0\0\0\0\0\0\0\0\0").unwrap();
        state.map.apply(56, b"\x11\0\0\0\0\0\0\0\0\0\0\0").unwrap();
        assert_eq!(
            resolve_verb(&state, "KEYDOWN", "\"East\" 0 0 672 480").unwrap(),
            b"\x02\0\x4b\x90\0\0\x08\0\0\0\0\x05\x02East\0\x01\0\0\0\0\x01\0\0\0\0\
                \x01\0\0\x28\x44\x01\0\0\xf0\x43",
        );
    }

    #[test]
    fn unsupported_verb_sources_and_arities_are_reported() {
        let mut state = NativeState::default();
        state.self_ref = Some(3);
        state.verbs.insert(
            1,
            VerbInfo {
                id: 1,
                name: "look".into(),
                description: String::new(),
                category: String::new(),
                head: 0,
                src_kind: 0x01,
                flags: 0,
                args: Vec::new(),
            },
        );
        assert!(resolve_verb(&state, "look", "").is_err());

        state.verbs.insert(
            2,
            VerbInfo {
                id: 2,
                name: "two".into(),
                description: String::new(),
                category: String::new(),
                head: 0,
                src_kind: 0x02,
                flags: 0,
                args: vec![
                    VerbArgSpec {
                        type_mask: 0x04,
                        filter: 0,
                        filter_kind: 0,
                    },
                    VerbArgSpec {
                        type_mask: 0x04,
                        filter: 0,
                        filter_kind: 0,
                    },
                ],
            },
        );
        // Fewer/optional args are accepted so DreamDaemon fills defaults or prompts.
        assert_eq!(
            resolve_verb(&state, "two", "onlyone").unwrap(),
            vec![0x02, 0x00, 2, 0, 0x02, 3, 0, 0, 0, 1, 0x02, b'o', b'n', b'l', b'y', b'o', b'n', b'e', 0]
        );
        assert_eq!(
            resolve_verb(&state, "two", "").unwrap(),
            vec![0x02, 0x00, 2, 0, 0x02, 3, 0, 0, 0, 0]
        );
        assert_eq!(
            resolve_verb(&state, "two", "a b").unwrap(),
            vec![0x02, 0x00, 2, 0, 0x02, 3, 0, 0, 0, 2, 0x02, b'a', 0, 0x02, b'b', 0]
        );
        // Excess arguments are still rejected.
        assert!(resolve_verb(&state, "two", "a b c").is_err());
    }

    #[test]
    fn backpressure_take_needs_full_resync_forces_full_view_even_without_changes() {
        struct MockBackpressureSink {
            sent: Mutex<Vec<String>>,
            waiting: AtomicBool,
            needs_resync: AtomicBool,
        }
        impl BridgeSink for MockBackpressureSink {
            fn send(&self, msg: String) -> Result<(), std::sync::mpsc::SendError<String>> {
                if serde_json::from_str::<Value>(&msg).ok().and_then(|v| v["t"].as_str().map(str::to_owned)).as_deref() == Some("view") {
                    self.waiting.store(false, Ordering::Release);
                }
                self.sent.lock().unwrap().push(msg);
                Ok(())
            }
            fn waiting_for_full(&self) -> bool {
                self.waiting.load(Ordering::Acquire)
            }
            fn take_needs_full_resync(&self) -> bool {
                self.needs_resync.swap(false, Ordering::AcqRel)
            }
        }
        let sink = Arc::new(MockBackpressureSink {
            sent: Mutex::new(Vec::new()),
            waiting: AtomicBool::new(false),
            needs_resync: AtomicBool::new(false),
        });
        struct ArcSink(Arc<MockBackpressureSink>);
        impl BridgeSink for ArcSink {
            fn send(&self, msg: String) -> Result<(), std::sync::mpsc::SendError<String>> { self.0.send(msg) }
            fn waiting_for_full(&self) -> bool { self.0.waiting_for_full() }
            fn take_needs_full_resync(&self) -> bool { self.0.take_needs_full_resync() }
        }
        let out = BridgeOut::new(ArcSink(sink.clone()));
        let files = Mutex::new(BrowserResources::new().unwrap());
        let mut notices = std::collections::HashSet::new();
        let mut state = NativeState {
            allow_deltas: true,
            map: view::tests::hello(),
            ..NativeState::default()
        };

        publish_map(&mut state, &out, &mut notices, &files);
        let initial: Vec<String> = std::mem::take(&mut *sink.sent.lock().unwrap());
        let initial_json: Value = initial
            .iter()
            .map(|raw| serde_json::from_str::<Value>(raw).unwrap())
            .find(|msg| msg["t"] == "view")
            .expect("initial publish must emit a full view");
        assert!(!initial_json["atoms"].as_array().unwrap().is_empty());

        sink.waiting.store(true, Ordering::Release);
        sink.needs_resync.store(true, Ordering::Release);
        publish_map(&mut state, &out, &mut notices, &files);
        assert!(!out.waiting_for_full(), "Kind::Full resync must clear waiting_for_full");
        let resync: Vec<String> = std::mem::take(&mut *sink.sent.lock().unwrap());
        assert_eq!(resync.len(), 1);
        let resync_json: Value = serde_json::from_str(&resync[0]).unwrap();
        assert_eq!(resync_json["t"], "view");
        assert_eq!(resync_json["atoms"], initial_json["atoms"]);
        assert_eq!(resync_json["screen"], initial_json["screen"]);
    }

    #[test]
    fn prompt_reply_null_sends_byond_cancel_and_clears_input_prompts() {
        use dmrun_protocol::byond::runsub_decrypt;
        use std::io::Read;
        use std::net::TcpListener;

        // Verify cancelable flag detection on 0x0062 INPUT bodies.
        let cancelable_body = b"Title\0default\0Prompt\0\x84\0\0\0\0\0\x05\0\0\0";
        let required_body = b"Title\0default\0Prompt\0\x04\0\0\0\0\0\x06\0\0\0";
        assert!(input_prompt_is_cancelable(cancelable_body));
        assert!(!input_prompt_is_cancelable(required_body));
        let (cid, dialog, mut prompt) =
            dmrun_protocol::byond_ui::decode_prompt(dmrun_protocol::byond_ui::INPUT, cancelable_body).unwrap();
        assert_eq!(cid, 5);
        if input_prompt_is_cancelable(cancelable_body) {
            prompt["cancelable"] = json!(true);
        }
        assert_eq!(prompt["cancelable"], true);

        // Verify handle_browser_message sends the BYOND cancel wire frame and removes the prompt.
        let upstream = TcpListener::bind("127.0.0.1:0").unwrap();
        let upstream_addr = upstream.local_addr().unwrap().to_string();
        let server = thread::spawn(move || {
            use dmrun_protocol::byond::runsub_encrypt;
            use dmrun_protocol::byond_client::encode_plain_frame;
            use std::io::Write;

            let (mut sock, _) = upstream.accept().unwrap();
            sock.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut handshake = [0u8; 26];
            sock.read_exact(&mut handshake).unwrap();
            let seed = le_u32(&handshake[12..]).unwrap();
            let base = seed.wrapping_add(276 << 16).wrapping_add(516);
            let mut reply = vec![4, 2, 0, 0, 234, 1, 0, 0, 1, 1, 1];
            reply.extend(0x71bd_632fu32.wrapping_neg().to_le_bytes());
            reply.extend([0; 8]);
            sock.write_all(&encode_plain_frame(1, &runsub_encrypt(&reply, base)).unwrap()).unwrap();

            // Consume 0x001a auth frame.
            let mut hdr = [0u8; 6];
            sock.read_exact(&mut hdr).unwrap();
            let auth_len = u16::from_be_bytes([hdr[4], hdr[5]]) as usize;
            sock.read_exact(&mut vec![0u8; auth_len]).unwrap();

            // Read the prompt cancel frame.
            sock.read_exact(&mut hdr).unwrap();
            let kind = u16::from_be_bytes([hdr[2], hdr[3]]);
            let len = u16::from_be_bytes([hdr[4], hdr[5]]) as usize;
            let mut enc = vec![0u8; len];
            sock.read_exact(&mut enc).unwrap();
            let plain = runsub_decrypt(&enc, base).unwrap();
            (kind, plain)
        });

        let auth = dmrun_protocol::byond_auth::encode_guest_auth([7; 16]);
        let client = NativeClient::connect_and_login(&upstream_addr, &auth, Duration::from_secs(2)).unwrap();
        let (_reader, writer) = client.split();
        let writer = Arc::new(Mutex::new(writer));
        let state = Arc::new(Mutex::new(NativeState::default()));
        state.lock().unwrap().input_prompts.insert(0, dialog);
        let (tx, _rx) = channel();
        let out = BridgeOut::from_channel(tx);

        let ready_sent = Arc::new(AtomicBool::new(true));
        let ready_gate = Arc::new(Mutex::new(ReadyGate::new(AdPolicy::custom(false, 0, 0, 0, 0, "https://www.byond.com/rsc/gamesplash.html"), false, false, false, String::new(), None, None)));
        assert!(handle_browser_message(r#"{"t":"prompt_reply","id":0,"value":null}"#, &writer, &state, &ready_sent, &ready_gate, &out));
        assert!(!state.lock().unwrap().input_prompts.contains_key(&0));

        let (kind, plain) = server.join().unwrap();
        assert_eq!(kind, dmrun_protocol::byond_ui::INPUT);
        assert_eq!(plain, vec![0, 0, 0xff, 0xff, 0, 0, 0, 0, 0, 0]);
        assert_eq!(
            dmrun_protocol::byond_ui::decode_reply(kind, &plain),
            Some(json!({"t": "prompt_reply", "id": 0, "value": null}))
        );
    }

    #[test]
    fn verb_filtering_mob_switch_pruning_and_multiword_commands() {
        let mut state = NativeState {
            self_ref: Some(10),
            map: view::MapView::with_wide_verbs(false),
            ..NativeState::default()
        };
        let make_verb = |id: u32, name: &str, src_kind: u8, flags: u8, args: Vec<VerbArgSpec>| VerbInfo {
            id,
            name: name.into(),
            description: String::new(),
            category: String::new(),
            head: 0,
            src_kind,
            flags,
            args,
        };
        // Visible client verb, hidden verb (flags & 1), instant verb (flags & 0x80), and multi-word mob verbs.
        state.verbs.insert(1, make_verb(1, "OOC", 0x08, 0x04, vec![VerbArgSpec { type_mask: 0x04, filter: 0, filter_kind: 0 }]));
        state.verbs.insert(2, make_verb(2, "Hidden Verb", 0x02, 0x05, vec![]));
        state.verbs.insert(3, make_verb(3, "keyDown", 0x08, 0x80, vec![]));
        state.verbs.insert(4, make_verb(4, "Ping Me", 0x02, 0x04, vec![]));
        state.verbs.insert(5, make_verb(5, "Mob Action", 0x02, 0x04, vec![
            VerbArgSpec { type_mask: 0x04, filter: 0, filter_kind: 0 },
            VerbArgSpec { type_mask: 0x08, filter: 0, filter_kind: 0 },
        ]));

        // Browser verb panel omits hidden (flags & 1) and instant (flags & 0x80) verbs.
        let panel = visible_verb_list(&state.verbs);
        assert_eq!(panel, vec!["OOC", "Ping Me", "Mob Action"]);

        // Multi-word verb resolution via command bar (both space and dash forms, optional args).
        assert_eq!(
            resolve_command_line(&state, "Ping Me").unwrap(),
            vec![0x02, 0x00, 4, 0, 0x02, 10, 0, 0, 0, 0]
        );
        assert_eq!(
            resolve_command_line(&state, "ping-me").unwrap(),
            vec![0x02, 0x00, 4, 0, 0x02, 10, 0, 0, 0, 0]
        );
        assert_eq!(
            resolve_command_line(&state, "Mob Action hello 5").unwrap(),
            encode_verb(5, 0x02, 10, &[VerbArg::Text("hello".into()), VerbArg::Number(5.0)], false)
        );
        // Optional trailing args omitted: clicking 1-arg verb with empty arg sends 0 args.
        assert_eq!(
            resolve_verb(&state, "OOC", "").unwrap(),
            encode_verb(1, 0x08, 0, &[], false)
        );
        assert_eq!(
            resolve_command_line(&state, "Mob Action onlytext").unwrap(),
            encode_verb(5, 0x02, 10, &[VerbArg::Text("onlytext".into())], false)
        );

        // Mob switch prunes mob-owned verbs while preserving client-owned verbs.
        state.prune_mob_verbs();
        assert!(state.verbs.contains_key(&1));
        assert!(state.verbs.contains_key(&3));
        assert!(!state.verbs.contains_key(&2));
        assert!(!state.verbs.contains_key(&4));
        assert!(!state.verbs.contains_key(&5));
        assert_eq!(visible_verb_list(&state.verbs), vec!["OOC"]);
    }

    #[test]
    fn deferred_ui_includes_winclone_link_measure_and_prunes_stale_winget_queries() {
        assert!(is_deferred_ui_frame(dmrun_protocol::byond_ui::WINCLONE));
        assert!(is_deferred_ui_frame(dmrun_protocol::byond_ui::LINK));
        assert!(is_deferred_ui_frame(dmrun_protocol::byond_ui::MEASURE_TEXT));
        assert!(MAX_DEFERRED_UI_FRAMES >= 4096);
        assert!(MAX_DEFERRED_UI_BYTES >= 32 << 20);

        let mut state = NativeState::default();
        let old = Instant::now() - WINGET_QUERY_TTL - Duration::from_secs(1);
        let fresh = Instant::now();
        state.winget_queries.insert(1, WingetQuery { controls: vec!["a".into()], props: vec!["size".into()], created: old });
        state.winget_queries.insert(2, WingetQuery { controls: vec!["b".into()], props: vec!["size".into()], created: fresh });
        state.prune_winget_queries(fresh);
        assert!(!state.winget_queries.contains_key(&1));
        assert!(state.winget_queries.contains_key(&2));

        state.clear_pending_queries();
        assert!(state.winget_queries.is_empty());
    }

    #[test]
    fn session_cache_returns_unpublished_for_active_sessions_and_none_when_closed() {
        let sessions = CacheSessions::default();
        let state = Arc::new(Mutex::new(NativeState::default()));
        let active = SessionCache::register(sessions.clone(), "sess-1".into(), state).unwrap();
        assert!(matches!(
            SessionCache::open(&sessions, "sess-1/tgui.js").unwrap(),
            Some(BridgeCacheEntry::Unpublished)
        ));
        assert!(SessionCache::open(&sessions, "unknown/tgui.js").unwrap().is_none());
        drop(active);
        assert!(SessionCache::open(&sessions, "sess-1/tgui.js").unwrap().is_none());
    }

    #[test]
    fn merge_view_deltas_folds_consecutive_deltas_into_single_frame() {
        let first = json!({
            "t": "view_delta",
            "cx": 1, "cy": 1, "rx": 2, "ry": 2,
            "atoms": [[1, "a_old"], [2, "b"]],
            "atom_order": [1, 2, 3],
            "screen": [[10, "s_old"]],
            "screen_order": [10, 11],
        });
        let second = json!({
            "t": "view_delta",
            "cx": 1, "cy": 1, "rx": 2, "ry": 2,
            "atoms": [[1, "a_with_sprite"]],
            "atom_order": [1, 2],
            "screen": [[10, "s_with_sprite"]],
            "screen_order": [10],
        });
        let merged = merge_view_deltas(first, second);
        assert_eq!(merged["t"], "view_delta");
        assert_eq!(merged["atoms"], json!([[1, "a_with_sprite"], [2, "b"]]));
        assert_eq!(merged["atom_order"], json!([1, 2]));
        assert_eq!(merged["screen"], json!([[10, "s_with_sprite"]]));
        assert_eq!(merged["screen_order"], json!([10]));
    }

    #[test]
    fn partial_tick_view_frame_classification_waits_mid_tick_and_flushes_on_mob_end() {
        assert!(is_partial_tick_view_frame(0x0026, &[]));
        assert!(is_partial_tick_view_frame(0x0020, &[]));
        assert!(is_partial_tick_view_frame(0x0061, &[]));
        assert!(is_partial_tick_view_frame(0x0014, &[]));
        assert!(is_partial_tick_view_frame(0x00f1, &[]));
        assert!(is_partial_tick_view_frame(0x0033, &[]));
        assert!(is_partial_tick_view_frame(0x0034, &[]));
        assert!(is_partial_tick_view_frame(0x0035, &[]));
        assert!(is_partial_tick_view_frame(0x0008, &[1, 0, 0, 0, 0, 0, 1]));
        assert!(is_partial_tick_view_frame(0x0008, &[1, 0, 0, 0, 0, 0, 0]));
        assert!(is_partial_tick_view_frame(0x0007, &[1, 0, 0, 0, 0, 0, 1]));
        assert!(!is_partial_tick_view_frame(0x0007, &[1, 0, 0, 0, 0, 0, 0]));
        assert!(!is_partial_tick_view_frame(0x00f0, &[]));
        assert!(!is_partial_tick_view_frame(0x00d8, &[]));
    }

    #[test]
    fn bridge_view_compressor_round_trips_ac_slots_layers_runs_poses_and_resync() {
        let caps = ViewWireCaps {
            compact_views: true,
            layer_cache: true,
            order_runs: true,
            pose_deltas: true,
        };
        let mut comp = BridgeViewCompressor::default();
        let mut cached = CachedView::default();

        let shared_overlay = json!({"s": "glow", "i": "fx.dmi", "l": 5.0});
        let app_a = json!({"s": "crate", "i": "objs.dmi", "l": 3.0, "d": 2, "m": 1, "o": [shared_overlay.clone()]});
        let app_b = json!({"s": "crate", "i": "objs.dmi", "l": 3.0, "d": 4, "m": 1, "o": [shared_overlay.clone()]});
        let hud_app = json!({"s": "btn", "i": "hud.dmi", "l": 20.0, "d": 2, "m": 1});

        // 1. Initial full view deduplicates identical appearances and resets tables.
        let mut full = json!({
            "t": "view", "cx": 5, "cy": 5, "rx": 7, "ry": 7,
            "atoms": [
                [1001, 5, 5, 1, "box1", app_a.clone(), 4.0],
                [1002, 6, 5, 1, "box2", app_a.clone(), 0.0],
                [1003, 7, 5, 1, "box3", app_b.clone(), 0.0],
            ],
            "screen": [
                [2001, "1,1", "btn", hud_app.clone()],
            ],
        });
        cached.update(&full);
        comp.compress(&mut full, Vec::new(), caps);
        assert_eq!(full["ac"], 1);
        // Box 1 defines slot with layered=1; Box 2 reuses the exact integer slot.
        let slot_a = full["atoms"][0][5][0].as_u64().unwrap();
        assert_eq!(full["atoms"][0][5][2], 1);
        assert_eq!(full["atoms"][1][5], json!(slot_a));
        // Box 3 has a different dir so it gets a new app slot, but its overlay reuses the layer slot!
        let layer_slot = full["atoms"][0][5][1]["o"][0][0].as_u64().unwrap();
        assert_eq!(full["atoms"][2][5][1]["o"][0], json!(layer_slot));

        // 2. Delta where box1 only moves + turns (pose delta!) and orders stay identical.
        let mut delta = json!({
            "t": "view_delta", "cx": 5, "cy": 5, "rx": 7, "ry": 7,
            "atoms": [
                [1001, 6, 6, 1, "box1", app_b.clone(), 8.0],
            ],
            "atom_order": [1001, 1002, 1003],
            "screen": [],
            "screen_order": [2001],
        });
        let poses = collect_pose_deltas(Some(&cached), &delta);
        cached.update(&delta);
        comp.compress(&mut delta, poses, caps);
        assert_eq!(delta["ac"], 1);
        assert!(delta.get("atom_order").is_none());
        assert!(delta.get("screen_order").is_none());
        assert_eq!(delta["atom_runs"], Value::Null);
        assert_eq!(delta["screen_runs"], Value::Null);
        assert_eq!(delta["atoms"], json!([]));
        assert_eq!(delta["poses"], json!([[1001, 6, 6, 0, 0, 4, 8.0]]));

        // 3. Delta with one new atom appended uses compact `[0, 3]` run + new ID and reuses app slot!
        let mut delta2 = json!({
            "t": "view_delta", "cx": 5, "cy": 5, "rx": 7, "ry": 7,
            "atoms": [
                [1004, 8, 5, 1, "box4", app_a.clone(), 0.0],
            ],
            "atom_order": [1001, 1002, 1003, 1004],
            "screen": [],
            "screen_order": [2001],
        });
        let poses2 = collect_pose_deltas(Some(&cached), &delta2);
        cached.update(&delta2);
        comp.compress(&mut delta2, poses2, caps);
        assert_eq!(delta2["atom_runs"], json!([[0, 3], 1004]));
        assert_eq!(delta2["screen_runs"], Value::Null);
        assert_eq!(delta2["atoms"][0][5], json!(slot_a));

        // 4. Full resync view resets slots so the browser gets fresh definitions:
        // atoms[0] (box1, app_b) shares slot with atoms[2] (box3, app_b);
        // atoms[1] (box2, app_a) shares slot with atoms[3] (box4, app_a) and reuses the layer slot.
        let mut resync = cached.to_full_view();
        comp.compress(&mut resync, Vec::new(), caps);
        assert_eq!(resync["t"], "view");
        assert_eq!(resync["ac"], 1);
        assert!(resync["atoms"][0][5].is_array());
        assert_eq!(resync["atoms"][2][5], json!(resync["atoms"][0][5][0]));
        assert!(resync["atoms"][1][5].is_array());
        assert_eq!(resync["atoms"][3][5], json!(resync["atoms"][1][5][0]));
        assert_eq!(resync["atoms"][1][5][1]["o"][0], json!(resync["atoms"][0][5][1]["o"][0][0]));
    }

    #[test]
    fn lobby_hud_click_without_sl_encodes_valid_native_mouse_packet() {
        let mut state = NativeState {
            map: view::tests::hello(),
            map_control: Some("main.map".into()),
            ..NativeState::default()
        };
        // Attach a minimal screen object with screen_loc="1,1" and click without `"sl"`.
        state.map.apply(38, &hex_bytes(
            "2a0000006875645f62746e000000000000666c6f6f720068000020002000000000000204020000000001ffff000000000000000000004040312c310000"
        )).unwrap();
        state.map.apply(8, &hex_bytes(
            "0100010a0000000600ffffffffffff010a0000000600ffff0000010a000000060002010a00000006002a000000000000000000"
        )).unwrap();
        state.map.apply(118, &hex_bytes(
            "020e00020a00000006002a000000"
        )).unwrap();
        let view = state.map.publish(false, |_| Some("probe.dmi")).unwrap();
        let hud_id = view["screen"][0][0].as_u64().unwrap();
        let click_msg = json!({"t": "click", "id": hud_id, "button": "left", "control": "main.map"});
        let body = state.mouse("click", &click_msg).expect("HUD click without sl must encode");
        // sub=3, proc=0xffff, target=(kind=1 obj, ref=10)
        assert_eq!(&body[..9], &[3, 0, 255, 255, 1, 10, 0, 0, 0]);
        assert!(body.ends_with(b"main.map\0\x02icon-x=1;icon-y=1;left=1;button=left\0"));
    }

    fn hex_bytes(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn protocol_ready_gate_withholds_0x00b7_answers_0x008f_and_blocks_early_byond_ad_done() {
        use dmrun_protocol::byond::{runsub_decrypt, runsub_encrypt};
        use dmrun_protocol::byond_client::encode_plain_frame;
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let upstream = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = upstream.local_addr().unwrap().to_string();
        let root = tempfile::tempdir().unwrap();

        let server = thread::spawn(move || {
            let (mut sock, _) = upstream.accept().unwrap();
            sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut handshake = [0u8; 26];
            sock.read_exact(&mut handshake).unwrap();
            let seed = le_u32(&handshake[12..]).unwrap();
            let base = seed.wrapping_add(276 << 16).wrapping_add(516);
            let mut reply = vec![4, 2, 0, 0, 234, 1, 0, 0, 1, 1, 1];
            reply.extend(0x71bd_632fu32.wrapping_neg().to_le_bytes());
            reply.extend([0; 8]);
            sock.write_all(&encode_plain_frame(1, &runsub_encrypt(&reply, base)).unwrap()).unwrap();

            // Consume 0x001a auth.
            let mut hdr = [0u8; 6];
            sock.read_exact(&mut hdr).unwrap();
            let auth_len = u16::from_be_bytes([hdr[4], hdr[5]]) as usize;
            sock.read_exact(&mut vec![0u8; auth_len]).unwrap();

            // Send 0x00cd entry boundary (0 resources to download -> resources_done immediately)
            // followed immediately by an idle probe 0x008f!
            sock.write_all(&encode_plain_frame(0x00cd, &runsub_encrypt(&[], base)).unwrap()).unwrap();
            let probe = b"ping42";
            sock.write_all(&encode_plain_frame(0x008f, &runsub_encrypt(probe, base)).unwrap()).unwrap();

            // First frame back from bridge MUST be 0x0090 echoing the idle probe, NOT 0x00b7 READY!
            sock.read_exact(&mut hdr).unwrap();
            let kind = u16::from_be_bytes([hdr[2], hdr[3]]);
            let len = u16::from_be_bytes([hdr[4], hdr[5]]) as usize;
            let mut enc = vec![0u8; len];
            sock.read_exact(&mut enc).unwrap();
            let plain = runsub_decrypt(&enc, base).unwrap();
            assert_eq!(kind, 0x0090, "bridge must answer 0x008f idle probe while ad gate holds READY");
            assert_eq!(plain, probe);

            // Wait for 0x00b7 READY (preceded by 0x0069), verifying it arrives AFTER >= 1s!
            let t_ready_wait = Instant::now();
            let mut saw_ready = false;
            for _ in 0..4 {
                sock.read_exact(&mut hdr).unwrap();
                let kind = u16::from_be_bytes([hdr[2], hdr[3]]);
                let len = u16::from_be_bytes([hdr[4], hdr[5]]) as usize;
                let mut enc = vec![0u8; len];
                sock.read_exact(&mut enc).unwrap();
                let _ = runsub_decrypt(&enc, base).unwrap();
                if kind == 0x00b7 {
                    saw_ready = true;
                    break;
                }
            }
            assert!(saw_ready, "bridge must send 0x00b7 READY once ad countdown elapses");
            t_ready_wait.elapsed()
        });

        let (tx, rx) = channel();
        let (in_tx, in_rx) = channel();
        let wake = in_tx.clone();
        let ad_active = Arc::new(AtomicBool::new(false));
        let opts = SessionOptions {
            allow_deltas: false,
            preload_rsc: None,
            ad_policy: AdPolicy::custom(true, 1, 1, 180, 3, "https://www.byond.com/rsc/gamesplash.html"),
            cooldown: Some(AdCooldownTracker::in_memory()),
            ad_active: Some(Arc::clone(&ad_active)),
            is_member_override: Some(false),
            force_public_for_test: true,
            ..SessionOptions::default()
        };
        let worker_root = root.path().to_path_buf();
        let worker = thread::spawn(move || {
            run_session(
                address,
                Credentials::claim_guest(),
                BridgeOut::from_channel(tx),
                in_rx,
                wake,
                worker_root,
                CacheSessions::default(),
                None,
                Arc::default(),
                opts,
            );
        });

        // Observe initial byond_ad show event.
        let mut saw_show = false;
        let mut saw_hide = false;
        let t0 = Instant::now();
        while !saw_show {
            let raw = rx.recv_timeout(Duration::from_secs(3)).unwrap();
            let v: Value = serde_json::from_str(&raw).unwrap();
            if v["type"] == "byond_ad" && v["action"] == "show" {
                saw_show = true;
                assert!(ad_active.load(Ordering::Acquire));
                // Send early byond_ad_done immediately — Rust MUST NOT release before 1s!
                in_tx.send(InputCmd::Message(r#"{"type":"byond_ad_done"}"#.into())).unwrap();
            }
        }
        while !saw_hide {
            let raw = rx.recv_timeout(Duration::from_secs(4)).unwrap();
            let v: Value = serde_json::from_str(&raw).unwrap();
            if v["type"] == "byond_ad" && v["action"] == "hide" {
                saw_hide = true;
            }
        }
        assert!(
            t0.elapsed() >= Duration::from_millis(900),
            "early byond_ad_done must not bypass minimum countdown (elapsed={:?})",
            t0.elapsed()
        );
        assert!(!ad_active.load(Ordering::Acquire));

        let ready_wait = server.join().unwrap();
        assert!(ready_wait >= Duration::from_millis(800), "0x00b7 READY arrived too early: {ready_wait:?}");
        let _ = in_tx.send(InputCmd::Close);
        worker.join().unwrap();
    }

    #[test]
    fn bridge_view_compressor_16way_lru_reuses_slots_and_emits_poses_and_order_runs() {
        let caps = ViewWireCaps {
            compact_views: true,
            layer_cache: true,
            order_runs: true,
            pose_deltas: true,
        };
        let make_layers = |base: usize| -> Value {
            Value::Array(
                (0..12usize)
                    .map(|oi| json!({"i": "clothing.dmi", "s": format!("suit_{}", base + oi), "d": 2, "l": 4.0 + oi as f64 * 0.01}))
                    .collect(),
            )
        };
        let mut cached = CachedView::default();
        let mut comp = BridgeViewCompressor::default();

        // Tick 0: full view with 12 distinct overlay layers and 3 atoms.
        let mut full = json!({
            "t": "view", "cx": 50, "cy": 50, "rx": 7, "ry": 7,
            "atoms": [
                [100, 50, 50, 0, "floor", {"i": "turfs.dmi", "s": "floor", "d": 2, "p": -1, "l": 2.0}, 0],
                [1000, 50, 50, 2, "Crew", {"i": "human.dmi", "s": "body", "d": 2, "p": 0, "l": 4.0, "o": make_layers(0)}, 8],
                [2000, 51, 50, 1, "Item", {"i": "items.dmi", "s": "wrench", "d": 2, "p": 0, "l": 3.0}, 8]
            ],
            "screen": []
        });
        cached.update(&full);
        comp.compress(&mut full, Vec::new(), caps);
        assert_eq!(full["ac"], json!(1));
        let crew_full_app = &full["atoms"][1][5];
        assert!(crew_full_app.is_array() && crew_full_app.as_array().unwrap().len() == 3);
        let full_overlays = crew_full_app[1]["o"].as_array().unwrap();
        assert_eq!(full_overlays.len(), 12);
        assert!(
            full_overlays.iter().all(|entry| entry.is_array()),
            "first tick should define all 12 overlay layer slots"
        );

        // Tick 1: move Crew (pure pose delta) with identical atom_order -> pose delta + compact atom_runs!
        let mut delta = json!({
            "t": "view_delta", "cx": 50, "cy": 50, "rx": 7, "ry": 7,
            "atoms": [
                [1000, 51, 50, 2, "Crew", {"i": "human.dmi", "s": "body", "d": 2, "p": 0, "l": 4.0, "o": make_layers(0)}, 8]
            ],
            "atom_order": [100, 1000, 2000],
            "screen": [],
            "screen_order": []
        });
        let poses = collect_pose_deltas(Some(&cached), &delta);
        assert_eq!(poses.len(), 1, "pure position change should emit 1 pose delta");
        cached.update(&delta);
        comp.compress(&mut delta, poses, caps);
        assert_eq!(delta["poses"].as_array().map(Vec::len), Some(1));
        assert!(delta["atoms"].as_array().unwrap().is_empty());
        assert!(delta.get("atom_runs").is_some() && delta.get("atom_order").is_none());

        // Tick 2: Crew changes icon_state ("body_alt") while keeping the same 12 overlays -> all 12 overlay slots must hit as integer IDs!
        let mut turn = json!({
            "t": "view_delta", "cx": 50, "cy": 50, "rx": 7, "ry": 7,
            "atoms": [
                [1000, 51, 50, 2, "Crew", {"i": "human.dmi", "s": "body_alt", "d": 4, "p": 0, "l": 4.0, "o": make_layers(0)}, 8]
            ],
            "atom_order": [100, 1000, 2000],
            "screen": [],
            "screen_order": []
        });
        let poses2 = collect_pose_deltas(Some(&cached), &turn);
        cached.update(&turn);
        comp.compress(&mut turn, poses2, caps);
        let turn_overlays = turn["atoms"][0][5][1]["o"].as_array().unwrap();
        assert_eq!(turn_overlays.len(), 12);
        assert!(
            turn_overlays.iter().all(|entry| entry.is_u64()),
            "16-way layer cache must hit all 12 overlays as integer slot refs: {turn_overlays:?}"
        );
    }
}
