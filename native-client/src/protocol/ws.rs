use crate::protocol::address::{ServerEndpoint, WsConnectOptions};
use crate::protocol::binary::{decode_dmrb_frame_shared, dmrb_inflated_len, is_dmrb_frame};
use crate::protocol::deflate::SyncDeflateDecoder;
use crate::protocol::delta::{DecodedView, ViewAppearances};
use crate::protocol::types::{
    ClientPacket, ContextMenuMsg, FlickMsg, MapCursorSpec, MeasureMsg, PromptMsg, RenderIconMsg,
    ServerPacket, SoundCue, StatPanel, WingetMsg, is_ui_bridge_packet,
};
use crate::ui::skin_controls::ClientSkinTree;
use futures_util::{SinkExt, StreamExt};
use parking_lot::RwLock;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::{Arc, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use url::Url;

/// Per-endpoint fallback registry remembering servers that hit a `DMRB` binary view decode
/// failure so automatic reconnects immediately negotiate JSON `view=delta` instead of
/// disconnect-looping on binary mode.
static DMRB_FALLBACK_ENDPOINTS: OnceLock<RwLock<HashSet<String>>> = OnceLock::new();

fn dmrb_fallback_store() -> &'static RwLock<HashSet<String>> {
    DMRB_FALLBACK_ENDPOINTS.get_or_init(|| RwLock::new(HashSet::new()))
}

fn dmrb_fallback_key(endpoint: &ServerEndpoint) -> String {
    endpoint.ws_base.trim().to_ascii_lowercase()
}

/// Returns `true` if a prior session on `endpoint` failed DMRB decoding and requested
/// automatic fallback to JSON `view=delta` on reconnect.
pub fn dmrb_fallback_active_for(endpoint: &ServerEndpoint) -> bool {
    dmrb_fallback_store()
        .read()
        .contains(&dmrb_fallback_key(endpoint))
}

/// Record that `endpoint` should fall back to JSON `view=delta` on subsequent reconnects.
pub fn mark_dmrb_fallback_for(endpoint: &ServerEndpoint) {
    dmrb_fallback_store()
        .write()
        .insert(dmrb_fallback_key(endpoint));
}

/// Clear any recorded DMRB-to-JSON fallback flag for `endpoint`.
pub fn clear_dmrb_fallback_for(endpoint: &ServerEndpoint) {
    dmrb_fallback_store()
        .write()
        .remove(&dmrb_fallback_key(endpoint));
}

/// Clear all recorded DMRB-to-JSON fallback flags (e.g. when the user explicitly toggles
/// binary view mode back on in Settings).
pub fn clear_all_dmrb_fallbacks() {
    dmrb_fallback_store().write().clear();
}

/// Maximum time to wait after WebSocket handshake for an already-in-flight `/skin` prefetch
/// before entering the WebSocket read/ping loop. Slow or flaky `/skin` requests continue in the
/// background with automatic retries so they never stall live frames, ping RTT, or UI panels.
const SKIN_PREFETCH_GRACE: Duration = Duration::from_millis(400);

/// Retry backoff delays for `GET /skin` (3 total attempts: immediate, +500 ms, +1500 ms).
const SKIN_RETRY_DELAYS_MS: [u64; 3] = [0, 500, 1500];

/// Per-attempt timeout for `GET /skin`.
const SKIN_ATTEMPT_TIMEOUT: Duration = Duration::from_secs(6);

struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Whether a `SessionEvent` should wake the desktop UI/render event loop immediately.
/// Excludes passive sidecar telemetry (`TrafficBytes`, `LatencyMs`, `PovKeyframe`, `ViewEdge`)
/// so only actionable updates (`View`, `Flick`, `Animate`, `Connected`, `Disconnected`, UI packets)
/// wake an idle loop.
fn should_wake_on_session_event(ev: &SessionEvent) -> bool {
    !matches!(
        ev,
        SessionEvent::TrafficBytes { .. }
            | SessionEvent::LatencyMs(_)
            | SessionEvent::PovKeyframe(_)
            | SessionEvent::ViewEdge { .. }
    )
}

#[derive(Clone)]
struct EventTx {
    tx: mpsc::Sender<(Instant, SessionEvent)>,
    wake_cb: Arc<RwLock<Option<Arc<dyn Fn() + Send + Sync>>>>,
}

impl EventTx {
    fn notify_wake(&self) {
        if let Some(cb) = self.wake_cb.read().as_ref().cloned() {
            cb();
        }
    }

    async fn send(
        &self,
        ev: SessionEvent,
    ) -> Result<(), mpsc::error::SendError<(Instant, SessionEvent)>> {
        let wake = should_wake_on_session_event(&ev);
        let res = self.tx.send((Instant::now(), ev)).await;
        if res.is_ok() && wake {
            self.notify_wake();
        }
        res
    }

    async fn send_at(
        &self,
        at: Instant,
        ev: SessionEvent,
    ) -> Result<(), mpsc::error::SendError<(Instant, SessionEvent)>> {
        let wake = should_wake_on_session_event(&ev);
        let res = self.tx.send((at, ev)).await;
        if res.is_ok() && wake {
            self.notify_wake();
        }
        res
    }
}

/// Spawn a background task that fetches `/skin` with automatic retries and emits
/// `SessionEvent::RawUiPacket({"t":"skin", ...})` + `SessionEvent::Skin` as soon as it succeeds.
/// Dropping the returned guard aborts any pending retry when the WebSocket session ends.
fn spawn_skin_fetch_task(
    endpoint: ServerEndpoint,
    skin_tree: Arc<RwLock<ClientSkinTree>>,
    ev_tx: EventTx,
    ready_tx: Option<tokio::sync::oneshot::Sender<()>>,
) -> AbortOnDrop {
    let handle = tokio::spawn(async move {
        let mut ready_tx = ready_tx;
        for (attempt, delay_ms) in SKIN_RETRY_DELAYS_MS.iter().copied().enumerate() {
            if delay_ms > 0 {
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            }
            let ep = endpoint.clone();
            let res = tokio::time::timeout(
                SKIN_ATTEMPT_TIMEOUT,
                tokio::task::spawn_blocking(move || {
                    crate::protocol::HttpClient::new().fetch_skin(&ep)
                }),
            )
            .await;
            match res {
                Ok(Ok(Ok(skin))) => {
                    if !skin.is_null() {
                        skin_tree.write().load_skin_json(&skin);
                        let _ = ev_tx.send(SessionEvent::RawUiPacket(serde_json::json!({
                            "t": "skin",
                            "skin": skin,
                        }))).await;
                        let _ = ev_tx.send(SessionEvent::Skin(skin)).await;
                    }
                    if let Some(tx) = ready_tx.take() {
                        let _ = tx.send(());
                    }
                    return;
                }
                Ok(Ok(Err(err))) => {
                    tracing::warn!(
                        attempt = attempt + 1,
                        max_attempts = SKIN_RETRY_DELAYS_MS.len(),
                        error = %err,
                        "GET /skin failed; will retry if attempts remain"
                    );
                }
                Ok(Err(join_err)) => {
                    tracing::warn!(
                        attempt = attempt + 1,
                        error = %join_err,
                        "GET /skin worker join error"
                    );
                }
                Err(_) => {
                    tracing::warn!(
                        attempt = attempt + 1,
                        max_attempts = SKIN_RETRY_DELAYS_MS.len(),
                        timeout_ms = SKIN_ATTEMPT_TIMEOUT.as_millis() as u64,
                        "GET /skin timed out; will retry if attempts remain"
                    );
                }
            }
        }
        if let Some(tx) = ready_tx.take() {
            let _ = tx.send(());
        }
    });
    AbortOnDrop(handle)
}

/// Truncate a WebSocket close reason to at most 110 Unicode scalar values and at most
/// 120 UTF-8 bytes (safely within RFC 6455's 123-byte close-reason payload ceiling).
fn truncate_close_reason(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars().take(110) {
        if out.len() + ch.len_utf8() > 120 {
            break;
        }
        out.push(ch);
    }
    out
}

/// Shared live viewport metrics used when automatically answering server `winget` queries.
#[derive(Debug, Clone, Copy)]
pub struct ViewportMetrics {
    pub map_width: u32,
    pub map_height: u32,
    pub window_width: u32,
    pub window_height: u32,
}

impl Default for ViewportMetrics {
    fn default() -> Self {
        Self {
            map_width: 960,
            map_height: 640,
            window_width: 1440,
            window_height: 900,
        }
    }
}

/// A bare legacy reboot is cold and stays on the shell's normal recovery path.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RebootNotice {
    pub warm: bool,
    pub previous_boot: Option<u64>,
    pub retry_after_ms: u64,
    pub jitter_ms: u64,
}
impl RebootNotice {
    fn parse(packet: &Value) -> Self {
        Self {
            warm: packet["warm"].as_bool().unwrap_or(false),
            previous_boot: packet["previous_boot"].as_u64(),
            retry_after_ms: packet["retry_after_ms"].as_u64().unwrap_or(40),
            jitter_ms: packet["jitter_ms"].as_u64().unwrap_or(0),
        }
    }

