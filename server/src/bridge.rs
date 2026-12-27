//! Browser gateway to an original BYOND 516 server.
//!
//! One browser WebSocket session maps to one native DreamDaemon session. The
//! browser keeps dmrun's JSON protocol; this module translates the native
//! messages it can actually decode and never fabricates a view.
//!
//! Supported today:
//! - native text: type 0x0027 (incoming message) and 0x00a7 (targeted output)
//! - winset / browse / winget (0x00a8, 0x0084, 0x00a9)
//! - the login-critical config messages: 0x003b (config), 0x000e (resource
//!   list), 0x00cd (entry boundary, answered with 0x00b7), 0x0071 (self mob,
//!   answered with 0x000d + entry refresh), 0x008f keepalive probe
//! - browser Topic sends (type 0x0081), movement commands, and verb calls
//!   (type 0x0002) resolved against the server's 0x0011 verb table
//!
//! The 516 map decoder publishes turf, basic appearance, movable and camera
//! changes and ordered client.screen membership. Each session serves its own
//! preloaded DMI bundle and validated late DMI files to the browser.

mod click;
mod ddmi;
mod entry;
mod browser_resources;
pub(crate) mod http_preload;
mod view;
mod profiles;
mod resources;
mod static_cache;
pub use profiles::AuthMode;
pub(crate) use http_preload::parse_url as parse_preload_url;
pub(crate) use resources::validate_dmi;
use resources::{ResourceSession, TransferStep};
use profiles::{Credentials, HubCred, Lease};
use browser_resources::{BrowserResources, PushStep};
use static_cache::StaticCache;
use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

fn trace_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| crate::settings::env_var_os("DMRUN_BRIDGE_TRACE").is_some())
}


use serde_json::{json, Value};

use crate::byond_client::{
    encode_verb, le_u16, le_u32, parse_verb, read_cstring, NativeClient, NativeReader,
    NativeWriter, VerbArg, VerbInfo,
};
use crate::byond_media::{FlickTarget, SoundPacket, StatPanelState, NULL_SLOT};
use crate::net::{self, NetEvent, WsOut, CLOSE};

/// A stock login page skin is not available without a DM world, so the bridge
/// serves the browser an empty but valid skin. The browser falls back to its
/// built-in output pane.
const EMPTY_SKIN: &str = r#"{"windows":{},"macros":{},"fonts":[]}"#;
const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

type SharedBrowserResources = Arc<Mutex<BrowserResources>>;
#[derive(Clone)]
struct CacheSources {
    files: SharedBrowserResources,
    state: Arc<Mutex<NativeState>>,
}

type CacheSessions = Arc<Mutex<std::collections::HashMap<String, CacheSources>>>;

struct SessionCache {
    id: String,
    sessions: CacheSessions,
    files: SharedBrowserResources,
}

impl SessionCache {
    fn register(sessions: CacheSessions, id: String, state: Arc<Mutex<NativeState>>) -> io::Result<Self> {
        let files = Arc::new(Mutex::new(BrowserResources::new()?));
        sessions.lock().unwrap().insert(id.clone(), CacheSources { files: files.clone(), state });
        Ok(Self { id, sessions, files })
    }

