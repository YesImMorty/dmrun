//! Thin CLI gateway adapter delegating BYOND 516 bridging to `dmrun-bridge`.

use std::sync::atomic::AtomicU64;
use std::sync::mpsc::{channel, SendError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::{json, Value};

pub use dmrun_bridge::http_preload;
pub use dmrun_bridge::AuthMode;
pub(crate) use dmrun_bridge::{parse_preload_url, validate_dmi};

use dmrun_bridge::{
    run_session, AdCooldownTracker, AdPolicy, BridgeCacheEntry, BridgeOut, BridgeSink,
    BridgeWireCaps, CacheSessions, Credentials, InputCmd, Lease, SessionCache, SessionOptions,
    StaticCache, EMPTY_SKIN,
};

use crate::net::{self, NetEvent, WsOut, CLOSE};

struct NetWsSink(WsOut);

impl BridgeSink for NetWsSink {
    fn send(&self, msg: String) -> Result<(), SendError<String>> {
        self.0.send(msg)
    }

    fn wire_caps(&self) -> BridgeWireCaps {
        BridgeWireCaps {
            compact_views: self.0.compact_views(),
            layer_cache: self.0.layer_cache(),
            order_runs: self.0.order_runs(),
            pose_deltas: self.0.pose_deltas(),
        }
    }

    fn waiting_for_full(&self) -> bool {
        self.0.waiting_for_full()
    }

    fn take_needs_full_resync(&self) -> bool {
        self.0.take_needs_full_resync()
    }
}

/// Browser gateway configuration.
pub struct BridgeConfig {
    /// Original DreamDaemon game address, `host:port` (a `byond://` prefix or
    /// `BYOND.world.<id>` reference is accepted).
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
    let ad_policy = AdPolicy::compiled();
    let cooldown = AdCooldownTracker::in_memory();

    let (events_tx, events_rx) = channel::<NetEvent>();
    let next_conn = Arc::new(AtomicU64::new(1));
    let client_dir = net::client_dir();
    // Place per-session temp directories on the same filesystem as `StaticCache`
    // when available so warm restores and cold stores use zero-copy `hard_link`.
    let resource_root = static_cache
        .as_ref()
        .and_then(|cache| cache.sessions_tempdir().ok())
        .map_or_else(tempfile::tempdir, Ok)?;
    let caches = CacheSessions::default();
    let served = caches.clone();
    let status: net::ServerStatus = Arc::new(Mutex::new(
        json!({
            "name": config.upstream,
            "boot": std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_millis() as u64,
        })
        .to_string(),
    ));

    net::spawn_http(
        (config.bind, config.http_port).into(),
        client_dir,
        resource_root.path().to_owned(),
        net::CacheFiles::Gateway(Box::new(move |path| {
            Ok(SessionCache::open(&served, path)?.map(|entry| match entry {
                BridgeCacheEntry::File(file) => net::CacheEntry::File(file),
                BridgeCacheEntry::Icon(path) => net::CacheEntry::Icon(path),
                BridgeCacheEntry::Unpublished => net::CacheEntry::Unpublished,
            }))
        })),
        EMPTY_SKIN.to_string(),
        status,
        events_tx.clone(),
        next_conn.clone(),
        false,
        None,
        None,
    )?;
    if config.ws_port != config.http_port {
        net::spawn_ws((config.bind, config.ws_port).into(), events_tx.clone(), next_conn)?;
    }
    let _events_tx = events_tx;

    enum Browser {
        Pending(WsOut, bool),
        Connected(Sender<InputCmd>),
    }
    let mut sessions = std::collections::HashMap::new();
    let connect = |out: WsOut, allow_deltas: bool, lease: Result<Lease, &'static str>| match lease {
        Ok(lease) => {
            let (tx, rx) = channel();
            let upstream = config.upstream.clone();
            let root = resource_root.path().to_owned();
            let caches = caches.clone();
            let static_cache = static_cache.clone();
            let packages = packages.clone();
            let opts = SessionOptions {
                allow_deltas,
                preload_rsc: config.preload_rsc.clone(),
                ad_policy: ad_policy.clone(),
                cooldown: Some(Arc::clone(&cooldown)),
                ad_active: None,
                is_member_override: None,
            };
            let session_input = tx.clone();
            let bridge_out = BridgeOut::new(NetWsSink(out));
            thread::spawn(move || {
                run_session(
                    upstream,
                    lease,
                    bridge_out,
                    rx,
                    session_input,
                    root,
                    caches,
                    static_cache,
                    packages,
                    opts,
                )
            });
            Some(Browser::Connected(tx))
        }
        Err(reason) => {
            let _ = out.send(json!({"t": "denied", "reason": reason}).to_string());
            let _ = out.send(CLOSE.to_string());
            None
        }
    };
    for event in events_rx {
        match event {
            NetEvent::Connect { conn, out, login } => {
                let browser = match &credentials {
                    Credentials::Single(record) => connect(out, login.view_delta, record.claim()),
                    Credentials::Profiles(_) => {
                        let _ = out.send(json!({"t": "bridge_login"}).to_string());
                        Some(Browser::Pending(out, login.view_delta))
                    }
                    Credentials::Guest => {
                        connect(out, login.view_delta, Ok(Credentials::claim_guest()))
                    }
                    Credentials::Named => connect(
                        out,
                        login.view_delta,
                        Ok(Credentials::claim_named(&login.key, &login.cid)),
                    ),
                };
                if let Some(browser) = browser {
                    sessions.insert(conn, browser);
                }
            }
            NetEvent::Input { conn, text } => match sessions.get(&conn) {
                Some(Browser::Connected(input)) => {
                    let _ = input.send(InputCmd::Message(text));
                }
                Some(Browser::Pending(_, _)) => {
                    let message: Value = serde_json::from_str(&text).unwrap_or_default();
                    if message["t"] != "bridge_login" {
                        continue;
                    }
                    if let Some(Browser::Pending(out, allow_deltas)) = sessions.remove(&conn) {
                        let lease =
                            credentials.claim_ticket(message["ticket"].as_str().unwrap_or(""));
                        if let Some(browser) = connect(out, allow_deltas, lease) {
                            sessions.insert(conn, browser);
                        }
                    }
                }
                None => {}
            },
            NetEvent::Disconnect { conn } => {
                if let Some(Browser::Connected(input)) = sessions.remove(&conn) {
                    let _ = input.send(InputCmd::Close);
                }
            }
            NetEvent::Admission { .. }
            | NetEvent::CheckNativeLogin { .. }
            | NetEvent::NativeReady { .. } => {}
            #[cfg(unix)]
            NetEvent::Turn(reply) => {
                let _ = reply.send(());
            }
            NetEvent::CheckNativeUpload { on_decision, .. } => on_decision(false),
            NetEvent::Mapping { reply, .. } => {
                let _ = reply.send((503, json!({"ok": false, "error": "mapping bridge unavailable"})));
            }
            NetEvent::Topic { reply, .. } => {
                let _ = reply.send(crate::byond::TopicResult::Null);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_preload_advertised_url_round_trips_native_client_settings() {
        let mut caps = crate::byond_native::ClientCapabilities::default();
        let plain =
            crate::byond_native::client_settings(5, 0, caps, "https://cdn.example/plain.zip");
        assert_eq!(
            http_preload::advertised_url(&plain).unwrap().as_str(),
            "https://cdn.example/plain.zip"
        );
        caps.mouse_move = true;
        caps.mouse_wheel = true;
        let ext = crate::byond_native::client_settings(5, 0, caps, "https://cdn.example/ext.zip");
        assert_eq!(
            http_preload::advertised_url(&ext).unwrap().as_str(),
            "https://cdn.example/ext.zip"
        );
    }
}

/// Preserves the exact CI test path invoked by `tools/release-check.sh`:
/// `cargo test -p dmrun --lib -- --ignored --exact bridge::view::equipment_tests::stock_equipment_browser_pixels`
#[cfg(test)]
mod view {
    mod equipment_tests {
        #[test]
        #[ignore = "requires Chromium, the browser bundle and a built dmrun HTTP server"]
        fn stock_equipment_browser_pixels() {
            let native_dir =
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/native");
            dmrun_bridge::run_stock_equipment_browser_pixels(&native_dir);
        }
    }
}