    pub fn delay(self, seed: u64) -> Duration {
        // Bound untrusted scheduling hints without altering the forwarded packet.
        Duration::from_millis(
            self.retry_after_ms.min(30_000) + seed % (self.jitter_ms.min(30_000) + 1),
        )
    }
}

/// High-level events pushed from the WebSocket task to the UI/render thread.
#[derive(Debug, Clone)]
pub enum SessionEvent {
    Connecting(String),
    Connected { url: String, compressed: bool },
    Disconnected(String),
    View(Arc<DecodedView>),
    /// Optional full frame immediately preceding its resolved View. Deltas
    /// are recorded after reconstruction to remain seekable after eviction.
    PovKeyframe(Arc<[u8]>),
    ChatOutput { control: Option<String>, text: String },
    Browse { options: String, html: String },
    BrowseRsc { name: String, url: Option<String>, data: Option<String> },
    CacheScope { id: String, world: bool },
    FontResource { file: String, name: String },
    Winset { control: String, params: String },
    Verbs(Vec<String>),
    StatPanels { active: Option<String>, panels: Vec<StatPanel> },
    Sound(SoundCue),
    Preload { file: String, keep_time: i32 },
    Skin(Value),
    Prompt(PromptMsg),
    Flick(FlickMsg),
    Animate(Value),
    Token { key: String, token: String },
    Denied { reason: String, message: Option<String> },
    Clock { wt: f64, tl: f64 },
    MapFormat(i32),
    Link(String),
    MapCursor(Option<MapCursorSpec>),
    ContextMenu(ContextMenuMsg),
    PopupMode { enabled: bool },
    Measure(MeasureMsg),
    SoundQuery { id: u64 },
    RenderIcon(RenderIconMsg),
    ReloadAssets { paths: Vec<String>, rev: u64 },
    ReloadSkin { rev: u64 },
    Ftp { url: String, name: String },
    Run { url: String, name: String },
    Winget(WingetMsg),
    /// Non-empty `edgeGuard` / `edgeForget` updates decoded from the latest view frame.
    ViewEdge {
        edge_guard: Vec<u64>,
        edge_forget: Vec<[i32; 2]>,
    },
    /// Verbatim raw JSON server packet for UI-domain tags (`skin`, `browse`, `browse_rsc`,
    /// `output`, `winset`, `winclone`, `winget`, `cache_scope`, `font_resource`, `statpanels`,
    /// `verbs`, `prompt`, `context_menu`, `popup_mode`, `map_cursor`, `link`, `ftp`, `run`,
    /// `render_icon`, `measure`, `reboot`, `replaced`, `chat`, etc.) so `app.rs` can forward
    /// directly to `UiBridgeHandle` with zero lossy re-serialization.
    RawUiPacket(Value),
    LatencyMs(f32),
    TrafficBytes { wire_bytes: usize, inflated_bytes: usize },
    Reboot(RebootNotice),
    Replaced,
}

/// Outbound commands sent from the UI/input loop to the live WebSocket session.
#[derive(Debug, Clone)]
pub enum SessionCommand {
    Send(ClientPacket),
    Disconnect,
}

/// Handle held by the UI thread to send commands and drain events without blocking.
pub struct WsHandle {
    tx: mpsc::Sender<SessionCommand>,
    capture: Arc<AtomicBool>,
    rx: mpsc::Receiver<(Instant, SessionEvent)>,
    viewport: Arc<RwLock<ViewportMetrics>>,
    skin_tree: Arc<RwLock<ClientSkinTree>>,
    binary_view_active: Arc<AtomicBool>,
    binary_view_requested: bool,
    dmrb_fallback_triggered: Arc<AtomicBool>,
    delegate_winget_to_ui: Arc<AtomicBool>,
    last_edges: Arc<RwLock<(Vec<u64>, Vec<[i32; 2]>)>>,
    wake_cb: Arc<RwLock<Option<Arc<dyn Fn() + Send + Sync>>>>,
}

impl WsHandle {
    /// Register a lightweight cross-thread callback invoked immediately whenever an actionable
    /// [`SessionEvent`] (such as [`SessionEvent::View`]) arrives, eliminating event-loop polling delay.
    pub fn set_wake_callback(&self, cb: Option<Arc<dyn Fn() + Send + Sync>>) {
        *self.wake_cb.write() = cb;
    }

    pub fn capture_pov(&self, enabled: bool) {
        self.capture.store(enabled, Ordering::Relaxed);
    }
    pub fn send(&self, packet: ClientPacket) {
        if let Err(mpsc::error::TrySendError::Full(_)) =
            self.tx.try_send(SessionCommand::Send(packet))
        {
            tracing::warn!("WebSocket outbound queue full");
        }
    }

    pub fn disconnect(&self) {
        let _ = self.tx.try_send(SessionCommand::Disconnect);
    }

    pub fn update_viewport(&self, metrics: ViewportMetrics) {
        *self.viewport.write() = metrics;
    }

    /// Delegate server `winget` queries to the UI shell (`SessionEvent::Winget` +
    /// `SessionEvent::RawUiPacket`) instead of auto-answering inside the WS task.
    pub fn set_delegate_winget_to_ui(&self, delegate: bool) {
        self.delegate_winget_to_ui.store(delegate, Ordering::Relaxed);
    }

    pub fn is_winget_delegated_to_ui(&self) -> bool {
        self.delegate_winget_to_ui.load(Ordering::Relaxed)
    }

    /// Latest `edgeGuard` atom IDs decoded from either JSON or DMRB view frames.
    pub fn last_edge_guard(&self) -> Vec<u64> {
        self.last_edges.read().0.clone()
    }

    /// Latest `edgeForget` tile coordinates decoded from either JSON or DMRB view frames.
    pub fn last_edge_forget(&self) -> Vec<[i32; 2]> {
        self.last_edges.read().1.clone()
    }

    /// Access the live `.dmf` skin control tree synchronized with server `skin`/`winclone`/`winset` packets.
    pub fn skin_tree(&self) -> Arc<RwLock<ClientSkinTree>> {
        Arc::clone(&self.skin_tree)
    }

    /// Returns `true` once the server has delivered at least one `DMRB` v1 binary view frame.
    pub fn binary_view_active(&self) -> bool {
        self.binary_view_active.load(Ordering::Relaxed)
    }

    /// Returns `true` if `?view=bin` opt-in negotiation was requested during WS upgrade.
    pub fn binary_view_requested(&self) -> bool {
        self.binary_view_requested
    }

    /// Returns `true` if this session encountered a `DMRB` decode error and signaled
    /// automatic fallback to JSON `view=delta` for subsequent reconnects.
    pub fn dmrb_fallback_triggered(&self) -> bool {
        self.dmrb_fallback_triggered.load(Ordering::Relaxed)
    }

    pub fn poll_events(&mut self) -> Vec<SessionEvent> {
        let mut events = Vec::new();
        while let Ok((_, ev)) = self.rx.try_recv() {
            events.push(ev);
        }
        events
    }

    /// Drain pending session events together with the monotonic [`Instant`] each WebSocket frame
    /// was received off the network (prior to decode and render-loop wakeup).
    pub fn poll_events_timed(&mut self) -> Vec<(Instant, SessionEvent)> {
        let mut events = Vec::new();
        while let Ok(item) = self.rx.try_recv() {
            events.push(item);
        }
        events
    }
}

/// Build the DMRun WebSocket upgrade URL with optional `?view=bin` opt-in negotiation.
///
/// When `prefer_binary_view` is `true` and `opts.view_delta` is enabled, replaces
/// `view=delta` with `view=bin` while preserving appearance/layer/order/pose/deflate
/// flags so servers that only understand JSON delta views can seamlessly fall back to
/// text / compressed-JSON frames.
pub fn build_ws_url(
    endpoint: &ServerEndpoint,
    opts: &WsConnectOptions,
    prefer_binary_view: bool,
) -> Result<Url, url::ParseError> {
    let mut url = endpoint.ws_url(opts)?;
    if prefer_binary_view && opts.view_delta {
        let existing: Vec<(String, String)> = url
            .query_pairs()
            .map(|(k, v)| {
                if k == "view" {
                    (k.into_owned(), "bin".to_string())
                } else {
                    (k.into_owned(), v.into_owned())
                }
            })
            .collect();
        url.set_query(None);
        {
            let mut q = url.query_pairs_mut();
            let mut has_view = false;
            for (k, v) in existing {
                if k == "view" {
                    has_view = true;
                }
                q.append_pair(&k, &v);
            }
            if !has_view {
                q.append_pair("view", "bin");
            }
            q.append_pair("view_fallback", "delta");
        }
    }
    if let Some(boot) = opts.rejoin_from {
        url.query_pairs_mut().append_pair("rejoin_from", &boot.to_string());
    }
    Ok(url)
}