    fn open(sessions: &CacheSessions, path: &str) -> io::Result<Option<net::CacheEntry>> {
        let Some((scope, alias)) = path.split_once('/') else {
            return Ok(None);
        };
        let Some(sources) = sessions.lock().unwrap().get(scope).cloned() else {
            return Ok(None);
        };
        if let Some(file) = sources.files.lock().unwrap().open(alias)? {
            return Ok(Some(net::CacheEntry::File(file)));
        }
        let Some(digits) = alias.strip_prefix("[0xc").and_then(|s| s.strip_suffix(']')) else { return Ok(None) };
        if digits.len() != 6 { return Ok(None); }
        let Ok(slot) = u32::from_str_radix(digits, 16) else { return Ok(None) };
        let state = sources.state.lock().unwrap();
        Ok(state.icons.as_ref().and_then(|icons| icons.local_path(slot)).map(net::CacheEntry::Icon))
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

/// Browser gateway configuration.
pub struct BridgeConfig {
    /// Original DreamDaemon game address, `host:port` (a `byond://` prefix is
    /// accepted).
    pub upstream: String,
    pub auth: AuthMode,
    /// Optional URL supplied by the gateway operator instead of the upstream.
    pub preload_rsc: Option<url::Url>,
    pub bind: std::net::IpAddr,
    /// Port serving the browser bundle and the WebSocket on the same port.
    pub http_port: u16,
    /// Separate WebSocket port when it differs from `http_port`.
    pub ws_port: u16,
}

/// Serve the browser client and bridge each tab to the native upstream.
///
/// Provisioned credentials can be active in at most one session. Guest and
/// named modes synthesize ephemeral credentials per tab.
pub fn run(config: BridgeConfig) -> anyhow::Result<()> {
    let credentials = Credentials::load(&config.auth)?;
    let packages = Arc::new(http_preload::Packages::default());
    let static_cache = StaticCache::for_upstream(&config.upstream).unwrap_or_else(|error| {
        eprintln!("[bridge] cannot open static resource cache: {error}");
        None
    });

    let (events_tx, events_rx) = channel::<NetEvent>();
    let next_conn = Arc::new(AtomicU64::new(1));
    let client_dir = net::client_dir();
    let resource_root = tempfile::tempdir()?;
    let caches = CacheSessions::default();
    let served = caches.clone();
    let status: net::ServerStatus = Arc::new(Mutex::new(json!({"name": config.upstream, "boot": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis() as u64}).to_string()));

    net::spawn_http(
        (config.bind, config.http_port).into(),
        client_dir,
        resource_root.path().to_owned(),
        net::CacheFiles::Gateway(Box::new(move |path| SessionCache::open(&served, path))),
        EMPTY_SKIN.to_string(),
        status,
        events_tx.clone(),
        next_conn.clone(),
        false,
        None, None,
    )?;
    if config.ws_port != config.http_port {
        net::spawn_ws((config.bind, config.ws_port).into(), events_tx.clone(), next_conn)?;
    }
    // Keep one sender alive for the lifetime of the event loop; the listeners
    // hold their own clones.
    let _events_tx = events_tx;

    enum Browser {
        Pending(WsOut, bool),
        Connected(Sender<InputCmd>),
    }
    let mut sessions = std::collections::HashMap::new();
    let connect = |out: WsOut, allow_deltas: bool, lease: Result<Lease, &'static str>| {
        match lease {
            Ok(lease) => {
                let (tx, rx) = channel();
                let upstream = config.upstream.clone();
                let root = resource_root.path().to_owned();
                let caches = caches.clone();
                let static_cache = static_cache.clone();
                let packages = packages.clone();
                let preload_rsc = config.preload_rsc.clone();
                let session_input = tx.clone();
                thread::spawn(move || session(upstream, lease, out, rx, session_input, root, allow_deltas, caches, static_cache, packages, preload_rsc));
                Some(Browser::Connected(tx))
            }
            Err(reason) => {
                let _ = out.send(json!({"t":"denied", "reason":reason}).to_string());
                let _ = out.send(CLOSE.to_string());
                None
            }
        }
    };
    for event in events_rx {
        match event {
            NetEvent::Connect { conn, out, login } => {
                let browser = match &credentials {
                    Credentials::Single(record) => connect(out, login.view_delta, record.claim()),
                    Credentials::Profiles(_) => {
                        let _ = out.send(json!({"t":"bridge_login"}).to_string());
                        Some(Browser::Pending(out, login.view_delta))
                    }
                    Credentials::Guest => connect(out, login.view_delta, Ok(Credentials::claim_guest())),
                    Credentials::Named => connect(out, login.view_delta, Ok(Credentials::claim_named(&login.key, &login.cid))),
                };
                if let Some(browser) = browser { sessions.insert(conn, browser); }
            }
            NetEvent::Input { conn, text } => {
                match sessions.get(&conn) {
                    Some(Browser::Connected(input)) => { let _ = input.send(InputCmd::Message(text)); }
                    Some(Browser::Pending(_, _)) => {
                        let message: Value = serde_json::from_str(&text).unwrap_or_default();
                        if message["t"] != "bridge_login" { continue; }
                        if let Some(Browser::Pending(out, allow_deltas)) = sessions.remove(&conn) {
                            let lease = credentials.claim_ticket(message["ticket"].as_str().unwrap_or(""));
                            if let Some(browser) = connect(out, allow_deltas, lease) { sessions.insert(conn, browser); }
                        }
                    }
                    None => {}
                }
            }
            NetEvent::Disconnect { conn } => {
                if let Some(Browser::Connected(input)) = sessions.remove(&conn) {
                    let _ = input.send(InputCmd::Close);
                }
            }
            NetEvent::Admission { .. } | NetEvent::CheckNativeLogin { .. } | NetEvent::NativeReady { .. } => {}
            NetEvent::Mapping { reply, .. } => {
                let _ = reply.send((503, json!({"ok": false, "error": "mapping bridge unavailable"})));
            }
            NetEvent::Topic { reply, .. } => {
                // The bridge does not expose a Topic listener; answer honestly
                // rather than leaving a caller parked.
                let _ = reply.send(crate::byond::TopicResult::Null);
            }
        }
    }
    Ok(())
}

enum InputCmd {
    Message(String),
    Close,
}

/// Both stock skin flag values can accompany inline DMF text.
fn custom_skin(body: &[u8]) -> Result<Option<&str>, &'static str> {
    if body.len() > crate::skin::MAX_SKIN_BYTES + 4 { return Err("native DMF exceeds size limit"); }
    let mut fields = body.splitn(3, |&b| b == 0);
    let text = fields.next().unwrap_or_default();
    fields.next().ok_or("invalid native DMF header")?;
    match fields.next() {
        Some([0, 0]) if text.is_empty() => Ok(None),
        Some([0 | 1, 0]) if !text.is_empty() => {
            std::str::from_utf8(text).map(Some).map_err(|_| "unsupported native DMF text encoding")
        }
        _ => Err("unsupported native DMF flags"),
    }
}

