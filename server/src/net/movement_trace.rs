//! Anonymous, write-only browser diagnostics. Storage and request bodies stay on HTTP workers.
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use tiny_http::{Method, Request, Response};

use super::admission;
use super::http_asset::header;

pub(super) const PATH: &str = "/api/diagnostics/movement";
const MAX_BODY: usize = 256 * 1024;
const MAX_EVENTS: usize = 256;
const MIB: u64 = 1024 * 1024;
const DEFAULT_BUDGET_MIB: u64 = 512;
const DEFAULT_SESSIONS: u64 = 128;
const INACTIVE_MS: i64 = 10 * 60 * 1_000;
const EXPIRY_MS: i64 = 7 * 24 * 60 * 60 * 1_000;
const RATE_WINDOW: Duration = Duration::from_secs(60);
const RATE_MAX_PER_IP: u32 = 30;
const MAX_RATE_IPS: usize = 4096;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Batch {
    version: u8,
    session_id: String,
    sequence: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    dropped_events: u32,
    events: Vec<Event>,
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Kind {
    Hold,
    WsCallback,
    ViewApplied,
    TransportFlush,
    Callback,
    CameraSample,
    ClientSubmit,
    NoSubmit,
    SlowFrame,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
enum SkipReason {
    Paced,
    Initializing,
    Backpressure,
    Stationary,
    AwaitingStep,
    BetweenPixels,
    Motion,
    Scene,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Backend {
    Canvas,
    Webgl,
    Webgpu,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
enum MovePath {
    PixelInCell,
    PixelCross,
    Grid,
    Other,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ViewDetail {
    sample: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    tile: Option<[i16; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    step: Option<[f64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    world_gap_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reset: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<MovePath>,
    #[serde(skip_serializing_if = "Option::is_none")]
    move_seq: Option<u32>,
}

impl ViewDetail {
    fn valid(&self) -> bool {
        if self.sample == 0 {
            return false;
        }
        if let Some(reset) = self.reset {
            return (1..=31).contains(&reset)
                && self.tile.is_none()
                && self.step.is_none()
                && self.world_gap_ms.is_none()
                && self.path.is_none()
                && self.move_seq.is_none();
        }
        self.tile.is_some_and(|axes| axes.iter().all(|v| matches!(v, -32 | 0 | 32)))
            && self.step.is_some_and(|axes| axes.into_iter().all(|v| (-128.0..=128.0).contains(&v)))
            && self.world_gap_ms.is_none_or(|n| n.abs() <= EXPIRY_MS as f64)
            && self.path.is_some() == self.move_seq.is_some()
            && self.move_seq.is_none_or(|seq| seq > 0)
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
enum CameraPath {
    PhaseRelay,
    Rounded,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
enum GlideSample {
    None,
    Prior,
    Anchor,
    Slide,
    Settled,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CameraDetail {
    sample: u32,
    raf_from_view_ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    previous_raf_from_view_ms: Option<f64>,
    glide_active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    glide_sample: Option<GlideSample>,
    path: CameraPath,
    #[serde(skip_serializing_if = "Option::is_none")]
    phase: Option<[f64; 2]>,
}

impl CameraDetail {
    fn valid(&self) -> bool {
        self.sample > 0
            && (-1000.0..=250.0).contains(&self.raf_from_view_ms)
            && self.previous_raf_from_view_ms.is_none_or(|n| (-1000.0..=0.0).contains(&n))
            && self.glide_sample.as_ref().is_none_or(|sample| {
                self.glide_active == matches!(sample, GlideSample::Prior | GlideSample::Anchor | GlideSample::Slide)
            })
            && match self.path {
                CameraPath::PhaseRelay => self.phase.is_some_and(|phase| phase.into_iter().all(|n| (-1.0..=1.0).contains(&n))),
                CameraPath::Rounded => self.phase.is_none(),
            }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ViewDelivery {
    seq: u32,
    socket_ms: f64,
    text_ready_ms: f64,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TransportSample {
    seq: u32,
    generated_ms: f64,
    enqueued_ms: f64,
    write_start_ms: f64,
    encoded_ms: f64,
    flushed_ms: f64,
}

impl TransportSample {
    fn valid(&self) -> bool {
        self.seq > 0
            && 0.0 <= self.generated_ms
            && self.generated_ms <= self.enqueued_ms
            && self.enqueued_ms <= self.write_start_ms
            && self.write_start_ms <= self.encoded_ms
            && self.encoded_ms <= self.flushed_ms
            && self.flushed_ms <= 86_400_000.0
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Event {
    ms_from_start: f64,
    segment: u32,
    direction: u8,
    #[serde(rename = "type")]
    kind: Kind,
    #[serde(skip_serializing_if = "Option::is_none")]
    compressed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    socket_seq: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    delivery: Option<ViewDelivery>,
    #[serde(skip_serializing_if = "Option::is_none")]
    transport_seq: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    transport: Option<TransportSample>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dx: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dy: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    position_gap_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    world_gap_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    frame: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    paced: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pending_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<SkipReason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    backend: Option<Backend>,
    #[serde(skip_serializing_if = "Option::is_none")]
    total_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    after_camera_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    before_camera_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    assets_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hover_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gpu_pipeline_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gpu_graph_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gpu_present_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    canvas_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    maptext_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    view_detail: Option<ViewDetail>,
    #[serde(skip_serializing_if = "Option::is_none")]
    camera_detail: Option<CameraDetail>,
}

impl Event {
    fn valid(&self) -> bool {
        use Kind::*;
        let slow = matches!(self.kind, SlowFrame);
        let stage_times = [
            self.total_ms,
            self.after_camera_ms,
            self.before_camera_ms,
            self.assets_ms,
            self.hover_ms,
            self.gpu_pipeline_ms,
            self.gpu_graph_ms,
            self.gpu_present_ms,
            self.canvas_ms,
            self.maptext_ms,
        ];
        self.backend.is_some() == slow
            && stage_times.into_iter().all(|value| {
                if slow {
                    value.is_some_and(|ms| (0.0..=10_000.0).contains(&ms))
                } else {
                    value.is_none()
                }
            })
            && self.compressed.is_some() == matches!(self.kind, WsCallback)
            && self.socket_seq.is_none_or(|seq| seq > 0 && matches!(self.kind, WsCallback))
            && self.delivery.as_ref().is_none_or(|d| {
                matches!(self.kind, ViewApplied) && d.seq > 0
                    && (0.0..=d.text_ready_ms).contains(&d.socket_ms)
                    && d.text_ready_ms <= self.ms_from_start
            })
            && self.transport_seq.is_none_or(|seq| seq > 0 && self.delivery.is_some())
            && self.transport.is_some() == matches!(self.kind, TransportFlush)
            && self.transport.as_ref().is_none_or(TransportSample::valid)
            && self.frame.is_some()
                == matches!(
                    self.kind,
                    Callback | CameraSample | ClientSubmit | NoSubmit | SlowFrame
                )
            && self.paced.is_some() == matches!(self.kind, Callback)
            && self.pending_ms.is_some() == matches!(self.kind, CameraSample | ClientSubmit)
            && self.reason.is_some() == matches!(self.kind, NoSubmit)
            && (matches!(self.kind, ViewApplied)
                || (self.position_gap_ms.is_none() && self.world_gap_ms.is_none()))
            && (matches!(self.kind, ViewApplied | CameraSample | ClientSubmit)
                || (self.dx.is_none() && self.dy.is_none()))
            && self.view_detail.as_ref().is_none_or(|detail| {
                matches!(self.kind, ViewApplied) && self.direction != 0 && detail.valid()
            })
            && self.camera_detail.as_ref().is_none_or(|detail| {
                matches!(self.kind, CameraSample) && self.direction != 0 && detail.valid()
            })
            && self.direction <= 15
            && (0.0..=EXPIRY_MS as f64).contains(&self.ms_from_start)
            && [self.dx, self.dy]
                .into_iter()
                .flatten()
                .all(|n| (-128.0..=128.0).contains(&n))
            && [self.position_gap_ms, self.pending_ms]
                .into_iter()
                .flatten()
                .all(|n| (0.0..=EXPIRY_MS as f64).contains(&n))
            && self
                .world_gap_ms
                .is_none_or(|n| n.abs() <= EXPIRY_MS as f64)
    }
}

impl Batch {
    fn valid(&self) -> bool {
        self.version == 1
            && uuid::Uuid::parse_str(&self.session_id).is_ok_and(|id| {
                id.get_version() == Some(uuid::Version::Random)
                    && id.get_variant() == uuid::Variant::RFC4122
                    && id.hyphenated().to_string() == self.session_id
            })
            && (1..=MAX_EVENTS).contains(&self.events.len())
            && self.events.iter().all(Event::valid)
            && self
                .events
                .windows(2)
                .all(|pair| pair[0].ms_from_start <= pair[1].ms_from_start)
    }
}

pub(super) struct Store {
    dir: PathBuf,
    db: Mutex<Option<Connection>>,
    rate: Mutex<HashMap<IpAddr, (Instant, u32)>>,
    budget_bytes: u64,
    max_sessions: u64,
}

impl Store {
    /// Movement diagnostic persistence is opt-in (`DMRUN_MOVEMENT_TRACE=1` or explicit
    /// `DMRUN_MOVEMENT_TRACE_DIR`) so public game servers do not expose unauthenticated disk writes.
    pub(super) fn is_enabled() -> bool {
        crate::settings::env_var("DMRUN_MOVEMENT_TRACE")
            .ok()
            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            || crate::settings::env_var_os("DMRUN_MOVEMENT_TRACE_DIR")
                .is_some_and(|v| !v.is_empty())
    }

    pub(super) fn new(game_dir: &Path) -> Self {
        let dir = crate::settings::env_var_os("DMRUN_MOVEMENT_TRACE_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| game_dir.join("data/dmrun-movement"));
        Self {
            dir,
            db: Mutex::new(None),
            rate: Mutex::new(HashMap::new()),
            budget_bytes: limit(
                "DMRUN_MOVEMENT_TRACE_MAX_MIB",
                DEFAULT_BUDGET_MIB,
                16..=8192,
            ) * MIB,
            max_sessions: limit(
                "DMRUN_MOVEMENT_TRACE_MAX_SESSIONS",
                DEFAULT_SESSIONS,
                1..=1024,
            ),
        }
    }

    fn check_rate_limit(&self, ip: IpAddr) -> bool {
        let mut map = self.rate.lock().unwrap();
        let now = Instant::now();
        if map.len() >= MAX_RATE_IPS {
            map.retain(|_, (start, _)| now.duration_since(*start) < RATE_WINDOW);
            if map.len() >= MAX_RATE_IPS && !map.contains_key(&ip) {
                return false;
            }
        }
        let entry = map.entry(ip).or_insert((now, 0));
        if now.duration_since(entry.0) >= RATE_WINDOW {
            *entry = (now, 1);
            return true;
        }
        if entry.1 >= RATE_MAX_PER_IP {
            return false;
        }
        entry.1 += 1;
        true
    }

    fn open(&self) -> anyhow::Result<Connection> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&self.dir)?;
        let path = self.dir.join("trace.sqlite3");
        let mut options = OpenOptions::new();
        options.create(true).write(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options.open(&path)?;
        let db = Connection::open(path)?;
        db.busy_timeout(Duration::from_millis(500))?;
        db.execute_batch(
            "
            PRAGMA page_size=4096;
            PRAGMA foreign_keys=ON;
            PRAGMA synchronous=FULL;
            CREATE TABLE IF NOT EXISTS sessions (
                id TEXT PRIMARY KEY,
                updated_ms INTEGER NOT NULL,
                bytes INTEGER NOT NULL
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS chunks (
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                sequence INTEGER NOT NULL,
                first_ms REAL NOT NULL,
                last_ms REAL NOT NULL,
                dropped_events INTEGER NOT NULL,
                body BLOB NOT NULL,
                PRIMARY KEY (session_id, sequence)
            );
        ",
        )?;
        // This includes space for SQLite pages and indexes beyond the compressed payload budget.
        db.pragma_update(None, "max_page_count", 2 * self.budget_bytes.div_ceil(4096))?;
        Ok(db)
    }

    fn save(&self, batch: &Batch) -> anyhow::Result<u16> {
        // Always persist the validated, serialized schema, never raw request bytes.
        let body = serde_json::to_vec(batch)?;
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&body)?;
        let compressed = encoder.finish()?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64;
        let mut guard = self.db.lock().unwrap();
        if guard.is_none() {
            *guard = Some(self.open()?);
        }
        let db = guard.as_mut().unwrap();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let session = &batch.session_id;
        let old: Option<Vec<u8>> = tx
            .query_row(
                "SELECT body FROM chunks WHERE session_id = ?1 AND sequence = ?2",
                params![session, batch.sequence],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(old) = old {
            let mut decoded = Vec::new();
            ZlibDecoder::new(old.as_slice()).read_to_end(&mut decoded)?;
            return Ok(if decoded == body { 204 } else { 409 });
        }
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sessions WHERE id = ?1)",
            [session],
            |row| row.get(0),
        )?;
        let first = batch.events.first().unwrap().ms_from_start;
        let last = batch.events.last().unwrap().ms_from_start;
        if exists {
            let (prev, next): (Option<f64>, Option<f64>) = tx.query_row("
                SELECT (SELECT last_ms FROM chunks WHERE session_id = ?1 AND sequence < ?2 ORDER BY sequence DESC LIMIT 1),
                       (SELECT first_ms FROM chunks WHERE session_id = ?1 AND sequence > ?2 ORDER BY sequence LIMIT 1)
                ", params![session, batch.sequence], |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            if prev.is_some_and(|ms| ms > first) || next.is_some_and(|ms| ms < last) {
                return Ok(409);
            }
        } else {
            tx.execute(
                "DELETE FROM sessions WHERE updated_ms < ?1",
                [now - EXPIRY_MS],
            )?;
        }
        let (mut sessions, mut bytes): (u64, u64) = tx.query_row(
            "SELECT count(*), coalesce(sum(bytes), 0) FROM sessions",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let size = compressed.len() as u64;
        while bytes + size > self.budget_bytes || (!exists && sessions >= self.max_sessions) {
            let victim: Option<(String, u64)> = tx
                .query_row(
                    "SELECT id, bytes FROM sessions WHERE id != ?1 AND updated_ms < ?2
                 ORDER BY updated_ms, id LIMIT 1",
                    params![session, now - INACTIVE_MS],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let Some((victim, size)) = victim else {
                return Ok(if bytes + size > self.budget_bytes {
                    413
                } else {
                    429
                });
            };
            tx.execute("DELETE FROM sessions WHERE id = ?1", [&victim])?;
            sessions -= 1;
            bytes -= size;
        }
        tx.execute(
            "INSERT INTO sessions(id, updated_ms, bytes) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET updated_ms = max(updated_ms, excluded.updated_ms),
                                           bytes = bytes + excluded.bytes",
            params![session, now, size],
        )?;
        tx.execute(
            "INSERT INTO chunks(session_id, sequence, first_ms, last_ms, dropped_events, body)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                session,
                batch.sequence,
                first,
                last,
                batch.dropped_events,
                compressed
            ],
        )?;
        tx.commit()?;
        Ok(204)
    }

    pub(super) fn serve(&self, mut req: Request) {
        let status = self.receive(&mut req);
        respond(req, status);
    }

    fn receive(&self, req: &mut Request) -> u16 {
        if req.method() != &Method::Post {
            return 405;
        }
        let sec_fetch = req
            .headers()
            .iter()
            .find(|h| h.field.equiv("Sec-Fetch-Site"))
            .map(|h| h.value.as_str());
        if sec_fetch.is_some_and(|v| v != "same-origin") {
            return 403;
        }
        let admin_ok = crate::settings::env_var("DMRUN_ADMIN_TOKEN")
            .ok()
            .filter(|t| !t.is_empty())
            .is_some_and(|expected| {
                req.headers()
                    .iter()
                    .find(|h| h.field.equiv("Authorization"))
                    .and_then(|h| h.value.as_str().strip_prefix("Bearer "))
                    .is_some_and(|tok| {
                        bool::from(Sha256::digest(expected.as_bytes()).ct_eq(&Sha256::digest(tok.as_bytes())))
                    })
            });
        let peer = req.remote_addr().map(|a| a.ip());
        let forwarded = req
            .headers()
            .iter()
            .find(|h| h.field.equiv("X-Forwarded-For"))
            .or_else(|| req.headers().iter().find(|h| h.field.equiv("X-Real-IP")))
            .map(|h| h.value.as_str());
        if peer.is_some() {
            let ip = admission::address(peer, forwarded);
            if !admin_ok && !ip.to_canonical().is_loopback() && sec_fetch != Some("same-origin") {
                return 403;
            }
            if !admin_ok && !self.check_rate_limit(ip) {
                return 429;
            }
        }
        if !req.headers().iter().any(|h| {
            h.field.equiv("Content-Type")
                && h.value
                    .as_str()
                    .split(';')
                    .next()
                    .is_some_and(|value| value.trim().eq_ignore_ascii_case("application/json"))
        }) {
            return 415;
        }
        if req.body_length().is_some_and(|len| len > MAX_BODY) {
            return 413;
        }
        let mut bytes = Vec::new();
        if req
            .as_reader()
            .take(MAX_BODY as u64 + 1)
            .read_to_end(&mut bytes)
            .is_err()
        {
            return 400;
        }
        if bytes.len() > MAX_BODY {
            return 413;
        }
        let Ok(batch) = serde_json::from_slice::<Batch>(&bytes) else {
            return 400;
        };
        if !batch.valid() {
            return 400;
        }
        // Storage errors are retryable and no input (including the anonymous id) is logged.
        match self.save(&batch) {
            Ok(status) => status,
            Err(error)
                if error
                    .downcast_ref::<rusqlite::Error>()
                    .and_then(rusqlite::Error::sqlite_error_code)
                    == Some(rusqlite::ErrorCode::DiskFull) =>
            {
                413
            }
            Err(_) => 503,
        }
    }
}

fn limit(name: &str, default: u64, range: std::ops::RangeInclusive<u64>) -> u64 {
    let Some(value) = crate::settings::env_var_os(name) else {
        return default;
    };
    value
        .to_str()
        .and_then(|text| text.parse().ok())
        .filter(|n| range.contains(n))
        .unwrap_or_else(|| {
            eprintln!("[movement trace] invalid {name}; using {default}");
            default
        })
}

pub(super) fn respond(req: Request, status: u16) {
    let mut response = Response::empty(status).with_header(header("Cache-Control", "no-store"));
    if status == 204 {
        response = response.with_header(header("X-DMRun-Movement-Features", "slow-frame-v1, pose-detail-v1, view-delivery-v1, view-transport-v1"));
    }
    if status == 429 {
        response = response.with_header(header("Retry-After", "30"));
    }
    let _ = req.respond_discarding_body(response);
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_http::TestRequest;

    const ID: &str = "4c97274c-b583-473c-8d71-3660abde2367";
    const JSON: &str = r#"{"version":1,"sessionId":"4c97274c-b583-473c-8d71-3660abde2367","sequence":2,"events":[{"type":"hold","msFromStart":15001.25,"segment":1,"direction":15}]}"#;

    fn store(dir: &Path) -> Store {
        Store {
            dir: dir.to_owned(),
            db: Mutex::new(None),
            rate: Mutex::new(HashMap::new()),
            budget_bytes: DEFAULT_BUDGET_MIB * MIB,
            max_sessions: DEFAULT_SESSIONS,
        }
    }

    fn post(body: &'static str) -> TestRequest {
        TestRequest::new()
            .with_method(Method::Post)
            .with_path(PATH)
            .with_body(body)
            .with_header(header("Content-Type", "application/json"))
    }

    #[test]
    fn write_only_and_schema_checked() {
        let temp = tempfile::tempdir().unwrap();
        let store = store(temp.path());
        assert_eq!(store.receive(&mut TestRequest::new().into()), 405);
        assert_eq!(
            store.receive(
                &mut post(JSON)
                    .with_header(header("Sec-Fetch-Site", "cross-site"))
                    .into()
            ),
            403
        );
        assert_eq!(
            store.receive(
                &mut TestRequest::new()
                    .with_method(Method::Post)
                    .with_body(JSON)
                    .into()
            ),
            415
        );
        for input in [
            r#"{"version":2,"events":[]}"#,
            r#"{"version":1,"sessionId":"../../game","sequence":2,"events":[{"type":"hold","msFromStart":15001,"segment":1,"direction":1}]}"#,
            r#"{"version":1,"sessionId":"4c97274c-b583-473c-8d71-3660abde2367","sequence":2,"events":[{"type":"hold","msFromStart":15001,"segment":1,"direction":1,"x":1234}]}"#,
            r#"{"version":1,"sessionId":"4c97274c-b583-473c-8d71-3660abde2367","sequence":2,"events":[{"type":"hold","msFromStart":15001,"segment":1,"direction":1,"dx":90}]}"#,
        ] {
            assert_eq!(store.receive(&mut post(input).into()), 400);
        }
        assert!(!temp.path().join("trace.sqlite3").exists());
        assert_eq!(
            store.receive(
                &mut post(JSON)
                    .with_header(header("Sec-Fetch-Site", "same-origin"))
                    .into()
            ),
            204
        );
    }

    #[test]
    fn optional_slow_frames_have_a_strict_schema() {
        let fixture = r#"{"type":"slow-frame","msFromStart":1,"segment":1,"direction":4,"frame":140,
            "backend":"webgpu","totalMs":32,"afterCameraMs":30,"beforeCameraMs":2,
            "assetsMs":0.5,"hoverMs":0.5,"gpuPipelineMs":27,"gpuGraphMs":12,
            "gpuPresentMs":13,"canvasMs":0,"maptextMs":2}"#;
        assert!(serde_json::from_str::<Event>(fixture).unwrap().valid());
        for invalid in [
            fixture.replace(r#""webgpu""#, r#""arbitrary""#),
            fixture.replace(r#""maptextMs":2"#, r#""account":"example""#),
        ] {
            assert!(serde_json::from_str::<Event>(&invalid).is_err());
        }
        for invalid in [
            fixture.replace(r#""maptextMs":2"#, r#""maptextMs":-1"#),
            fixture.replace(r#","maptextMs":2"#, ""),
        ] {
            assert!(!serde_json::from_str::<Event>(&invalid).unwrap().valid());
        }
    }

    #[test]
    fn relative_details_are_per_event_bounded_and_private() {
        let view = r#"{"type":"view-applied","msFromStart":40,"segment":1,"direction":4,"dx":6,"dy":0,
            "viewDetail":{"sample":1,"tile":[32,0],"step":[-26,0],"worldGapMs":50}}"#;
        let reset = r#"{"type":"view-applied","msFromStart":60,"segment":2,"direction":4,
            "viewDetail":{"sample":2,"reset":26}}"#;
        let camera = r#"{"type":"camera-sample","msFromStart":41,"segment":1,"direction":4,"frame":3,"pendingMs":1,
            "cameraDetail":{"sample":1,"rafFromViewMs":-1,"previousRafFromViewMs":-8,"glideActive":true,
            "path":"phase-relay","phase":[0.25,-0.125]}}"#;
        assert!([view, reset, camera].into_iter().all(|json| serde_json::from_str::<Event>(json).unwrap().valid()));
        for invalid in [
            view.replace("[32,0]", "[160,0]"),
            view.replace(r#""direction":4"#, r#""direction":0"#),
            view.replace(r#""view-applied""#, r#""hold""#),
            reset.replace(r#""reset":26"#, r#""reset":26,"tile":[32,0]"#),
            camera.replace(r#""phase-relay""#, r#""rounded""#),
            camera.replace("-0.125", "12"),
        ] {
            assert!(!serde_json::from_str::<Event>(&invalid).unwrap().valid());
        }
        assert!(serde_json::from_str::<Event>(&view.replace(r#""sample":1"#, r#""sample":1,"eyeId":900"#)).is_err());
        assert!(serde_json::from_str::<Event>(&camera.replace(r#""sample":1"#, r#""sample":1,"x":900"#)).is_err());
        let marked = view.replace(r#""sample":1"#, r#""sample":1,"path":"pixel-cross","moveSeq":7"#);
        assert!(serde_json::from_str::<Event>(&marked).unwrap().valid());
        let missing_sequence = marked.replace(r#","moveSeq":7"#, "");
        assert!(!serde_json::from_str::<Event>(&missing_sequence).unwrap().valid());
        assert!(serde_json::from_str::<Event>(&marked.replace("pixel-cross", "estimated")).is_err());
    }

    #[test]
    fn transport_samples_are_ordered_and_have_no_capture_or_payload() {
        let sample = serde_json::json!({"type":"transport-flush","msFromStart":3,"segment":0,
            "direction":0,"transport":{"seq":2,"generatedMs":5,"enqueuedMs":6,
            "writeStartMs":7,"encodedMs":8,"flushedMs":9}});
        let valid = |value| serde_json::from_value::<Event>(value).is_ok_and(|event| event.valid());
        // Server stamps are independent of the browser's receipt clock.
        assert!(valid(sample.clone()));
        for (field, value) in [("capture", 22), ("x", 3), ("writeStartMs", 1), ("seq", 0)] {
            let mut invalid = sample.clone();
            invalid["transport"][field] = serde_json::json!(value);
            assert!(!valid(invalid));
        }
        let mut invalid = sample;
        invalid["type"] = serde_json::json!("hold");
        assert!(!valid(invalid));
    }

    #[test]
    fn view_delivery_accepts_only_ordered_anonymous_timestamps() {
        let view = serde_json::json!({"type":"view-applied","msFromStart":3,"segment":0,"direction":0});
        let valid = |value| serde_json::from_value::<Event>(value).is_ok_and(|e| e.valid());
        assert!(valid(view.clone()));
        for (seq, received, ready, expected) in [
            (1, 0, 0, true), (2, 1, 3, true), (0, 1, 2, false),
            (1, -1, 1, false), (1, 2, 1, false), (1, 1, 4, false),
        ] {
            let mut sample = view.clone();
            sample["delivery"] = serde_json::json!({"seq":seq,"socketMs":received,"textReadyMs":ready});
            assert_eq!(valid(sample), expected);
        }
        let mut callback = serde_json::json!({"type":"ws-callback","msFromStart":1,"segment":0,
            "direction":0,"compressed":true,"socketSeq":1});
        assert!(valid(callback.clone()));
        callback["socketSeq"] = serde_json::json!(u64::MAX);
        assert!(!valid(callback.clone()));
        callback["socketSeq"] = serde_json::json!(0);
        assert!(!valid(callback.clone()));
        callback["socketSeq"] = serde_json::json!(1);
        callback["delivery"] = serde_json::json!({"seq":1,"socketMs":0,"textReadyMs":1});
        assert!(!valid(callback));
        let mut sample = view;
        sample["delivery"] = serde_json::json!({"seq":1,"socketMs":0,"textReadyMs":1,"user":"private"});
        assert!(!valid(sample));
    }

    #[test]
    fn rejects_unread_oversized_body_without_draining_the_connection() {
        use std::io::Write;
        use std::net::TcpStream;

        let listener = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let mut client = TcpStream::connect(listener.server_addr().to_ip().unwrap()).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        write!(client, "POST {PATH} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n", MAX_BODY + 1).unwrap();
        let temp = tempfile::tempdir().unwrap();
        let store = store(temp.path());
        let request = listener
            .recv_timeout(Duration::from_secs(2))
            .unwrap()
            .unwrap();
        let thread = std::thread::spawn(move || store.serve(request));
        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 413"), "{response}");
        thread.join().unwrap();
    }

    #[test]
    fn unavailable_storage_is_retryable() {
        let temp = tempfile::NamedTempFile::new().unwrap();
        assert_eq!(store(temp.path()).receive(&mut post(JSON).into()), 503);
    }

    #[test]
    fn restart_retry_and_out_of_order_gap() {
        let temp = tempfile::tempdir().unwrap();
        assert_eq!(store(temp.path()).receive(&mut post(JSON).into()), 204);
        let reopened = store(temp.path());
        let mut batch: Batch = serde_json::from_str(JSON).unwrap();
        assert_eq!(reopened.save(&batch).unwrap(), 204);
        batch.events[0].ms_from_start = 15500.0;
        assert_eq!(reopened.save(&batch).unwrap(), 409);
        batch.sequence = 1;
        assert_eq!(reopened.save(&batch).unwrap(), 409);
        batch.events[0].ms_from_start = 10000.0;
        assert_eq!(reopened.save(&batch).unwrap(), 204);
        let db = Connection::open(temp.path().join("trace.sqlite3")).unwrap();
        let result: (i64, i64, f64) = db
            .query_row(
                "SELECT count(*), min(sequence), max(last_ms) FROM chunks WHERE session_id = ?1",
                [ID],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(result, (2, 1, 15001.25));
    }

    #[test]
    fn long_session_retains_every_chunk_after_restart() {
        let temp = tempfile::tempdir().unwrap();
        let store = store(temp.path());
        let mut batch: Batch = serde_json::from_str(JSON).unwrap();
        let event = serde_json::to_string(&batch.events[0]).unwrap();
        batch.events = (0..MAX_EVENTS)
            .map(|_| serde_json::from_str(&event).unwrap())
            .collect();
        let chunks = 640;
        let mut uncompressed_bytes = 0;
        for sequence in 0..chunks {
            batch.sequence = sequence;
            for (index, event) in batch.events.iter_mut().enumerate() {
                event.ms_from_start = (sequence as usize * MAX_EVENTS + index) as f64 * 32.0;
            }
            uncompressed_bytes += serde_json::to_vec(&batch).unwrap().len();
            assert_eq!(store.save(&batch).unwrap(), 204);
        }
        assert!(uncompressed_bytes as u64 > 8 * MIB);
        drop(store);
        let db = Connection::open(temp.path().join("trace.sqlite3")).unwrap();
        let mut query = db
            .prepare("SELECT body FROM chunks WHERE session_id = ?1 ORDER BY sequence")
            .unwrap();
        let mut rows = query.query([ID]).unwrap();
        for sequence in 0..chunks {
            let data: Vec<u8> = rows.next().unwrap().unwrap().get(0).unwrap();
            let saved: Batch = serde_json::from_reader(ZlibDecoder::new(data.as_slice())).unwrap();
            assert_eq!(saved.sequence, sequence);
            assert_eq!(
                saved.events[0].ms_from_start,
                sequence as f64 * MAX_EVENTS as f64 * 32.0
            );
        }
        assert!(rows.next().unwrap().is_none());
        assert!(batch.events.last().unwrap().ms_from_start > 3_600_000.0);
    }

    #[test]
    fn quota_preserves_active_sessions_and_reclaims_inactive_sessions() {
        let temp = tempfile::tempdir().unwrap();
        let mut store = store(temp.path());
        store.max_sessions = 1;
        let mut batch: Batch = serde_json::from_str(JSON).unwrap();
        assert_eq!(store.save(&batch).unwrap(), 204);
        batch.session_id = uuid::Uuid::new_v4().hyphenated().to_string();
        assert_eq!(store.save(&batch).unwrap(), 429);
        let db = Connection::open(temp.path().join("trace.sqlite3")).unwrap();
        db.execute(
            "UPDATE sessions SET updated_ms = updated_ms - ?1",
            [INACTIVE_MS + 1],
        )
        .unwrap();
        assert_eq!(store.save(&batch).unwrap(), 204);
        store.budget_bytes = 1;
        batch.sequence += 1;
        assert_eq!(store.save(&batch).unwrap(), 413);
        let retained: (String, u32) = db
            .query_row("SELECT session_id, sequence FROM chunks", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(retained, (batch.session_id, batch.sequence - 1));
    }
}