/// Build the mandatory DMRun `winget_reply` values map, consulting both live viewport
/// metrics and the client-side `.dmf` `ClientSkinTree` while preserving `.dpi == "1"` and
/// `.hwmode == "true"` invariants.
pub fn answer_winget_with_skin(
    req: &WingetMsg,
    viewport: ViewportMetrics,
    skin: &ClientSkinTree,
) -> serde_json::Map<String, Value> {
    let mut values = serde_json::Map::new();
    for control in &req.controls {
        for prop in &req.props {
            let key = format!("{control}.{prop}");
            let ctrl = control.trim();
            let prop_lower = prop.trim().to_ascii_lowercase();
            let val = if ctrl.is_empty() && prop_lower == "dpi" {
                "1".to_string()
            } else if ctrl.is_empty() && prop_lower == "hwmode" {
                "true".to_string()
            } else if let Some(from_skin) = skin.winget_single(ctrl, &prop_lower) {
                // Keep live viewport size authoritative for primary map/main windows.
                let leaf = ctrl.to_ascii_lowercase();
                let leaf = leaf.rsplit('.').next().unwrap_or("");
                if matches!(prop_lower.as_str(), "size" | "inner-size" | "outer-size")
                    && matches!(
                        leaf,
                        "map"
                            | "mapwindow"
                            | "mainwindow"
                            | "split"
                            | "mainvsplit"
                            | "mainwindow_split"
                    )
                    && (from_skin.is_empty() || from_skin == "0x0")
                {
                    answer_winget_single(control, prop, viewport)
                } else {
                    from_skin
                }
            } else {
                answer_winget_single(control, prop, viewport)
            };
            values.insert(key, Value::String(val));
        }
    }
    values
}

/// Build the mandatory DMRun `winget_reply` values map.
///
/// Architectural invariant (Bug 1 / TGUI & DMRun compat):
/// - `!control && prop == "dpi"` ALWAYS replies `"1"`.
/// - `!control && prop == "hwmode"` ALWAYS replies `"true"`.
pub fn answer_winget(
    req: &WingetMsg,
    viewport: ViewportMetrics,
) -> serde_json::Map<String, Value> {
    let mut values = serde_json::Map::new();
    for control in &req.controls {
        for prop in &req.props {
            let key = format!("{control}.{prop}");
            let val = answer_winget_single(control, prop, viewport);
            values.insert(key, Value::String(val));
        }
    }
    values
}

pub fn answer_winget_single(control: &str, prop: &str, viewport: ViewportMetrics) -> String {
    let ctrl = control.trim();
    let prop_lower = prop.trim().to_ascii_lowercase();

    if ctrl.is_empty() && prop_lower == "dpi" {
        return "1".to_string();
    }
    if ctrl.is_empty() && prop_lower == "hwmode" {
        return "true".to_string();
    }

    let leaf = ctrl
        .to_ascii_lowercase()
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_string();

    match (leaf.as_str(), prop_lower.as_str()) {
        ("map" | "mapwindow", "size" | "inner-size" | "outer-size") => {
            format!("{}x{}", viewport.map_width, viewport.map_height)
        }
        (
            "mainwindow" | "split" | "mainvsplit" | "mainwindow_split" | "",
            "size" | "inner-size" | "outer-size",
        ) => {
            format!("{}x{}", viewport.window_width, viewport.window_height)
        }
        ("map" | "mapwindow", "right-click") => "false".to_string(),
        (_, "pos") => "0,0".to_string(),
        (_, "is-visible") => "true".to_string(),
        (_, "is-maximized") => "true".to_string(),
        (_, "is-minimized" | "is-fullscreen") => "false".to_string(),
        (_, "zoom" | "icon-size") => "0".to_string(),
        (_, "zoom-mode") => "normal".to_string(),
        _ => String::new(),
    }
}

/// Resolve whether to request `?view=bin` (`DMRB` v1 binary view protocol).
///
/// Honors `DMRUN_VIEW_BIN` (`0`/`false`/`off`/`no` disables, `1`/`true`/`on`/`yes` enables)
/// and otherwise returns `default_enabled`.
pub fn resolve_binary_view_preference(default_enabled: bool) -> bool {
    match std::env::var("DMRUN_VIEW_BIN") {
        Ok(v) => {
            let trimmed = v.trim();
            if trimmed == "0"
                || trimmed.eq_ignore_ascii_case("false")
                || trimmed.eq_ignore_ascii_case("off")
                || trimmed.eq_ignore_ascii_case("no")
            {
                false
            } else if trimmed == "1"
                || trimmed.eq_ignore_ascii_case("true")
                || trimmed.eq_ignore_ascii_case("on")
                || trimmed.eq_ignore_ascii_case("yes")
            {
                true
            } else {
                default_enabled
            }
        }
        Err(_) => default_enabled,
    }
}

/// Spawn a live DMRun WebSocket session on the given Tokio runtime handle.
///
/// Defaults to negotiating `?view=bin` (DMRB v1 binary view protocol) with automatic
/// seamless fallback to JSON `view`/`view_delta` when the server replies with JSON frames.
/// Set `DMRUN_VIEW_BIN=0` to explicitly force JSON delta views.
pub fn spawn_session(
    rt: &tokio::runtime::Handle,
    endpoint: ServerEndpoint,
    opts: WsConnectOptions,
) -> WsHandle {
    let prefer_bin = resolve_binary_view_preference(true);
    spawn_session_with_binary_opt_in(rt, endpoint, opts, prefer_bin)
}