fn session(upstream: String, auth: Lease, out: WsOut, inputs: Receiver<InputCmd>, input_wakeup: Sender<InputCmd>, resource_root: PathBuf, allow_deltas: bool, caches: CacheSessions, static_cache: Option<StaticCache>, packages: Arc<http_preload::Packages>, preload_rsc: Option<url::Url>) {
    let hub_cred = auth.hub_cred().cloned();
    let client = match NativeClient::connect_and_login(&upstream, auth.bytes(), DEFAULT_CONNECT_TIMEOUT)
    {
        Ok(client) => client,
        Err(error) => {
            eprintln!("[bridge] {upstream}: {error:#}");
            notify(
                &out,
                &format!("cannot log in to native upstream {upstream}: {error:#}"),
            );
            drop(auth);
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
    icons.set_static_cache(static_cache);
    let state = Arc::new(Mutex::new(NativeState { map_version, wide_verbs, allow_deltas, icons: Some(icons),
        map: view::MapView::with_wide_verbs(wide_verbs),
        map_control: Some("mapwindow.map".into()), ..NativeState::default() }));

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

    let read_writer = writer.clone();
    let read_state = state.clone();
    let read_out = out.clone();
    let closing = Arc::new(AtomicBool::new(false));
    let preload = PreloadContext { packages, explicit_url: preload_rsc, peer, closing: closing.clone() };
    let _ = out.send(json!({"t":"cache_scope","id":cache.id}).to_string());
    let _ = out.send(json!({"t":"clock","wt":state.lock().unwrap().map.time_ds()}).to_string());
    let read_thread = thread::spawn(move || {
        let end = read_loop(reader, read_writer, read_state, read_out, cache, hub_cred, &preload);
        preload.closing.store(true, Ordering::Release);
        let _ = input_wakeup.send(InputCmd::Close);
        end
    });

    for input in inputs {
        if closing.load(Ordering::Acquire) {
            break;
        }
        let keep_going = match input {
            InputCmd::Message(raw) => handle_browser_message(&raw, &writer, &state, &out),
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
    let _ = out.send(CLOSE.to_string());
}

fn notify(out: &WsOut, message: &str) {
    eprintln!("[bridge] {message}");
    let _ = out.send(
        json!({ "t": "msg", "text": format!("native bridge: {message}") }).to_string(),
    );
}

#[derive(Clone)]
struct WingetQuery {
    controls: Vec<String>,
    props: Vec<String>,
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
    measure_queries: std::collections::BTreeSet<u32>,
    input_prompts: BTreeMap<u32, crate::byond_ui::Prompt>,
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
    fn set_icon_size(&mut self, body: &[u8]) {
        if let (Some(icons), Some(width), Some(height)) = (
            self.icons.as_mut(),
            le_u16(body),
            body.get(2..).and_then(le_u16),
        ) {
            icons.set_icon_size(width, height);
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
        let sl = message["sl"].as_str();
        let control = self.map_control.as_deref()?;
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
                Some(crate::byond_media::sound_to_json(pkt, file.map(str::to_owned)))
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

fn flush_cues(session: &mut NativeState, out: &WsOut) {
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
    out: WsOut,
    cache: SessionCache,
    hub_cred: Option<HubCred>,
    preload: &PreloadContext,
) -> Option<Value> {
    let ready_sent = Arc::new(AtomicBool::new(false));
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
    let mut deferred_ui = std::collections::VecDeque::<crate::byond_client::Frame>::new();
    let mut deferred_bytes = 0;

    let mut end = None;
    let mut certificate_sent = false;
    while !preload.closing.load(Ordering::Acquire) {
        let allow_media = !state.lock().unwrap().http_pending;
        let (request, awaiting_files, waiting_for_ui) = {
            let mut files = cache.files.lock().unwrap();
            let request = ready_sent.load(Ordering::Acquire).then(|| files.next_request_with_media(allow_media)).flatten();
            (request, !files.ready(), files.waiting_for_ui_files())
        };
        if let Some(slot) = request {
            if !request_asset(&writer, &out, slot) { break; }
        }
        let next = if waiting_for_ui { None } else { deferred_ui.pop_front() };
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
                if error.kind() == io::ErrorKind::UnexpectedEof {
                    let phase = if state.lock().unwrap().downloading {
                        " during resource preload"
                    } else if awaiting_files {
                        " during a resource transfer"
                    } else {
                        ""
                    };
                    notify(&out, &format!("the native upstream closed the connection{phase}"));
                } else {
                    notify(&out, &format!("native upstream read failed: {error}"));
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
                    let (kind, body) = crate::byond_ui::encode_display(&message).unwrap();
                    frame = crate::byond_client::Frame { kind, body };
                }
                Ok(Some(PushStep::Complete(None))) => continue,
                Err(error) => {
                    notify(&out, &format!("invalid native server-pushed file: {error}"));
                    break;
                }
            }
        }
        // A page can synchronously request its script or style as soon as
        // the browser receives it. Keep subsequent UI calls in wire order.
        if waiting_for_ui && matches!(frame.kind, 39 | 98 | 132 | 146 | 167 | 168 | 169 | 175) {
            deferred_bytes += frame.body.len();
            if deferred_bytes > 16 << 20 || deferred_ui.len() >= 1024 {
                notify(&out, "native UI exceeded its pending resource queue");
                break;
            }
            deferred_ui.push_back(frame);
            continue;
        }

        if is_view_frame(frame.kind) {
            let mut session = state.lock().unwrap();
            if session.map_version == 516 {
                if let Err(reason) = session.map.apply(frame.kind, &frame.body) {
                    if map_notices.insert((frame.kind, reason)) {
                        notify(&out, &format!("native map type {}: {reason}", frame.kind));
                    }
                }
                if !reader.buffered_kind().is_some_and(is_view_frame) {
                    publish_map(&mut session, &out, &mut map_notices, &cache.files);
                }
            } else if map_notices.insert((0, "version")) {
                notify(&out, "map decoding requires a 516 upstream");
            }
        }

        match frame.kind {
            0x000e => {
                if let Err(error) = cache.files.lock().unwrap().handle(frame.kind, &frame.body) {
                    notify(&out, &format!("invalid native browser resource table: {error}"));
                    break;
                }
                let mut session = state.lock().unwrap();
                if session.init_complete {
                    let (slots, reused) = match session.icons.as_mut().unwrap().announce_late(&frame.body) {
                        Ok(slots) => slots,
                        Err(error) => {
                            notify(&out, &format!("invalid late native resource table: {error}"));
                            break;
                        }
                    };
                    let mut new_icons = false;
                    let mut files = cache.files.lock().unwrap();
                    for slot in slots {
                        if session.icons.as_ref().unwrap().is_icon_slot(slot) {
                            new_icons = true;
                        } else if !session.demand_load {
                            files.queue_media(slot);
                        }
                    }
                    drop(files);
                    // Decode a new slot when the current view refers to it.
                    // Stock can announce other clients' generated icon IDs.
                    if reused || new_icons {
                        session.map.resources_changed();
                    }
                    if session.publish_completed_previews(&cache.files) || reused || new_icons {
                        publish_map(&mut session, &out, &mut map_notices, &cache.files);
                    }
                    flush_cues(&mut session, &out);
                    continue;
                }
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
                    thread::spawn(move || {
                        thread::sleep(READY_FALLBACK);
                        if !begin_preload(&state, &writer, &ready, &out, &files, &preload) {
                            if let Ok(w) = writer.lock() { w.shutdown(); }
                        }
                    });
                }
            }
            0x00cd => {
                if trace_enabled() { eprintln!("[bridge-trace] 0x00cd entry boundary"); }
                if !begin_preload(&state, &writer, &ready_sent, &out, &cache.files, preload) { break; }
            }
            0x0071 => {
                if trace_enabled() { eprintln!("[bridge-trace] 0x0071 self_ref={:?}", le_u32(&frame.body)); }
                // The client's own mob reference, plus a trailing flag byte.
                if let Some(value) = le_u32(&frame.body) {
                    if let Ok(mut state) = state.lock() {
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
                // movement mode in the extra word when present.
                if frame.body.len() >= 16 {
                    let flags = le_u32(&frame.body[12..]).unwrap_or(0);
                    let extra = if frame.body.len() >= 20 {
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
                        if frame.body.len() >= 20 {
                            state.movement_mode = ((extra >> 2) & 3) as u8;
                        }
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
                    if !reader.buffered_kind().is_some_and(is_view_frame) {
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
                    let skin = match crate::skin::parse(source) {
                        Ok(skin) => skin,
                        Err(reason) => {
                            notify(&out, reason);
                            continue;
                        }
                    };
                    {
                        let mut session = state.lock().unwrap();
                        session.map_control = crate::skin::default_map(&skin);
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
            0x0007 => {
                // Keepalive cadence: with no ping outstanding, an empty 0x0016
                // every 1000 frames.
                if !ping_outstanding && ping_count + 1 == 1000 {
                    ping_count = 0;
                    ping_outstanding = true;
                    if let Ok(mut writer) = writer.lock() {
                        let _ = writer.send(0x0016, &[]);
                    }
                } else {
                    ping_count = ping_count.wrapping_add(1);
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
                if verbs_changed && reader.buffered_kind() != Some(0x0011) {
                    let list: Vec<_> = session.verbs.values().map(|v| v.name.as_str()).collect();
                    let _ = out.send(json!({ "t":"verbs", "list":list }).to_string());
                    verbs_changed = false;
                }
            }
            crate::byond_ui::WORLD_REBOOT => {
                state.lock().unwrap().cues.clear();
                end = crate::byond_ui::decode_display(frame.kind, &frame.body);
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
                    entry.quit(&frame.body, &out);
                }
                break;
            }
            0x001c => {
                let certificate = hub_cred.as_ref().filter(|_| !certificate_sent).and_then(|cred| {
                    crate::byond_auth::request_certificate(
                        cred.key_id,
                        &cred.password_hash,
                        DEFAULT_CONNECT_TIMEOUT,
                    ).ok()
                });
                if preload.closing.load(Ordering::Acquire) {
                    break;
                }
                if let Some(cert_id) = certificate {
                    certificate_sent = true;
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
                    let _ = writer.send(crate::byond_client::QUIT, &[]);
                }
                break;
            }
            0x0036 => {}
            0x00a9 => {
                if let Some((id, query)) = parse_winget_query(&frame.body) {
                    if let Ok(mut state) = state.lock() {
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
            crate::byond_ui::MEASURE_TEXT => {
                if let Some((id, message)) = crate::byond_ui::decode_measure_text(&frame.body) {
                    let mut session = state.lock().unwrap();
                    if session.measure_queries.len() < 256 && session.measure_queries.insert(id) {
                        let _ = out.send(message.to_string());
                    }
                }
            }
            crate::byond_ui::INPUT | crate::byond_ui::ALERT => {
                if let Some((id, dialog, prompt)) = crate::byond_ui::decode_prompt(frame.kind, &frame.body) {
                    if matches!(dialog, crate::byond_ui::Prompt::List(_)) {
                        if list_queue.len() >= 64 { break; }
                        if list_queue.is_empty() {
                            if !send_native(&writer, &out, |w| w.send(100, &crate::byond_ui::list_query(id))) { break; }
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
                let Some(choices) = crate::byond_ui::list_choices(&frame.body) else { break };
                let (id, mut prompt) = list_queue.pop_front().unwrap();
                prompt["choices"] = json!(choices);
                if let Ok(mut state) = state.lock() {
                    state.input_prompts.insert(id, crate::byond_ui::Prompt::List(choices));
                }
                let _ = out.send(prompt.to_string());
                if let Some((next, _)) = list_queue.front() {
                    if !send_native(&writer, &out, |w| w.send(100, &crate::byond_ui::list_query(*next))) { break; }
                }
            }
            57 if frame.body.len() == 9 => {
                let id = le_u32(&frame.body[5..]).unwrap();
                if state.lock().is_ok_and(|mut state| state.resolving_lists.remove(&id)) {
                    let mut body = vec![0];
                    body.extend(&frame.body);
                    if !send_native(&writer, &out, |w| w.send(crate::byond_ui::INPUT, &body)) { break; }
                }
            }
            0x00fe => {
                let mut session = state.lock().unwrap();
                let preloaded = le_u32(&frame.body).and_then(|slot| {
                    let icons = session.icons.as_mut()?;
                    match icons.prepare_dynamic(slot) {
                        Ok(Some(_)) => Some((slot, icons.local_path(slot))),
                        Ok(None) => icons.browser_media_path(slot).map(|path| (slot, Some(path))),
                        Err(error) => {
                            if map_notices.insert((38, "unsupported dynamic icon")) {
                                notify(&out, &format!("cannot render preloaded native icon: {error}"));
                            }
                            Some((slot, None))
                        }
                    }
                });
                let mut files = cache.files.lock().unwrap();
                if let Some((slot, path)) = preloaded {
                    files.reuse_preloaded(slot, path);
                }
                if let Err(error) = files.handle(frame.kind, &frame.body) {
                    notify(&out, &format!("invalid native browser resource alias: {error}"));
                    break;
                }
                drop(files);
                if session.publish_completed_previews(&cache.files) {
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
                        let (media, png) = {
                            let mut files = cache.files.lock().unwrap();
                            (files.take_media(), files.take_png())
                        };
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
                        if let Some(browser_resources::MediaDownload { kind, id, sound_ext, file }) = media {
                            let mut session = state.lock().unwrap();
                            if kind == resources::SOUND {
                                match session.icons.as_mut().unwrap().install_live_sound(id, sound_ext, file) {
                                    Ok(path) => cache.files.lock().unwrap().publish_sound(id, path),
                                    Err(error) => {
                                        notify(&out, &format!("invalid live native sound: {error}"));
                                        break;
                                    }
                                }
                                flush_cues(&mut session, &out);
                                continue;
                            }
                            match session.icons.as_mut().unwrap().install_live_icon(kind, id, file) {
                                Ok(installed) => {
                                    if installed {
                                        session.map.resources_changed();
                                        if let Some(path) = session.icons.as_ref().unwrap().path_for_key((kind, id)) {
                                            cache.files.lock().unwrap().publish_preloaded(kind, id, path);
                                        }
                                    } else if kind == resources::DYNAMIC_ICON
                                        && session.icons.as_ref().unwrap().dynamic_icon_omitted(id)
                                        && map_notices.insert((38, "unsupported dynamic icon"))
                                    {
                                        notify(&out, "some generated icons use unsupported native operations or sources");
                                    }
                                    if session.publish_completed_previews(&cache.files) || installed {
                                        publish_map(&mut session, &out, &mut map_notices, &cache.files);
                                    }
                                }
                                Err(error) => {
                                    notify(&out, &format!("invalid live native icon: {error}"));
                                    break;
                                }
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
                    if !session.downloading {
                        if trace_enabled() { eprintln!("[bridge-trace] 0x009f ignored (downloading=false, len={})", frame.body.len()); }
                        continue;
                    }
                    let step = session.icons.as_mut().unwrap().receive(&frame.body);
                    if matches!(step, Ok(TransferStep::Complete)) { session.downloading = false; }
                    step
                };
                match step {
                    Ok(TransferStep::Ack(bytes)) => {
                        if !send_native(&writer, &out, |w| w.send(0x009f, &bytes)) { break; }
                    }
                    Ok(TransferStep::Complete) => {
                        let mut session = state.lock().unwrap();
                        session.map.resources_changed();
                        publish_map(&mut session, &out, &mut map_notices, &cache.files);
                        drop(session);
                        send_ready(&writer, &ready_sent);
                    }
                    Err(error) => {
                        notify(&out, &format!("invalid native resource transfer: {error}"));
                        break;
                    }
                }
            }
            0x0027 | crate::byond_ui::LINK | 0x00a7 | 0x00a8 | crate::byond_ui::WINCLONE | 0x0084 => {
                if let Some(message) = crate::byond_ui::decode_display(frame.kind, &frame.body) {
                    let _ = out.send(message.to_string());
                }
            }
            crate::byond_media::SOUND => {
                if let Some(pkt) = crate::byond_media::decode_sound(&frame.body) {
                    let mut session = state.lock().unwrap();
                    if pkt.status & SOUND_UPDATE == 0 && session.icons.as_ref().is_some_and(|icons| {
                        icons.is_sound_slot(pkt.slot) && icons.sound_path(pkt.slot).is_none()
                    }) {
                        cache.files.lock().unwrap().queue_media(pkt.slot);
                    }
                    session.cues.push(Cue::Sound(pkt), Instant::now());
                }
            }
            crate::byond_media::STATPANELS => {
                let mut session = state.lock().unwrap();
                let NativeState { map, stat_panels, .. } = &mut *session;
                if let Some(msg) = stat_panels.apply(&frame.body, |app_id| map.app_name(app_id)) {
                    let _ = out.send(msg.to_string());
                }
            }
            crate::byond_media::FLICK => {
                if let Some(target) = crate::byond_media::decode_flick(&frame.body) {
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

    if let Ok(writer) = writer.lock() {
        writer.shutdown();
    }
    end
}

fn begin_preload(state: &Arc<Mutex<NativeState>>, writer: &Arc<Mutex<NativeWriter>>, ready: &Arc<AtomicBool>, out: &WsOut, files: &SharedBrowserResources, preload: &PreloadContext) -> bool {
    if preload.closing.load(Ordering::Acquire) { return true; }
    let url;
    let request = {
        let mut state = state.lock().unwrap();
        if state.init_complete { return true; }
        state.init_complete = true;
        url = preload.explicit_url.clone().or_else(|| state.preload_url.clone());
        state.demand_load |= url.is_some();
        state.preload_url = url.clone();
        let request = if state.demand_load {
            state.icons.as_mut().unwrap().begin_on_demand().map(|()| None)
        } else {
            state.icons.as_mut().unwrap().request()
        };
        state.publish_completed_previews(files);
        state.downloading = matches!(request, Ok(Some(_)));
        request
    };
    match request {
        Ok(Some(mut slots)) => {
            if trace_enabled() { eprintln!("[bridge-trace] begin_preload: requesting {} slots via 0x003c", slots.len() / 4); }
            // Stock uses its individual-transfer handler for exactly one
            // index. Repeat that index to retain the bulk preload handshake.
            // The server deduplicates it when building the archive.
            if slots.len() == 4 {
                slots.extend_from_within(..);
            }
            send_native(writer, out, |w| w.send(0x003c, &slots))
        }
        Ok(None) => {
            if trace_enabled() { eprintln!("[bridge-trace] begin_preload: no preload slots, sending READY"); }
            if let Some(url) = url { start_http_preload(url, state, writer, ready, out, files, preload); }
            send_ready(writer, ready);
            true
        }
        Err(error) => { notify(out, &format!("cannot request native resources: {error}")); false }
    }
}

fn start_http_preload(url: url::Url, state: &Arc<Mutex<NativeState>>, writer: &Arc<Mutex<NativeWriter>>, ready: &Arc<AtomicBool>, out: &WsOut, files: &SharedBrowserResources, preload: &PreloadContext) {
    let Some(peer) = preload.peer else { return; };
    let (root, wanted, static_cache) = {
        let mut state = state.lock().unwrap();
        let plan = state.icons.as_ref().unwrap().http_plan();
        state.http_pending = !plan.1.is_empty();
        plan
    };
    if wanted.is_empty() { return; }
    let (state, writer, ready, out, files, preload) = (state.clone(), writer.clone(), ready.clone(), out.clone(), files.clone(), preload.clone());
    thread::spawn(move || {
        let result = (|| {
            if trace_enabled() { eprintln!("[bridge-trace] HTTP preload from {}", url.origin().ascii_serialization()); }
            let (package, bytes, reused) = preload.packages.get(&url, peer, preload.explicit_url.is_some(), &preload.closing)?;
            let imported = http_preload::Imported::read(package, bytes, &root, &wanted, &preload.closing)?;
            if trace_enabled() {
                eprintln!("[bridge-trace] HTTP preload: {bytes} archive bytes (reused={reused}), {} installed, {} unavailable in archive", imported.paths.len(), wanted.len() - imported.paths.len());
            }
            if let Some(cache) = static_cache {
                let mut buffer = Vec::new();
                for (&key, name) in &imported.paths {
                    if preload.closing.load(Ordering::Acquire) { break; }
                    let _ = cache.store(key, &imported.dir.path().join(name), &mut buffer);
                }
                let _ = cache.prune();
            }
            Ok::<_, anyhow::Error>(imported)
        })();
        if preload.closing.load(Ordering::Acquire) { return; }
        let mut session = state.lock().unwrap();
        if session.preload_url.as_ref() != Some(&url) { return; }
        session.http_pending = false;
        match result {
            Ok(imported) => {
                let keys: Vec<_> = imported.paths.keys().copied().collect();
                let icons = session.icons.as_mut().unwrap();
                if let Err(error) = icons.install_http(imported) {
                    notify(&out, &format!("cannot install HTTP preload resources: {error}"));
                }
                let mut files = files.lock().unwrap();
                for key @ (kind, id) in keys {
                    if let Some(path) = icons.path_for_key(key) {
                        files.publish_preloaded(kind, id, path);
                    }
                }
                session.map.resources_changed();
            }
            Err(error) => notify(&out, &format!("HTTP resource preload failed, fetching needed game assets via BYOND: {error}")),
        }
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

fn request_asset(writer: &Arc<Mutex<NativeWriter>>, out: &WsOut, slot: [u8; 4]) -> bool {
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

fn publish_map(session: &mut NativeState, out: &WsOut, notices: &mut std::collections::HashSet<(u16, &'static str)>, files: &Mutex<BrowserResources>) {
    session.publish_completed_previews(files);
    let icons = session.icons.as_ref();
    let entered = session.self_ref.is_some();
    let mut missing_icons = Vec::new();
    let mut missing = None;
    let mut msg = session.map.publish(session.allow_deltas, |slot| {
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
    if !missing_icons.is_empty() {
        missing_icons.sort_unstable();
        missing_icons.dedup();
        let mut files = files.lock().unwrap();
        let icons = session.icons.as_mut().unwrap();
        let mut rendered = false;
        for slot in missing_icons {
            if let Some((id, path)) = files.png_path(slot) {
                icons.register_png(id, path);
            }
            match icons.prepare_sprite(slot) {
                Ok(None) => files.queue_media(slot),
                Ok(Some(installed)) => rendered |= installed,
                Err(error) => {
                    if notices.insert((38, "unsupported sprite image")) {
                        notify(out, &format!("cannot render native sprite: {error}"));
                    }
                }
            }
        }
        let ids = icons.take_completed_previews();
        rendered |= !ids.is_empty();
        files.publish_previews(ids, icons);
        if rendered {
            session.map.resources_changed();
            // Send the follow-up against the actual first view below.
            if let Some(first) = msg.take() { let _ = out.send(first.to_string()); }
            msg = session.map.publish(session.allow_deltas, |slot| icons.icon_path(slot));
        }
    }
    if let Some(slot) = missing.filter(|_| notices.insert((38, "missing icon"))) {
        if trace_enabled() { eprintln!("[bridge-trace] missing visible DMI slot {slot:#x}"); }
        notify(out, "a visible appearance references a DMI that is not installed");
    }
    if let Some(msg) = msg { let _ = out.send(msg.to_string()); }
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
    Some((request, WingetQuery { controls, props }))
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
    out: &WsOut,
) -> bool {
    let message: Value = match serde_json::from_str(raw) {
        Ok(message) => message,
        Err(_) => return true,
    };
    match message["t"].as_str() {
        Some(kind @ ("click" | "dblclick" | "mouse_down" | "mouse_up" | "mouse_drag"
            | "mouse_drop" | "mouse_entered" | "mouse_exited" | "mouse_move" | "mouse_wheel"
            | "mousedown" | "mouseup" | "drag" | "drop" | "hover" | "exit")) => {
            let body = state.lock().ok().and_then(|mut session| session.mouse(kind, &message));
            body.is_none_or(|body| {
                send_native(writer, out, |w| w.send(crate::byond_client::CLIENT_CMD, &body))
            })
        }
        Some("statpanel" | "stat_tab") => {
            let body = message["name"].as_str()
                .and_then(|name| state.lock().ok()?.stat_panels.select_tab(name));
            body.is_none_or(|body| {
                send_native(writer, out, |w| w.send(crate::byond_media::STAT_TAB, &body))
            })
        }
        Some("stat_click") => {
            let body = message["id"].as_u64().and_then(|id| state.lock().ok()?.stat_click(id));
            body.is_none_or(|body| {
                send_native(writer, out, |w| w.send(crate::byond_client::CLIENT_CMD, &body))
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
            let Some(value) = message["value"].as_str() else { return true };
            let reply = state.lock().ok().and_then(|mut state| {
                let reply = state.input_prompts.get(&id)?.reply(id, value)?;
                if reply.0 == 99 {
                    if state.resolving_lists.len() >= 64 { return None; }
                    state.resolving_lists.insert(id);
                }
                state.input_prompts.remove(&id);
                Some(reply)
            });
            if let Some((kind, body)) = reply {
                return send_native(writer, out, |writer| writer.send(kind, &body));
            }
            true
        }
        Some("winget_reply") => {
            let Some(id) = message["id"].as_u64().and_then(|id| u32::try_from(id).ok()) else { return true };
            let Some(values) = message["values"].as_object() else { return true };
            if let Some(body) = values.get("size").and_then(Value::as_str)
                .and_then(|size| crate::byond_ui::encode_measure_text_reply(id, size))
            {
                if state.lock().unwrap().measure_queries.remove(&id) {
                    return send_native(writer, out, |writer| writer.send(crate::byond_ui::MEASURE_TEXT, &body));
                }
            }
            let query = state.lock().ok().and_then(|mut state| state.winget_queries.remove(&id));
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
            let (name, rest) = line.split_once(' ').unwrap_or((line, ""));
            let resolved = match state.lock() {
                Ok(state) => resolve_verb(&*state, name, rest.trim()),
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
    out: &WsOut,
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

/// Resolve a typed command against the advertised verb table.
///
/// Supports 0..=16 scalar arguments, and sources whose reference the bridge
/// knows: the client (ref 0) and the player's own mob (from 0x0071).
fn resolve_verb(state: &NativeState, name: &str, argument: &str) -> Result<Vec<u8>, String> {
    let verb = state
        .verbs
        .values()
        .find(|verb| {
            verb.name.eq_ignore_ascii_case(name)
                || verb.name.replace(' ', "-").eq_ignore_ascii_case(name)
        })
        .ok_or_else(|| format!("Invalid verb \"{name}\"."))?;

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
        1 => vec![argument_for(verb.args[0].type_mask, argument)?],
        count if count <= 16 => {
            let words = split_command_args(argument);
            if words.len() != count {
                return Err(format!(
                    "verb \"{}\" expects {count} arguments, got {}",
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

fn send_native<F>(writer: &Arc<Mutex<NativeWriter>>, out: &WsOut, send: F) -> bool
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
    use crate::byond_client::VerbArgSpec;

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
            let (bitmap, metadata) = dm::dmi::Metadata::from_file(&icons.rendered_preview(1).unwrap())?;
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
        let skin = crate::skin::parse(r#"window "menu"
    elem "status"
        type = INFO
        is-default = true"#).unwrap();
        let mut state = NativeState {
            stat_control: stat_control(&skin),
            ..NativeState::default()
        };
        let row = crate::byond_media::StatRow {
            label: "Item:".into(),
            value: crate::byond_media::StatValue::Atom { kind: 2, id: 17, serial: 2, app_id: 6 },
            index: 0,
        };
        let frame = crate::byond_media::encode_statpanels(&["Gear".into()], 0, &[row]);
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
        let out = WsOut::from_channel(tx);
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
        sound.write_all(include_bytes!("../../tests/native/protocol-probe/beep.wav")).unwrap();
        state.icons.as_mut().unwrap().install_live_sound(8, "wav", sound).unwrap();
        flush_cues(&mut state, &out);
        let cue: Value = serde_json::from_str(&rx.try_recv().unwrap()).unwrap();
        assert_eq!(cue["t"], "sound");
        assert_eq!(cue["file"], "session/sounds/00000008.wav");
        assert_eq!(cue["environment"], 3);
        assert!(rx.try_recv().is_err());

        let mut icon = tempfile::NamedTempFile::new().unwrap();
        icon.write_all(include_bytes!("../../tests/native/equipment.dmi")).unwrap();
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
        use crate::byond::runsub_encrypt;
        use crate::byond_client::encode_plain_frame;
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let root = tempfile::tempdir().unwrap();
        let credential = root.path().join("auth");
        std::fs::write(&credential, crate::byond_auth::encode_guest_auth([1; 16])).unwrap();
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
            (Some((crate::byond_ui::WORLD_REBOOT, &[])), Some(json!({"t":"reboot"}))),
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
                session(address, lease, WsOut::from_channel(tx), input, worker_wake, worker_root,
                    false, CacheSessions::default(), None, Arc::default(), None)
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
    fn reads_native_dmf_only_with_a_complete_custom_skin_header() {
        assert_eq!(custom_skin(b"window \"room\"\0Example.Game\0\x01\0"), Ok(Some("window \"room\"")));
        assert_eq!(custom_skin(b"\0\0\0\0"), Ok(None));
        assert_eq!(custom_skin(b"window \"room\"\0\0\0\0"), Ok(Some("window \"room\"")));
        for invalid in [&b"room\0hub\0"[..], b"room\0\0\x02\0", b"\xff\0hub\0\x01\0"] {
            assert!(custom_skin(invalid).is_err());
        }
    }


    #[test]
    fn bridge_dmf_and_winget_reject_malformed_lengths() {
        let skin = b"window \"main\"\0\0\x01\0";
        for end in 0..skin.len() {
            assert!(custom_skin(&skin[..end]).is_err());
        }
        let oversized = vec![0; crate::skin::MAX_SKIN_BYTES + 5];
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
        assert!(resolve_verb(&state, "two", "onlyone").is_err());
        assert_eq!(
            resolve_verb(&state, "two", "a b").unwrap(),
            vec![0x02, 0x00, 2, 0, 0x02, 3, 0, 0, 0, 2, 0x02, b'a', 0, 0x02, b'b', 0]
        );
    }
}