/// Spawn a live DMRun WebSocket session with explicit `?view=bin` binary-view opt-in.
/// Automatically falls back to `?view=delta` JSON whenever the server replies with
/// text frames or raw-DEFLATE JSON frames.
pub fn spawn_session_with_binary_opt_in(
    rt: &tokio::runtime::Handle,
    endpoint: ServerEndpoint,
    opts: WsConnectOptions,
    prefer_binary_view: bool,
) -> WsHandle {
    let effective_prefer_bin = if prefer_binary_view && dmrb_fallback_active_for(&endpoint) {
        tracing::warn!(
            "Prior DMRB decode failure recorded for {}; automatically falling back to JSON view=delta",
            endpoint.ws_base
        );
        false
    } else {
        prefer_binary_view
    };

    let capture = Arc::new(AtomicBool::new(false));
    let capture_flag = capture.clone();
    let (cmd_tx, cmd_rx) = mpsc::channel(256);
    let (ev_tx, ev_rx) = mpsc::channel(256);
    let viewport = Arc::new(RwLock::new(ViewportMetrics::default()));
    let vp_clone = Arc::clone(&viewport);
    let skin_tree = Arc::new(RwLock::new(ClientSkinTree::new()));
    let skin_clone = Arc::clone(&skin_tree);
    let binary_view_active = Arc::new(AtomicBool::new(false));
    let bin_flag = Arc::clone(&binary_view_active);
    let dmrb_fallback_triggered = Arc::new(AtomicBool::new(false));
    let fallback_flag = Arc::clone(&dmrb_fallback_triggered);
    let delegate_winget_to_ui = Arc::new(AtomicBool::new(opts.delegate_winget_to_ui));
    let delegate_winget_clone = Arc::clone(&delegate_winget_to_ui);
    let last_edges: Arc<RwLock<(Vec<u64>, Vec<[i32; 2]>)>> =
        Arc::new(RwLock::new((Vec::new(), Vec::new())));
    let last_edges_clone = Arc::clone(&last_edges);
    let wake_cb: Arc<RwLock<Option<Arc<dyn Fn() + Send + Sync>>>> = Arc::new(RwLock::new(None));
    let wake_cb_clone = Arc::clone(&wake_cb);

    rt.spawn(async move {
        run_ws_loop(
            endpoint,
            opts,
            effective_prefer_bin,
            cmd_rx,
            EventTx {
                tx: ev_tx,
                wake_cb: wake_cb_clone,
            },
            vp_clone,
            skin_clone,
            bin_flag,
            fallback_flag,
            delegate_winget_clone,
            last_edges_clone,
            capture_flag,
        )
        .await;
    });

    WsHandle {
        tx: cmd_tx,
        capture,
        rx: ev_rx,
        viewport,
        skin_tree,
        binary_view_active,
        binary_view_requested: effective_prefer_bin,
        dmrb_fallback_triggered,
        delegate_winget_to_ui,
        last_edges,
        wake_cb,
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_ws_loop(
    endpoint: ServerEndpoint,
    opts: WsConnectOptions,
    prefer_binary_view: bool,
    mut cmd_rx: mpsc::Receiver<SessionCommand>,
    ev_tx: EventTx,
    viewport: Arc<RwLock<ViewportMetrics>>,
    skin_tree: Arc<RwLock<ClientSkinTree>>,
    binary_view_active: Arc<AtomicBool>,
    dmrb_fallback_triggered: Arc<AtomicBool>,
    delegate_winget_to_ui: Arc<AtomicBool>,
    last_edges: Arc<RwLock<(Vec<u64>, Vec<[i32; 2]>)>>,
    capture:Arc<AtomicBool>,
) {
    let url = match build_ws_url(&endpoint, &opts, prefer_binary_view) {
        Ok(u) => u,
        Err(e) => {
            let _ = ev_tx.send(SessionEvent::Disconnected(format!("Invalid WS URL: {e}"))).await;
            return;
        }
    };
    let url_str = url.to_string();
    let _ = ev_tx.send(SessionEvent::Connecting(url_str.clone())).await;

    // Direct `dmrun` servers serve parsed `.dmf` skins over HTTP `GET /skin` (matching
    // `client/src/main.ts`) rather than pushing `{"t":"skin"}` on WebSocket connect.
    // Kick off `/skin` concurrently with the WebSocket handshake so normal links pay 0 ms
    // extra latency, and slow/flaky links retry automatically in the background without ever
    // blocking the WS read/ping loop or permanently dropping the right-hand panel skin.
    let (skin_ready_tx, mut skin_ready_rx) = tokio::sync::oneshot::channel::<()>();
    let _skin_fetch_guard = spawn_skin_fetch_task(
        endpoint.clone(),
        Arc::clone(&skin_tree),
        ev_tx.clone(),
        Some(skin_ready_tx),
    );

    // Disable Nagle's algorithm (`TCP_NODELAY = true`) on the game WebSocket socket.
    // Without `TCP_NODELAY`, small upstream input packets (`KeyDown`/`KeyUp`/`Click`) can be
    // delayed waiting for an ACK of the previous unacknowledged segment, adding up to +1 full RTT
    // (~450 ms on high-latency links) to every movement or click burst.
    let connect_res = tokio::time::timeout(
        Duration::from_secs(15),
        tokio_tungstenite::connect_async_with_config(&url_str, None, true),
    )
    .await;

    let (ws_stream, _response) = match connect_res {
        Ok(Ok(pair)) => pair,
        Ok(Err(e)) => {
            let _ = ev_tx.send(SessionEvent::Disconnected(format!(
                "WebSocket connect failed: {e}"
            ))).await;
            return;
        }
        Err(_) => {
            let _ = ev_tx.send(SessionEvent::Disconnected(
                "WebSocket handshake timed out (15s)".to_string(),
            )).await;
            return;
        }
    };

    let _ = ev_tx.send(SessionEvent::Connected {
        url: url_str,
        compressed: opts.compress_deflate,
    }).await;

    // Allow a brief grace window for the already-in-flight `/skin` prefetch to beat initial
    // `browse()`/`winget` messages, then immediately enter the WS event loop regardless.
    let _ = tokio::time::timeout(SKIN_PREFETCH_GRACE, &mut skin_ready_rx).await;

    let mut _reload_skin_guard: Option<AbortOnDrop> = None;

    let (mut sink, mut stream) = ws_stream.split();
    let mut inflater = SyncDeflateDecoder::new();
    let mut appearances = ViewAppearances::new();
    let start_epoch = Instant::now();
    let mut last_rx = tokio::time::Instant::now();
    let mut ping_seq: u64 = 1;
    let mut ping_interval = tokio::time::interval(Duration::from_secs(3));
    ping_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    // Bound every write, including replies while the peer stops reading.
    macro_rules! send_or_disconnect {
        ($msg:expr) => {
            if !matches!(
                tokio::time::timeout(Duration::from_secs(4), sink.send($msg)).await,
                Ok(Ok(_))
            ) {
                let _ = ev_tx
                    .send(SessionEvent::Disconnected("Socket write closed".into()))
                    .await;
                break;
            }
        };
    }
    loop {
        tokio::select! {
            _ = ping_interval.tick() => {
                if last_rx.elapsed()>=Duration::from_secs(12){
                    let _=ev_tx.send(SessionEvent::Disconnected("Ping timeout".into())).await;
                    break;
                }
                let ts = start_epoch.elapsed().as_secs_f64() * 1000.0;
                let pkt = ClientPacket::Ping { id: ping_seq, ts };
                ping_seq += 1;
                if let Ok(json) = serde_json::to_string(&pkt) {
                    send_or_disconnect!(Message::Text(json.into()));
                }
            }
            cmd = cmd_rx.recv() => {
                let Some(cmd)=cmd else {break};
                match cmd {
                    SessionCommand::Disconnect => {
                        let _ = tokio::time::timeout(Duration::from_secs(1), sink.send(Message::Close(None))).await;
                        let _ = ev_tx.send(SessionEvent::Disconnected("Disconnected".into())).await;
                        break;
                    }
                    SessionCommand::Send(pkt) => {
                        if let Ok(json) = serde_json::to_string(&pkt) {
                            send_or_disconnect!(Message::Text(json.into()));
                        }
                    }
                }
            }
            maybe_msg = stream.next() => {
                last_rx=tokio::time::Instant::now();
                let recv_at = Instant::now();
                let Some(msg_res) = maybe_msg else {
                    let _ = ev_tx.send(SessionEvent::Disconnected("Server closed connection".into())).await;
                    break;
                };
                let msg = match msg_res {
                    Ok(m) => m,
                    Err(e) => {
                        let _ = ev_tx.send(SessionEvent::Disconnected(format!("Socket error: {e}"))).await;
                        break;
                    }
                };

                let (text, wire_bytes) = match msg {
                    Message::Text(t) => {
                        let s = t.to_string();
                        let len = s.len();
                        (s, len)
                    }
                    Message::Binary(bin) => {
                        let wire_len = bin.len();
                        // Direct `DMRB` v1 compact binary view frame (starts with `b"DMRB"`).
                        if is_dmrb_frame(&bin) {
                            match decode_dmrb_frame_shared(&bin, &mut appearances) {
                                Ok(view) => {
                                    binary_view_active.store(true, Ordering::Relaxed);
                                    let _ = ev_tx.send(SessionEvent::TrafficBytes {
                                        wire_bytes: wire_len,
                                        inflated_bytes: dmrb_inflated_len(&bin),
                                    }).await;
                                    if !view.is_delta && capture.load(Ordering::Relaxed){
                                        let _=ev_tx.send(SessionEvent::PovKeyframe(Arc::from(bin.as_ref()))).await;
                                    }
                                    let _ = ev_tx.send_at(recv_at, SessionEvent::View(view)).await;
                                    publish_view_edges(&appearances, &last_edges, &ev_tx).await;
                                    continue;
                                }
                                Err(e) => {
                                    tracing::error!("DMRB binary view decode error: {e}");
                                    mark_dmrb_fallback_for(&endpoint);
                                    dmrb_fallback_triggered.store(true, Ordering::Relaxed);
                                    let reason = truncate_close_reason(&format!("dmrb_decode: {e}"));
                                    send_or_disconnect!(Message::Close(Some(CloseFrame {
                                            code: CloseCode::Policy,
                                            reason: reason.into(),
                                        })));
                                    let _ = ev_tx.send(SessionEvent::Disconnected(format!(
                                        "Binary view state desync: {e}"
                                    ))).await;
                                    break;
                                }
                            }
                        }

                        match inflater.decode_frame_slice(&bin) {
                            Ok(bytes) => {
                                // Also support `DMRB` frames tunneled inside persistent DEFLATE stream.
                                if is_dmrb_frame(bytes) {
                                    match decode_dmrb_frame_shared(bytes, &mut appearances) {
                                        Ok(view) => {
                                            binary_view_active.store(true, Ordering::Relaxed);
                                            let inflated_len = bytes.len();
                                            let keyframe_bytes = if !view.is_delta
                                                && capture.load(Ordering::Relaxed)
                                            {
                                                Some(Arc::<[u8]>::from(bytes))
                                            } else {
                                                None
                                            };
                                            let _ = ev_tx.send(SessionEvent::TrafficBytes {
                                                wire_bytes: wire_len,
                                                inflated_bytes: inflated_len,
                                            }).await;
                                            if let Some(kf) = keyframe_bytes {
                                                let _ = ev_tx.send(SessionEvent::PovKeyframe(kf)).await;
                                            }
                                            let _ = ev_tx.send_at(recv_at, SessionEvent::View(view)).await;
                                            publish_view_edges(&appearances, &last_edges, &ev_tx).await;
                                            continue;
                                        }
                                        Err(e) => {
                                            tracing::error!("Deflated DMRB decode error: {e}");
                                            mark_dmrb_fallback_for(&endpoint);
                                            dmrb_fallback_triggered.store(true, Ordering::Relaxed);
                                            let reason =
                                                truncate_close_reason(&format!("dmrb_decode: {e}"));
                                            send_or_disconnect!(Message::Close(Some(CloseFrame {
                                                    code: CloseCode::Policy,
                                                    reason: reason.into(),
                                                })));
                                            let _ = ev_tx.send(SessionEvent::Disconnected(format!(
                                                "Deflated DMRB decode error: {e}"
                                            ))).await;
                                            break;
                                        }
                                    }
                                }
                                match std::str::from_utf8(bytes) {
                                    Ok(s) => (s.to_owned(), wire_len),
                                    Err(e) => {
                                        let _ = ev_tx.send(SessionEvent::Disconnected(format!(
                                            "Invalid UTF-8 in DEFLATE frame: {e}"
                                        ))).await;
                                        break;
                                    }
                                }
                            }
                            Err(e) => {
                                let _ = ev_tx.send(SessionEvent::Disconnected(format!(
                                    "DEFLATE decode error: {e}"
                                ))).await;
                                break;
                            }
                        }
                    }
                    Message::Ping(payload) => {
                        send_or_disconnect!(Message::Pong(payload));
                        continue;
                    }
                    Message::Pong(_) => continue,
                    Message::Close(frame) => {
                        let reason = frame
                            .map(|f| f.reason.to_string())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| "Connection closed by server".to_string());
                        let _ = ev_tx.send(SessionEvent::Disconnected(reason)).await;
                        break;
                    }
                    Message::Frame(_) => continue,
                };

                let _ = ev_tx.send(SessionEvent::TrafficBytes {
                    wire_bytes,
                    inflated_bytes: text.len(),
                }).await;

                let raw_val: Value = match serde_json::from_str(&text) {
                    Ok(v) => v,
                    Err(e) => {
                        tracing::warn!("Ignoring malformed server JSON: {e}");
                        continue;
                    }
                };

                let tag = raw_val.get("t").and_then(Value::as_str).unwrap_or("");
                let delegate_winget = delegate_winget_to_ui.load(Ordering::Relaxed);
                if is_ui_bridge_packet(&raw_val) && (tag != "winget" || delegate_winget) {
                    let _ = ev_tx.send(SessionEvent::RawUiPacket(raw_val.clone())).await;
                }

                let reboot = (tag == "reboot").then(|| RebootNotice::parse(&raw_val));
                let packet = ServerPacket::from_value(raw_val);

                match packet {
                    ServerPacket::RawView(raw) => match appearances.decode_view_json_shared(&raw) {
                        Ok(view) => {
                            let _ = ev_tx.send_at(recv_at, SessionEvent::View(view)).await;
                            publish_view_edges(&appearances, &last_edges, &ev_tx).await;
                        }
                        Err(e) => {
                            tracing::error!("View delta decode error: {e}");
                            let _ = ev_tx.send(SessionEvent::Disconnected(format!(
                                "View state desync: {e}"
                            ))).await;
                            break;
                        }
                    },
                    ServerPacket::Winget(req) => {
                        if delegate_winget {
                            let _ = ev_tx.send(SessionEvent::Winget(req)).await;
                        } else {
                            let vp = *viewport.read();
                            let values = {
                                let skin = skin_tree.read();
                                answer_winget_with_skin(&req, vp, &skin)
                            };
                            let reply = ClientPacket::WingetReply { id: req.id, values };
                            if let Ok(json) = serde_json::to_string(&reply) {
                                send_or_disconnect!(Message::Text(json.into()));
                            }
                        }
                    }
                    ServerPacket::Ping { id, ts } => {
                        let reply = ClientPacket::Pong { id, ts };
                        if let Ok(json) = serde_json::to_string(&reply) {
                            send_or_disconnect!(Message::Text(json.into()));
                        }
                    }
                    ServerPacket::Pong { ts, .. } => {
                        let now_ms = start_epoch.elapsed().as_secs_f64() * 1000.0;
                        let rtt = (now_ms - ts).max(0.0) as f32;
                        let _ = ev_tx.send(SessionEvent::LatencyMs(rtt)).await;
                    }
                    ServerPacket::ChatOutput { control, text } => {
                        let _ = ev_tx.send(SessionEvent::ChatOutput { control, text }).await;
                    }
                    ServerPacket::Browse { options, html } => {
                        let _ = ev_tx.send(SessionEvent::Browse { options, html }).await;
                    }
                    ServerPacket::BrowseRsc { name, url, data } => {
                        let _ = ev_tx.send(SessionEvent::BrowseRsc { name, url, data }).await;
                    }
                    ServerPacket::CacheScope { id, world } => {
                        let _ = ev_tx.send(SessionEvent::CacheScope { id, world }).await;
                    }
                    ServerPacket::FontResource { file, name } => {
                        let _ = ev_tx.send(SessionEvent::FontResource { file, name }).await;
                    }
                    ServerPacket::Winset { control, params } => {
                        skin_tree.write().winset(&control, &params);
                        let _ = ev_tx.send(SessionEvent::Winset { control, params }).await;
                    }
                    ServerPacket::Winclone { src, id } => {
                        skin_tree.write().winclone(&src, &id);
                        let _ = ev_tx.send(SessionEvent::Skin(serde_json::json!({
                            "t": "winclone",
                            "src": src,
                            "id": id
                        }))).await;
                    }
                    ServerPacket::Verbs(v) => {
                        let _ = ev_tx.send(SessionEvent::Verbs(v)).await;
                    }
                    ServerPacket::StatPanels { active, panels } => {
                        let _ = ev_tx.send(SessionEvent::StatPanels { active, panels }).await;
                    }
                    ServerPacket::Sound(s) => {
                        let _ = ev_tx.send(SessionEvent::Sound(s)).await;
                    }
                    ServerPacket::Preload { file, keep_time } => {
                        let _ = ev_tx.send(SessionEvent::Preload { file, keep_time }).await;
                    }
                    ServerPacket::Skin(s) => {
                        skin_tree.write().load_skin_json(&s);
                        let _ = ev_tx.send(SessionEvent::Skin(s)).await;
                    }
                    ServerPacket::Prompt(p) => {
                        let _ = ev_tx.send(SessionEvent::Prompt(p)).await;
                    }
                    ServerPacket::Flick(f) => {
                        let _ = ev_tx.send(SessionEvent::Flick(f)).await;
                    }
                    ServerPacket::Animate(a) => {
                        let _ = ev_tx.send(SessionEvent::Animate(a)).await;
                    }
                    ServerPacket::Token { key, token } => {
                        let _ = ev_tx.send(SessionEvent::Token { key, token }).await;
                    }
                    ServerPacket::Denied { reason, message } => {
                        let _ = ev_tx.send(SessionEvent::Denied { reason, message }).await;
                    }
                    ServerPacket::Clock { wt, tl } => {
                        let _ = ev_tx.send_at(recv_at, SessionEvent::Clock { wt, tl }).await;
                    }
                    ServerPacket::MapFormat { format } => {
                        let _ = ev_tx.send(SessionEvent::MapFormat(format)).await;
                    }
                    ServerPacket::Link(u) => {
                        let _ = ev_tx.send(SessionEvent::Link(u)).await;
                    }
                    ServerPacket::MapCursor(spec) => {
                        let _ = ev_tx.send(SessionEvent::MapCursor(spec)).await;
                    }
                    ServerPacket::ContextMenu(cm) => {
                        let _ = ev_tx.send(SessionEvent::ContextMenu(cm)).await;
                    }
                    ServerPacket::PopupMode { enabled } => {
                        let _ = ev_tx.send(SessionEvent::PopupMode { enabled }).await;
                    }
                    ServerPacket::Measure(m) => {
                        let _ = ev_tx.send(SessionEvent::Measure(m)).await;
                    }
                    ServerPacket::SoundQuery { id } => {
                        let _ = ev_tx.send(SessionEvent::SoundQuery { id }).await;
                    }
                    ServerPacket::RenderIcon(ri) => {
                        let _ = ev_tx.send(SessionEvent::RenderIcon(ri)).await;
                    }
                    ServerPacket::ReloadAssets { paths, rev } => {
                        let _ = ev_tx.send(SessionEvent::ReloadAssets { paths, rev }).await;
                    }
                    ServerPacket::ReloadSkin { rev } => {
                        let _ = ev_tx.send(SessionEvent::ReloadSkin { rev }).await;
                        _reload_skin_guard = Some(spawn_skin_fetch_task(
                            endpoint.clone(),
                            Arc::clone(&skin_tree),
                            ev_tx.clone(),
                            None,
                        ));
                    }
                    ServerPacket::Ftp { url, name } => {
                        let _ = ev_tx.send(SessionEvent::Ftp { url, name }).await;
                    }
                    ServerPacket::Run { url, name } => {
                        let _ = ev_tx.send(SessionEvent::Run { url, name }).await;
                    }
                    ServerPacket::Reboot => {
                        let _ = ev_tx.send(SessionEvent::Reboot(reboot.unwrap_or_default())).await;
                    }
                    ServerPacket::Replaced => {
                        let _ = ev_tx.send(SessionEvent::Replaced).await;
                        break;
                    }
                    ServerPacket::Stats(stats)=>{let _=ev_tx.send(SessionEvent::RawUiPacket(stats)).await;}
                    ServerPacket::Locale(_)
                    | ServerPacket::Unknown(_, _) => {}
                }
            }
        }
    }
}

async fn publish_view_edges(
    appearances: &ViewAppearances,
    last_edges: &Arc<RwLock<(Vec<u64>, Vec<[i32; 2]>)>>,
    ev_tx: &EventTx,
) {
    let eg = appearances.last_edge_guard().to_vec();
    let ef = appearances.last_edge_forget().to_vec();
    {
        let mut guard = last_edges.write();
        guard.0 = eg.clone();
        guard.1 = ef.clone();
    }
    if !eg.is_empty() || !ef.is_empty() {
        let _ = ev_tx.send(SessionEvent::ViewEdge {
            edge_guard: eg,
            edge_forget: ef,
        }).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn winget_split_controls_return_live_window_size_with_and_without_skin() {
        let viewport = ViewportMetrics {
            map_width: 820,
            map_height: 640,
            window_width: 1440,
            window_height: 900,
        };
        for ctrl in [
            "mainwindow.split",
            "split",
            "mainwindow.mainvsplit",
            "mainvsplit",
            "mainwindow.mainwindow_split",
            "mainwindow_split",
        ] {
            for prop in ["size", "inner-size", "outer-size"] {
                assert_eq!(
                    answer_winget_single(ctrl, prop, viewport),
                    "1440x900",
                    "ctrl={ctrl} prop={prop}"
                );
            }
        }

        let req = WingetMsg {
            id: 7,
            controls: vec![
                "mainwindow.split".into(),
                "split".into(),
                "mainwindow.mainvsplit".into(),
                "mainwindow_split".into(),
                "mapwindow".into(),
            ],
            props: vec!["size".into()],
        };
        let mut skin = ClientSkinTree::new();
        skin.load_skin_json(&serde_json::json!({
            "windows": {
                "mainwindow": {
                    "type": "MAIN",
                    "controls": [
                        { "id": "split", "type": "CHILD", "size": "0x0" },
                        { "id": "mainvsplit", "type": "CHILD" }
                    ]
                },
                "mapwindow": { "type": "MAIN" }
            }
        }));
        let vals = answer_winget_with_skin(&req, viewport, &skin);
        assert_eq!(vals.get("mainwindow.split.size").and_then(Value::as_str), Some("1440x900"));
        assert_eq!(vals.get("split.size").and_then(Value::as_str), Some("1440x900"));
        assert_eq!(vals.get("mainwindow.mainvsplit.size").and_then(Value::as_str), Some("1440x900"));
        assert_eq!(vals.get("mainwindow_split.size").and_then(Value::as_str), Some("1440x900"));
        assert_eq!(vals.get("mapwindow.size").and_then(Value::as_str), Some("820x640"));
    }

    #[test]
    fn reboot_legacy_cold_and_warm_query() {
        use serde_json::json;
        let legacy = RebootNotice::parse(&json!({"t":"reboot"}));
        assert!(!legacy.warm && legacy.previous_boot.is_none());
        let cold = RebootNotice::parse(&json!({"t":"reboot","warm":false,"previous_boot":12}));
        assert!(!cold.warm);
        let notice =
            RebootNotice::parse(&json!({"t":"reboot","warm":true,"previous_boot":u64::MAX,
            "retry_after_ms":40, "jitter_ms":250}));
        assert!(notice.warm);
        assert_eq!(notice.previous_boot, Some(u64::MAX));
        assert_eq!(notice.delay(0), Duration::from_millis(40));
        assert_eq!(notice.delay(250), Duration::from_millis(290));
        assert_eq!(
            notice.delay(u64::MAX).as_millis(),
            40 + (u64::MAX % 251) as u128
        );
        let crate::protocol::ParsedAddress::Dmrun(ep) =
            crate::protocol::parse_address("ws://localhost:7777/play/").unwrap()
        else {
            panic!()
        };
        for binary in [true, false] {
            let mut opts = WsConnectOptions::default();
            assert!(
                !build_ws_url(&ep, &opts, binary)
                    .unwrap()
                    .as_str()
                    .contains("rejoin_from")
            );
            opts.rejoin_from = notice.previous_boot;
            let url = build_ws_url(&ep, &opts, binary).unwrap();
            assert!(url.as_str().ends_with("&rejoin_from=18446744073709551615"));
            assert!(
                url.as_str()
                    .contains(if binary { "view=bin" } else { "view=delta" })
            );
        }
    }

    #[test]
    fn ws_session_surfaces_extended_packets_raw_ui_and_view_edges() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();

        rt.spawn(async move {
            let tcp = tokio::net::TcpListener::from_std(listener).unwrap();
            let (stream, _) = tcp.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            let server_msgs = [
                r#"{"t":"view","cx":10,"cy":20,"rx":7,"ry":7,"edgeGuard":[5,8],"edgeForget":[[1,2]],"atoms":[],"screen":[]}"#,
                r#"{"t":"link","url":"https://wiki.example.test"}"#,
                r#"{"t":"map_cursor","cursor":{"icon":"icons/cur.dmi","state":"aim","hotspotX":8,"hotspotY":8}}"#,
                r#"{"t":"popup_mode","enabled":true}"#,
                r#"{"t":"context_menu","request":3,"x":40,"y":50,"items":[{"id":7,"name":"Door","icon":null,"state":null,"verbs":[{"holder":7,"proc":"open","name":"Open","cat":"Object"}]}]}"#,
                r#"{"t":"measure","id":21,"text":"Hello","style":"font-size:8px","width":100}"#,
                r#"{"t":"soundquery","id":22}"#,
                r#"{"t":"render_icon","id":23,"app":{"i":"icons/obj/item.dmi","s":"wrench"}}"#,
                r#"{"t":"reload_assets","paths":["icons/obj/item.dmi"],"rev":4}"#,
                r#"{"t":"reload_skin","rev":5}"#,
                r#"{"t":"ftp","url":"/cache/s/a.txt","name":"a.txt"}"#,
                r#"{"t":"run","url":"/cache/s/b.html","name":"b.html"}"#,
                r#"{"t":"reboot","warm":true,"previous_boot":123,"retry_after_ms":40,"jitter_ms":250}"#,
                r#"{"t":"winget","id":24,"controls":["map"],"props":["size"]}"#,
            ];
            for m in server_msgs {
                let _ = ws.send(Message::Text(m.into())).await;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        });

        let ep = ServerEndpoint {
            http_base: "http://127.0.0.1:1/".to_string(),
            ws_base: format!("ws://127.0.0.1:{port}/"),
            ws_port_override: None,
            display_host: format!("127.0.0.1:{port}"),
            secure: false,
        };
        let opts = WsConnectOptions {
            compress_deflate: false,
            ..Default::default()
        };
        let mut handle = spawn_session_with_binary_opt_in(rt.handle(), ep, opts, false);
        handle.set_delegate_winget_to_ui(true);

        let mut events = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            events.extend(handle.poll_events());
            if events
                .iter()
                .any(|e| matches!(e, SessionEvent::Winget(w) if w.id == 24))
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }

        assert_eq!(handle.last_edge_guard(), vec![5, 8]);
        assert_eq!(handle.last_edge_forget(), vec![[1, 2]]);
        assert!(events.iter().any(|e| matches!(
            e,
            SessionEvent::ViewEdge { edge_guard, edge_forget }
            if edge_guard == &[5, 8] && edge_forget == &[[1, 2]]
        )));
        assert!(events.iter().any(|e| matches!(e, SessionEvent::Link(u) if u == "https://wiki.example.test")));
        assert!(events.iter().any(|e| matches!(
            e,
            SessionEvent::MapCursor(Some(c)) if c.icon == "icons/cur.dmi"
        )));
        assert!(events.iter().any(|e| matches!(e, SessionEvent::PopupMode { enabled: true })));
        assert!(events.iter().any(|e| matches!(e, SessionEvent::ContextMenu(c) if c.request == 3)));
        assert!(events.iter().any(|e| matches!(e, SessionEvent::Measure(m) if m.id == 21)));
        assert!(events.iter().any(|e| matches!(e, SessionEvent::SoundQuery { id: 22 })));
        assert!(events.iter().any(|e| matches!(e, SessionEvent::RenderIcon(r) if r.id == 23)));
        assert!(events.iter().any(|e| matches!(e, SessionEvent::ReloadAssets { rev: 4, .. })));
        assert!(events.iter().any(|e| matches!(e, SessionEvent::ReloadSkin { rev: 5 })));
        assert!(events.iter().any(|e| matches!(e, SessionEvent::Ftp { name, .. } if name == "a.txt")));
        assert!(events.iter().any(|e| matches!(e, SessionEvent::Run { name, .. } if name == "b.html")));
        assert!(events.iter().any(|e| matches!(e, SessionEvent::Winget(w) if w.id == 24)));

        assert!(events.iter().any(|e| matches!(
            e,
            SessionEvent::Reboot(RebootNotice {
                warm: true,
                previous_boot: Some(123),
                retry_after_ms: 40,
                jitter_ms: 250
            })
        )));
        assert!(events.iter().any(|e| matches!(e, SessionEvent::RawUiPacket(raw)
            if raw == &serde_json::json!({"t":"reboot","warm":true,"previous_boot":123,"retry_after_ms":40,"jitter_ms":250}))));
        let raw_tags: Vec<&str> = events
            .iter()
            .filter_map(|e| match e {
                SessionEvent::RawUiPacket(v) => v.get("t").and_then(Value::as_str),
                _ => None,
            })
            .collect();
        for expected in [
            "link",
            "map_cursor",
            "popup_mode",
            "context_menu",
            "measure",
            "render_icon",
            "reload_assets",
            "reload_skin",
            "ftp",
            "run",
            "winget",
        ] {
            assert!(
                raw_tags.contains(&expected),
                "expected RawUiPacket for '{expected}', got: {raw_tags:?}"
            );
        }
        handle.disconnect();
    }

    #[test]
    fn ws_session_requests_view_bin_and_handles_dmrb_and_json_fallback() {
        use crate::protocol::binary::{
            DmrbAppRef, DmrbAtomSpec, DmrbFrameSpec, encode_dmrb_frame,
        };
        use crate::protocol::App;

        let rt = tokio::runtime::Runtime::new().unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();

        let (uri_tx, uri_rx) = std::sync::mpsc::channel::<String>();
        rt.spawn(async move {
            let tcp = tokio::net::TcpListener::from_std(listener).unwrap();
            let (stream, _) = tcp.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_hdr_async(
                stream,
                |req: &tokio_tungstenite::tungstenite::handshake::server::Request,
                 resp: tokio_tungstenite::tungstenite::handshake::server::Response| {
                    let _ = uri_tx.send(req.uri().to_string());
                    Ok(resp)
                },
            )
            .await
            .unwrap();

            // Send a live DMRB v1 binary full frame first, then a JSON fallback view frame.
            let spec = DmrbFrameSpec {
                is_delta: false,
                pipeline: true,
                cx: 12,
                cy: 34,
                cz: Some(1),
                rx: 7,
                ry: 7,
                wt: Some(10.0),
                tl: 0.5,
                mob_id: Some(77),
                eye_id: Some(77),
                atoms: vec![DmrbAtomSpec {
                    id: 77,
                    x: 12,
                    y: 34,
                    rank: 2,
                    name: "Tester".into(),
                    app: DmrbAppRef::Inline(App {
                        i: Some("icons/mob.dmi".into()),
                        s: Some("idle".into()),
                        ..Default::default()
                    }),
                    glide: None,
                    loc: None,
                    anchor_x: None,
                    anchor_y: None,
                    loc_mouse: None,
                    loc_plane: None,
                }],
                ..Default::default()
            };
            let pkt = encode_dmrb_frame(&spec, false).unwrap();
            let _ = ws.send(Message::Binary(pkt.into())).await;
            let _ = ws
                .send(Message::Text(
                    r#"{"t":"view","cx":15,"cy":35,"rx":7,"ry":7,"atoms":[],"screen":[]}"#.into(),
                ))
                .await;
            tokio::time::sleep(Duration::from_millis(200)).await;
        });

        let ep = ServerEndpoint {
            http_base: "http://127.0.0.1:1/".to_string(),
            ws_base: format!("ws://127.0.0.1:{port}/"),
            ws_port_override: None,
            display_host: format!("127.0.0.1:{port}"),
            secure: false,
        };
        let opts = WsConnectOptions {
            compress_deflate: false,
            ..Default::default()
        };
        let url = build_ws_url(&ep, &opts, true).unwrap();
        let q = url.query().unwrap_or("");
        assert!(q.contains("view=bin"), "expected view=bin in {q}");
        assert!(q.contains("view_fallback=delta"), "expected view_fallback=delta in {q}");

        let mut handle = spawn_session_with_binary_opt_in(rt.handle(), ep, opts, true);
        assert!(handle.binary_view_requested());

        let mut views = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && views.len() < 2 {
            for ev in handle.poll_events() {
                if let SessionEvent::View(v) = ev {
                    views.push(v);
                }
            }
            std::thread::sleep(Duration::from_millis(15));
        }

        let seen_uri = uri_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(seen_uri.contains("view=bin"), "server received URI: {seen_uri}");
        assert!(handle.binary_view_active());
        assert_eq!(views.len(), 2);
        assert_eq!(views[0].cx, 12);
        assert_eq!(views[0].mob_id, Some(77));
        assert_eq!(views[0].atoms.len(), 1);
        assert_eq!(views[1].cx, 15);
        handle.disconnect();
    }

    #[test]
    fn dmrb_decode_error_sends_policy_close_reason_and_auto_falls_back_to_json_delta() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();

        let (uri_tx, uri_rx) = std::sync::mpsc::channel::<String>();
        let (close_tx, close_rx) = std::sync::mpsc::channel::<(CloseCode, String)>();

        rt.spawn(async move {
            let tcp = tokio::net::TcpListener::from_std(listener).unwrap();

            // Connection 1: server accepts ?view=bin, sends a corrupt DMRB frame, and captures
            // the client's WebSocket CloseFrame with CloseCode::Policy + "dmrb_decode: ..." reason.
            {
                let (stream, _) = tcp.accept().await.unwrap();
                let u_tx = uri_tx.clone();
                let mut ws = tokio_tungstenite::accept_hdr_async(
                    stream,
                    |req: &tokio_tungstenite::tungstenite::handshake::server::Request,
                     resp: tokio_tungstenite::tungstenite::handshake::server::Response| {
                        let _ = u_tx.send(req.uri().to_string());
                        Ok(resp)
                    },
                )
                .await
                .unwrap();

                // Corrupt DMRB frame (valid magic + wrong version 99 -> decode_dmrb_frame Err)
                let mut bad_dmrb = vec![0u8; 40];
                bad_dmrb[0..4].copy_from_slice(b"DMRB");
                bad_dmrb[4] = 99;
                let _ = ws.send(Message::Binary(bad_dmrb.into())).await;

                while let Some(Ok(msg)) = ws.next().await {
                    if let Message::Close(Some(frame)) = msg {
                        let _ = close_tx.send((frame.code, frame.reason.to_string()));
                        break;
                    }
                }
            }

            // Connection 2: client reconnects with prefer_binary_view=true, must automatically
            // downgrade to JSON `view=delta` instead of disconnect-looping on `view=bin`!
            {
                let (stream, _) = tcp.accept().await.unwrap();
                let u_tx = uri_tx.clone();
                let mut ws = tokio_tungstenite::accept_hdr_async(
                    stream,
                    |req: &tokio_tungstenite::tungstenite::handshake::server::Request,
                     resp: tokio_tungstenite::tungstenite::handshake::server::Response| {
                        let _ = u_tx.send(req.uri().to_string());
                        Ok(resp)
                    },
                )
                .await
                .unwrap();
                let _ = ws
                    .send(Message::Text(
                        r#"{"t":"view","cx":42,"cy":24,"rx":7,"ry":7,"atoms":[],"screen":[]}"#
                            .into(),
                    ))
                    .await;
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        });

        let ep = ServerEndpoint {
            http_base: "http://127.0.0.1:1/".to_string(),
            ws_base: format!("ws://127.0.0.1:{port}/"),
            ws_port_override: None,
            display_host: format!("127.0.0.1:{port}"),
            secure: false,
        };
        clear_dmrb_fallback_for(&ep);
        let opts = WsConnectOptions {
            compress_deflate: false,
            ..Default::default()
        };

        // 1. Initial connection requests `view=bin` and hits corrupt DMRB frame.
        let mut h1 = spawn_session_with_binary_opt_in(rt.handle(), ep.clone(), opts.clone(), true);
        assert!(h1.binary_view_requested());

        let mut disconnected = false;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !disconnected {
            for ev in h1.poll_events() {
                if matches!(ev, SessionEvent::Disconnected(_)) {
                    disconnected = true;
                }
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(disconnected, "corrupt DMRB frame must disconnect session");
        assert!(h1.dmrb_fallback_triggered());
        assert!(dmrb_fallback_active_for(&ep));

        let uri1 = uri_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(uri1.contains("view=bin"), "first connect should try view=bin: {uri1}");

        let (close_code, close_reason) = close_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(close_code, CloseCode::Policy);
        assert!(
            close_reason.starts_with("dmrb_decode: "),
            "expected dmrb_decode close reason, got: {close_reason:?}"
        );
        assert!(close_reason.len() <= 120);

        // 2. Automatic reconnect (still passing `prefer_binary_view = true`) must fall back to JSON `view=delta`!
        let mut h2 = spawn_session_with_binary_opt_in(rt.handle(), ep.clone(), opts, true);
        assert!(
            !h2.binary_view_requested(),
            "reconnect after DMRB decode error must fall back to JSON view=delta"
        );
        let mut got_json_view = false;
        let deadline2 = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline2 && !got_json_view {
            for ev in h2.poll_events() {
                if let SessionEvent::View(v) = ev {
                    if v.cx == 42 && v.cy == 24 {
                        got_json_view = true;
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(got_json_view, "fallback JSON view=delta session must receive views cleanly");
        let uri2 = uri_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(
            uri2.contains("view=delta") && !uri2.contains("view=bin"),
            "reconnect URI must use JSON view=delta, got: {uri2}"
        );

        h2.disconnect();
        clear_dmrb_fallback_for(&ep);
    }

    #[test]
    fn slow_skin_endpoint_never_blocks_ws_ping_or_events_and_still_delivers_skin() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let rt = tokio::runtime::Runtime::new().unwrap();
        let ws_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let ws_port = ws_listener.local_addr().unwrap().port();
        ws_listener.set_nonblocking(true).unwrap();

        let http_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let http_port = http_listener.local_addr().unwrap().port();
        http_listener.set_nonblocking(true).unwrap();

        rt.spawn(async move {
            let tcp = tokio::net::TcpListener::from_std(http_listener).unwrap();
            if let Ok((mut stream, _)) = tcp.accept().await {
                let mut req_buf = [0u8; 1024];
                let _ = stream.read(&mut req_buf).await;
                // Stall /skin far beyond the 400 ms grace window (1.1 s).
                tokio::time::sleep(Duration::from_millis(1100)).await;
                let body = r#"{"windows":{"mainwindow":{"type":"MAIN"}}}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            }
        });

        rt.spawn(async move {
            let tcp = tokio::net::TcpListener::from_std(ws_listener).unwrap();
            if let Ok((stream, _)) = tcp.accept().await {
                if let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await {
                    let _ = ws
                        .send(Message::Text(
                            r#"{"t":"view","cx":7,"cy":8,"rx":5,"ry":5,"atoms":[],"screen":[]}"#
                                .into(),
                        ))
                        .await;
                    while let Some(Ok(msg)) = ws.next().await {
                        if let Message::Text(txt) = msg {
                            if let Ok(v) = serde_json::from_str::<Value>(&txt) {
                                if v.get("t").and_then(Value::as_str) == Some("ping") {
                                    let id = v.get("id").and_then(Value::as_u64).unwrap_or(0);
                                    let ts = v.get("ts").and_then(Value::as_f64).unwrap_or(0.0);
                                    let _ = ws
                                        .send(Message::Text(
                                            serde_json::json!({"t": "pong", "id": id, "ts": ts})
                                                .to_string()
                                                .into(),
                                        ))
                                        .await;
                                }
                            }
                        }
                    }
                }
            }
        });

        let ep = ServerEndpoint {
            http_base: format!("http://127.0.0.1:{http_port}/"),
            ws_base: format!("ws://127.0.0.1:{ws_port}/"),
            ws_port_override: None,
            display_host: "slow-skin-test".into(),
            secure: false,
        };
        let opts = WsConnectOptions {
            view_delta: true,
            compress_deflate: false,
            ..WsConnectOptions::default()
        };

        let start = Instant::now();
        let mut handle = spawn_session(rt.handle(), ep, opts);
        let mut view_arrived_at: Option<Duration> = None;
        let mut skin_arrived = false;
        let mut raw_skin_arrived = false;
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline && !(view_arrived_at.is_some() && skin_arrived && raw_skin_arrived) {
            for ev in handle.poll_events() {
                match ev {
                    SessionEvent::View(v) if v.cx == 7 && v.cy == 8 => {
                        if view_arrived_at.is_none() {
                            view_arrived_at = Some(start.elapsed());
                        }
                    }
                    SessionEvent::Skin(s) => {
                        if s.pointer("/windows/mainwindow/type").and_then(Value::as_str) == Some("MAIN") {
                            skin_arrived = true;
                        }
                    }
                    SessionEvent::RawUiPacket(p) => {
                        if p.get("t").and_then(Value::as_str) == Some("skin") {
                            raw_skin_arrived = true;
                        }
                    }
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(15));
        }

        let view_ms = view_arrived_at
            .expect("WS view packet must arrive promptly even when /skin is slow")
            .as_millis();
        assert!(
            view_ms < 950,
            "WS view packet should arrive after at most the 400 ms grace period, not wait 1100 ms for /skin (got {view_ms} ms)"
        );
        assert!(skin_arrived, "slow /skin must still be delivered asynchronously");
        assert!(raw_skin_arrived, "slow /skin must also notify the WebView UI bridge");
        handle.disconnect();
    }

    #[test]
    fn flaky_skin_endpoint_retries_automatically_and_recovers_skin() {
        use std::sync::atomic::AtomicUsize;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let rt = tokio::runtime::Runtime::new().unwrap();
        let ws_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let ws_port = ws_listener.local_addr().unwrap().port();
        ws_listener.set_nonblocking(true).unwrap();

        let http_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let http_port = http_listener.local_addr().unwrap().port();
        http_listener.set_nonblocking(true).unwrap();

        let skin_hits = Arc::new(AtomicUsize::new(0));
        let skin_hits_srv = Arc::clone(&skin_hits);
        rt.spawn(async move {
            let tcp = tokio::net::TcpListener::from_std(http_listener).unwrap();
            for _ in 0..4 {
                let Ok((mut stream, _)) = tcp.accept().await else {
                    break;
                };
                let mut req_buf = [0u8; 1024];
                let _ = stream.read(&mut req_buf).await;
                let n_hit = skin_hits_srv.fetch_add(1, Ordering::SeqCst);
                if n_hit == 0 {
                    let resp = "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes()).await;
                } else {
                    let body = r#"{"windows":{"mainwindow":{"type":"MAIN","title":"Recovered"}}}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                }
                let _ = stream.shutdown().await;
            }
        });

        rt.spawn(async move {
            let tcp = tokio::net::TcpListener::from_std(ws_listener).unwrap();
            if let Ok((stream, _)) = tcp.accept().await {
                if let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await {
                    let _ = ws
                        .send(Message::Text(
                            r#"{"t":"view","cx":1,"cy":2,"rx":5,"ry":5,"atoms":[],"screen":[]}"#
                                .into(),
                        ))
                        .await;
                    while let Some(Ok(_)) = ws.next().await {}
                }
            }
        });

        let ep = ServerEndpoint {
            http_base: format!("http://127.0.0.1:{http_port}/"),
            ws_base: format!("ws://127.0.0.1:{ws_port}/"),
            ws_port_override: None,
            display_host: "flaky-skin-test".into(),
            secure: false,
        };
        let opts = WsConnectOptions {
            view_delta: true,
            compress_deflate: false,
            ..WsConnectOptions::default()
        };

        let mut handle = spawn_session(rt.handle(), ep, opts);
        let mut recovered_title: Option<String> = None;
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline && recovered_title.is_none() {
            for ev in handle.poll_events() {
                if let SessionEvent::Skin(s) = ev {
                    if let Some(t) = s.pointer("/windows/mainwindow/title").and_then(Value::as_str) {
                        recovered_title = Some(t.to_string());
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(15));
        }

        assert_eq!(recovered_title.as_deref(), Some("Recovered"));
        assert!(
            skin_hits.load(Ordering::SeqCst) >= 2,
            "expected at least 2 /skin attempts (initial 503 + retry)"
        );
        handle.disconnect();
    }

    #[test]
    fn build_ws_url_and_sight_packet_reflect_fog_of_war_state() {
        let ep = ServerEndpoint {
            http_base: "http://127.0.0.1:8380/".into(),
            ws_base: "ws://127.0.0.1:8380/".into(),
            ws_port_override: None,
            display_host: "127.0.0.1:8380".into(),
            secure: false,
        };
        let off_opts = WsConnectOptions {
            sight_shade: false,
            ..WsConnectOptions::default()
        };
        let url_off = build_ws_url(&ep, &off_opts, true).unwrap();
        assert!(!url_off.as_str().contains("sight=shade"));
        assert!(url_off.as_str().contains("sight_turf=1"));
        assert!(url_off.as_str().contains("view=bin"));

        let on_opts = WsConnectOptions {
            sight_shade: true,
            ..WsConnectOptions::default()
        };
        let url_on = build_ws_url(&ep, &on_opts, true).unwrap();
        assert!(url_on.as_str().contains("sight=shade"));
        assert!(url_on.as_str().contains("sight_turf=1"));

        let pkt_off = serde_json::to_value(ClientPacket::Sight { shade: false }).unwrap();
        assert_eq!(pkt_off, serde_json::json!({ "t": "sight", "shade": false }));
        let pkt_on = serde_json::to_value(ClientPacket::Sight { shade: true }).unwrap();
        assert_eq!(pkt_on, serde_json::json!({ "t": "sight", "shade": true }));
    }
}

#[cfg(test)]
#[test]
fn silent_websocket_times_out_with_live_tcp() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    rt.spawn(async move {
        let tcp = tokio::net::TcpListener::from_std(listener).unwrap();
        let (stream, _) = tcp.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
        // Keep TCP alive and read pings without answering.
        while let Some(Ok(_)) = ws.next().await {}
    });
    let mut handle = spawn_session_with_binary_opt_in(
        rt.handle(),
        ServerEndpoint {
            http_base: "http://127.0.0.1:1/".into(),
            ws_base: format!("ws://{address}/"),
            display_host: address.to_string(),
            secure: false,
            ws_port_override: None,
        },
        WsConnectOptions::default(),
        false,
    );
    rt.block_on(async {
        let result = tokio::time::timeout(Duration::from_secs(18), async {
            while let Some((_, e)) = handle.rx.recv().await {
                if let SessionEvent::Disconnected(reason) = e {
                    return reason;
                }
            }
            String::new()
        })
        .await
        .unwrap();
        assert_eq!(result, "Ping timeout");
    });
}
