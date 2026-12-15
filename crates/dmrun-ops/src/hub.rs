//! Federated DMRun Hub: JSON API server directory (static + dynamic community
//! self-registration with TTL expiry), anti-abuse sliding-window rate limiter,
//! unified account & SSO ticket broker, and auditable legacy BYOND ckey
//! migration persistence.

use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rand::Rng;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::auth::{self, Auth, Error};

const DEFAULT_TTL_SECS: u64 = 90;
const MIN_TTL_SECS: u64 = 30;
const MAX_TTL_SECS: u64 = 300;
const MAX_DYNAMIC_SERVERS: usize = 1024;
const MAX_HUB_CONCURRENT_REQUESTS: usize = 256;
const HUB_QUEUE_TIMEOUT: Duration = Duration::from_secs(2);
const RATE_SHARDS: usize = 32;
const MAX_RATE_BUCKETS: usize = 16_384;
const MIGRATION_CHALLENGE_TTL_SECS: u64 = 900;
const CHALLENGE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

#[derive(Clone)]
pub struct HubConfig {
    pub bind: IpAddr,
    pub http_port: u16,
    pub data_dir: PathBuf,
    #[allow(dead_code)]
    pub web_dir: PathBuf,
    pub servers_file: PathBuf,
    pub byond_url: String,
    pub byond_port: Option<u16>,
}

#[derive(Clone, Deserialize)]
struct ServerSpec {
    id: String,
    name: String,
    kind: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    play_url: Option<String>,
    #[serde(default)]
    status_url: Option<String>,
    #[serde(default)]
    host: Option<String>,
    #[serde(default)]
    port: Option<u16>,
    #[serde(default)]
    bridge_url: Option<String>,
    #[serde(default)]
    secret: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    region: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PublicServer {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub source: String,
    pub status: String,
    pub description: String,
    pub play_url: Option<String>,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub byond_port: Option<u16>,
    pub bridge_url: Option<String>,
    pub online: bool,
    pub players: Option<u64>,
    pub max_players: Option<u64>,
    pub world_name: Option<String>,
    pub map_name: Option<String>,
    pub mode: Option<String>,
    pub tags: Vec<String>,
    pub region: Option<String>,
    pub version: Option<String>,
    pub uptime_seconds: u64,
    pub registered_at: Option<u64>,
    pub checked_at: u64,
    pub expires_at: Option<u64>,
}

#[derive(Clone)]
struct DynamicServerEntry {
    server: PublicServer,
    token_hash: [u8; 32],
    ttl_seconds: u64,
    registered_at: u64,
    last_heartbeat_at: u64,
    expires_at: u64,
}

#[derive(Clone, Copy, Debug)]
struct RatePolicy {
    register_per_ip: (usize, u64),
    heartbeat_per_server: (usize, u64),
    heartbeat_per_ip: (usize, u64),
    directory_per_ip: (usize, u64),
    migration_per_ip: (usize, u64),
    auth_per_ip: (usize, u64),
}

impl Default for RatePolicy {
    fn default() -> Self {
        Self {
            register_per_ip: (10, 60_000),
            heartbeat_per_server: (15, 60_000),
            heartbeat_per_ip: (90, 60_000),
            directory_per_ip: (180, 60_000),
            migration_per_ip: (20, 60_000),
            auth_per_ip: (60, 60_000),
        }
    }
}

/// Sliding-window rate limiter returning `Retry-After` seconds on exhaustion.
struct RateLimiter {
    hasher: std::hash::RandomState,
    buckets: [Mutex<HashMap<String, VecDeque<u64>>>; RATE_SHARDS],
}

impl RateLimiter {
    fn new() -> Self {
        Self {
            hasher: std::hash::RandomState::new(),
            buckets: std::array::from_fn(|_| Mutex::new(HashMap::new())),
        }
    }

    fn check(&self, scope: &str, key: &str, limit: usize, window_ms: u64, now_ms: u64) -> Result<usize, u64> {
        if limit == 0 || window_ms == 0 {
            return Ok(0);
        }
        use std::hash::BuildHasher;
        let bucket_key = format!("{scope}:{key}");
        let shard = self.hasher.hash_one(&bucket_key) as usize % RATE_SHARDS;
        let mut buckets = self.buckets[shard].lock().unwrap();
        const CAP: usize = MAX_RATE_BUCKETS / RATE_SHARDS;
        if buckets.len() >= CAP && !buckets.contains_key(&bucket_key) {
            let cutoff = now_ms.saturating_sub(window_ms);
            buckets.retain(|_, entries| {
                while entries.front().is_some_and(|&ts| ts <= cutoff) {
                    entries.pop_front();
                }
                !entries.is_empty()
            });
            if buckets.len() >= CAP {
                // Evict oldest-activity bucket to preserve strict memory bound.
                if let Some(victim) = buckets
                    .iter()
                    .min_by_key(|(_, entries)| entries.back().copied().unwrap_or(0))
                    .map(|(k, _)| k.clone())
                {
                    buckets.remove(&victim);
                }
            }
        }
        let entries = buckets.entry(bucket_key).or_default();
        let cutoff = now_ms.saturating_sub(window_ms);
        while entries.front().is_some_and(|&ts| ts <= cutoff) {
            entries.pop_front();
        }
        if entries.len() >= limit {
            let oldest = entries.front().copied().unwrap_or(now_ms);
            let wait_ms = oldest.saturating_add(window_ms).saturating_sub(now_ms);
            let retry_after = wait_ms.div_ceil(1000).max(1);
            return Err(retry_after);
        }
        entries.push_back(now_ms);
        Ok(limit - entries.len())
    }
}

/// Clock source allowing deterministic unit tests for TTL expiration and rate limiting.
struct HubClock {
    offset_ms: AtomicU64,
}

impl HubClock {
    fn new() -> Self {
        Self {
            offset_ms: AtomicU64::new(0),
        }
    }

    fn now_ms(&self) -> u64 {
        let base = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        base.saturating_add(self.offset_ms.load(Ordering::Relaxed))
    }

    fn now_secs(&self) -> u64 {
        self.now_ms() / 1000
    }

    #[cfg(test)]
    fn advance_secs(&self, secs: u64) {
        self.offset_ms.fetch_add(secs * 1000, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct DynamicDirectory {
    entries: HashMap<String, DynamicServerEntry>,
}

impl DynamicDirectory {
    fn prune_expired(&mut self, now: u64) -> usize {
        let before = self.entries.len();
        self.entries.retain(|_, entry| entry.expires_at > now);
        before - self.entries.len()
    }

    fn find_by_token(&self, token: &str, now: u64) -> Option<String> {
        let provided = sha256_bytes(token.as_bytes());
        self.entries.iter().find_map(|(id, entry)| {
            (entry.expires_at > now && bool::from(entry.token_hash.ct_eq(&provided))).then(|| id.clone())
        })
    }
}

/// Persistent SQLite store for unified account <-> legacy BYOND ckey migrations.
struct MigrationStore {
    db_path: PathBuf,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct MigrationAuditEvent {
    event: String,
    actor: String,
    actor_ip: String,
    detail: String,
    created_at: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct MigrationRecord {
    id: String,
    dmrun_ckey: String,
    dmrun_key: String,
    legacy_byond_ckey: String,
    legacy_byond_key: String,
    verification_state: String,
    verification_method: String,
    challenge_expires_at: Option<u64>,
    created_at: u64,
    updated_at: u64,
    verified_at: Option<u64>,
    revoked_at: Option<u64>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    audit_events: Vec<MigrationAuditEvent>,
}

impl MigrationStore {
    fn open(db_path: PathBuf) -> anyhow::Result<Self> {
        if let Some(parent) = db_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .mode(0o600)
                .open(&db_path)?;
        }
        let db = Connection::open(&db_path)?;
        db.busy_timeout(Duration::from_secs(5))?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA foreign_keys=ON;
             CREATE TABLE IF NOT EXISTS byond_migrations (
                 id TEXT PRIMARY KEY,
                 dmrun_ckey TEXT NOT NULL,
                 dmrun_key TEXT NOT NULL,
                 legacy_byond_ckey TEXT NOT NULL,
                 legacy_byond_key TEXT NOT NULL,
                 verification_state TEXT NOT NULL CHECK (verification_state IN ('pending','verified','revoked','rejected')),
                 verification_method TEXT NOT NULL,
                 challenge_code_hash BLOB,
                 challenge_expires_at INTEGER,
                 created_at INTEGER NOT NULL,
                 updated_at INTEGER NOT NULL,
                 verified_at INTEGER,
                 revoked_at INTEGER
             );
             CREATE UNIQUE INDEX IF NOT EXISTS uniq_verified_legacy_byond
                 ON byond_migrations(legacy_byond_ckey)
                 WHERE verification_state = 'verified';
             CREATE INDEX IF NOT EXISTS idx_migrations_dmrun_ckey
                 ON byond_migrations(dmrun_ckey);
             CREATE INDEX IF NOT EXISTS idx_migrations_legacy_ckey
                 ON byond_migrations(legacy_byond_ckey);
             CREATE TABLE IF NOT EXISTS byond_migration_audit (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 migration_id TEXT NOT NULL REFERENCES byond_migrations(id),
                 event TEXT NOT NULL,
                 actor TEXT NOT NULL,
                 actor_ip TEXT NOT NULL,
                 detail TEXT NOT NULL,
                 created_at INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_migration_audit_mid
                 ON byond_migration_audit(migration_id, id);",
        )?;
        Ok(Self { db_path })
    }

    fn connect(&self) -> Result<Connection, Error> {
        let db = Connection::open(&self.db_path).map_err(|_| Error(503, "storage_unavailable"))?;
        db.busy_timeout(Duration::from_secs(5))
            .map_err(|_| Error(503, "storage_unavailable"))?;
        db.pragma_update(None, "foreign_keys", true)
            .map_err(|_| Error(503, "storage_unavailable"))?;
        Ok(db)
    }

    fn log_audit(
        tx: &Connection,
        migration_id: &str,
        event: &str,
        actor: &str,
        actor_ip: &str,
        detail: &str,
        now: u64,
    ) -> Result<(), Error> {
        tx.execute(
            "INSERT INTO byond_migration_audit(migration_id, event, actor, actor_ip, detail, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![migration_id, event, actor, actor_ip, detail, now as i64],
        )
        .map_err(|_| Error(503, "storage_unavailable"))?;
        Ok(())
    }

    fn load_audit(db: &Connection, migration_id: &str) -> Result<Vec<MigrationAuditEvent>, Error> {
        let mut stmt = db
            .prepare(
                "SELECT event, actor, actor_ip, detail, created_at
                 FROM byond_migration_audit WHERE migration_id = ?1 ORDER BY id ASC",
            )
            .map_err(|_| Error(503, "storage_unavailable"))?;
        let rows = stmt
            .query_map([migration_id], |r| {
                Ok(MigrationAuditEvent {
                    event: r.get(0)?,
                    actor: r.get(1)?,
                    actor_ip: r.get(2)?,
                    detail: r.get(3)?,
                    created_at: r.get::<_, i64>(4)? as u64,
                })
            })
            .map_err(|_| Error(503, "storage_unavailable"))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|_| Error(503, "storage_unavailable"))?);
        }
        Ok(out)
    }

    fn load_record(db: &Connection, id: &str, with_audit: bool) -> Result<Option<MigrationRecord>, Error> {
        let rec = db
            .query_row(
                "SELECT id, dmrun_ckey, dmrun_key, legacy_byond_ckey, legacy_byond_key,
                        verification_state, verification_method, challenge_expires_at,
                        created_at, updated_at, verified_at, revoked_at
                 FROM byond_migrations WHERE id = ?1",
                [id],
                |r| {
                    Ok(MigrationRecord {
                        id: r.get(0)?,
                        dmrun_ckey: r.get(1)?,
                        dmrun_key: r.get(2)?,
                        legacy_byond_ckey: r.get(3)?,
                        legacy_byond_key: r.get(4)?,
                        verification_state: r.get(5)?,
                        verification_method: r.get(6)?,
                        challenge_expires_at: r.get::<_, Option<i64>>(7)?.map(|v| v as u64),
                        created_at: r.get::<_, i64>(8)? as u64,
                        updated_at: r.get::<_, i64>(9)? as u64,
                        verified_at: r.get::<_, Option<i64>>(10)?.map(|v| v as u64),
                        revoked_at: r.get::<_, Option<i64>>(11)?.map(|v| v as u64),
                        audit_events: Vec::new(),
                    })
                },
            )
            .optional()
            .map_err(|_| Error(503, "storage_unavailable"))?;
        match rec {
            Some(mut r) => {
                if with_audit {
                    r.audit_events = Self::load_audit(db, &r.id)?;
                }
                Ok(Some(r))
            }
            None => Ok(None),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn start(
        &self,
        dmrun_ckey: &str,
        dmrun_key: &str,
        legacy_byond_ckey: &str,
        legacy_byond_key: &str,
        already_verified_in_auth: bool,
        actor_ip: &str,
        now: u64,
    ) -> Result<(MigrationRecord, Option<String>), Error> {
        let mut db = self.connect()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| Error(503, "storage_unavailable"))?;

        let existing_owner: Option<String> = tx
            .query_row(
                "SELECT dmrun_ckey FROM byond_migrations
                 WHERE legacy_byond_ckey = ?1 AND verification_state = 'verified' LIMIT 1",
                [legacy_byond_ckey],
                |r| r.get(0),
            )
            .optional()
            .map_err(|_| Error(503, "storage_unavailable"))?;
        if let Some(owner) = existing_owner {
            if owner != dmrun_ckey {
                return Err(Error(409, "byond_ckey_already_migrated"));
            }
            // Idempotently return the user's already-verified binding.
            let id: String = tx
                .query_row(
                    "SELECT id FROM byond_migrations
                     WHERE dmrun_ckey = ?1 AND legacy_byond_ckey = ?2 AND verification_state = 'verified' LIMIT 1",
                    params![dmrun_ckey, legacy_byond_ckey],
                    |r| r.get(0),
                )
                .map_err(|_| Error(503, "storage_unavailable"))?;
            let rec = Self::load_record(&tx, &id, true)?.ok_or(Error(503, "storage_unavailable"))?;
            tx.commit().map_err(|_| Error(503, "storage_unavailable"))?;
            return Ok((rec, None));
        }

        // Supersede any stale pending migration for the same pair.
        tx.execute(
            "UPDATE byond_migrations SET verification_state = 'revoked', revoked_at = ?1, updated_at = ?1
             WHERE dmrun_ckey = ?2 AND legacy_byond_ckey = ?3 AND verification_state = 'pending'",
            params![now as i64, dmrun_ckey, legacy_byond_ckey],
        )
        .map_err(|_| Error(503, "storage_unavailable"))?;

        let id = format!("mig-{}", hex_bytes(&rand::random::<[u8; 12]>()));
        let (state, method, challenge_code, challenge_hash, challenge_exp, verified_at) =
            if already_verified_in_auth {
                ("verified", "byond_auth_linked", None, None, None, Some(now as i64))
            } else {
                let code = generate_challenge_code();
                let hash = sha256_bytes(normalize_challenge_code(&code).as_bytes()).to_vec();
                (
                    "pending",
                    "byond_challenge",
                    Some(code),
                    Some(hash),
                    Some((now + MIGRATION_CHALLENGE_TTL_SECS) as i64),
                    None,
                )
            };

        tx.execute(
            "INSERT INTO byond_migrations(
                id, dmrun_ckey, dmrun_key, legacy_byond_ckey, legacy_byond_key,
                verification_state, verification_method, challenge_code_hash,
                challenge_expires_at, created_at, updated_at, verified_at, revoked_at
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?10,?11,NULL)",
            params![
                id,
                dmrun_ckey,
                dmrun_key,
                legacy_byond_ckey,
                legacy_byond_key,
                state,
                method,
                challenge_hash,
                challenge_exp,
                now as i64,
                verified_at
            ],
        )
        .map_err(|e| {
            if e.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation) {
                Error(409, "byond_ckey_already_migrated")
            } else {
                Error(503, "storage_unavailable")
            }
        })?;

        let event = if already_verified_in_auth {
            "migration_auto_verified"
        } else {
            "migration_started"
        };
        Self::log_audit(
            &tx,
            &id,
            event,
            dmrun_ckey,
            actor_ip,
            &format!("legacy_byond_ckey={legacy_byond_ckey} method={method}"),
            now,
        )?;
        let rec = Self::load_record(&tx, &id, true)?.ok_or(Error(503, "storage_unavailable"))?;
        tx.commit().map_err(|_| Error(503, "storage_unavailable"))?;
        Ok((rec, challenge_code))
    }

    #[allow(clippy::too_many_arguments)]
    fn complete_verification(
        &self,
        migration_id: &str,
        challenge_code: &str,
        expected_dmrun_ckey: Option<&str>,
        proved_byond_ckey: &str,
        method: &str,
        actor: &str,
        actor_ip: &str,
        now: u64,
    ) -> Result<MigrationRecord, Error> {
        let mut db = self.connect()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| Error(503, "storage_unavailable"))?;

        let row: Option<(String, String, String, Option<Vec<u8>>, Option<i64>)> = tx
            .query_row(
                "SELECT dmrun_ckey, legacy_byond_ckey, verification_state, challenge_code_hash, challenge_expires_at
                 FROM byond_migrations WHERE id = ?1",
                [migration_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()
            .map_err(|_| Error(503, "storage_unavailable"))?;
        let Some((dmrun_ckey, legacy_byond_ckey, state, stored_hash, expires_at)) = row else {
            return Err(Error(404, "migration_not_found"));
        };
        if let Some(expected) = expected_dmrun_ckey {
            if dmrun_ckey != expected {
                return Err(Error(403, "forbidden"));
            }
        }
        if state != "pending" {
            return Err(Error(409, "migration_not_pending"));
        }
        if expires_at.is_some_and(|exp| (now as i64) >= exp) {
            tx.execute(
                "UPDATE byond_migrations SET verification_state = 'rejected', updated_at = ?1 WHERE id = ?2",
                params![now as i64, migration_id],
            )
            .map_err(|_| Error(503, "storage_unavailable"))?;
            Self::log_audit(&tx, migration_id, "migration_expired", actor, actor_ip, "challenge expired", now)?;
            tx.commit().map_err(|_| Error(503, "storage_unavailable"))?;
            return Err(Error(410, "challenge_expired"));
        }
        let provided_hash = sha256_bytes(normalize_challenge_code(challenge_code).as_bytes());
        let hash_ok = stored_hash
            .as_deref()
            .filter(|h| h.len() == 32)
            .is_some_and(|h| bool::from(h.ct_eq(&provided_hash)));
        if !hash_ok {
            Self::log_audit(&tx, migration_id, "verification_failed", actor, actor_ip, "invalid challenge code", now)?;
            tx.commit().map_err(|_| Error(503, "storage_unavailable"))?;
            return Err(Error(400, "invalid_code"));
        }
        if proved_byond_ckey != legacy_byond_ckey {
            Self::log_audit(
                &tx,
                migration_id,
                "verification_failed",
                actor,
                actor_ip,
                &format!("byond ckey mismatch: got {proved_byond_ckey}"),
                now,
            )?;
            tx.commit().map_err(|_| Error(503, "storage_unavailable"))?;
            return Err(Error(409, "byond_ckey_mismatch"));
        }

        tx.execute(
            "UPDATE byond_migrations
             SET verification_state = 'verified', verification_method = ?1,
                 verified_at = ?2, updated_at = ?2, challenge_code_hash = NULL
             WHERE id = ?3 AND verification_state = 'pending'",
            params![method, now as i64, migration_id],
        )
        .map_err(|e| {
            if e.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation) {
                Error(409, "byond_ckey_already_migrated")
            } else {
                Error(503, "storage_unavailable")
            }
        })?;
        Self::log_audit(
            &tx,
            migration_id,
            "migration_verified",
            actor,
            actor_ip,
            &format!("legacy_byond_ckey={legacy_byond_ckey} method={method}"),
            now,
        )?;
        let rec = Self::load_record(&tx, migration_id, true)?.ok_or(Error(503, "storage_unavailable"))?;
        tx.commit().map_err(|_| Error(503, "storage_unavailable"))?;
        Ok(rec)
    }

    fn revoke(&self, migration_id: &str, dmrun_ckey: &str, actor_ip: &str, now: u64) -> Result<MigrationRecord, Error> {
        let mut db = self.connect()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| Error(503, "storage_unavailable"))?;
        let owner: Option<(String, String)> = tx
            .query_row(
                "SELECT dmrun_ckey, verification_state FROM byond_migrations WHERE id = ?1",
                [migration_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|_| Error(503, "storage_unavailable"))?;
        let Some((owner_ckey, state)) = owner else {
            return Err(Error(404, "migration_not_found"));
        };
        if owner_ckey != dmrun_ckey {
            return Err(Error(403, "forbidden"));
        }
        if state == "revoked" {
            let rec = Self::load_record(&tx, migration_id, true)?.ok_or(Error(503, "storage_unavailable"))?;
            tx.commit().map_err(|_| Error(503, "storage_unavailable"))?;
            return Ok(rec);
        }
        tx.execute(
            "UPDATE byond_migrations
             SET verification_state = 'revoked', revoked_at = ?1, updated_at = ?1, challenge_code_hash = NULL
             WHERE id = ?2",
            params![now as i64, migration_id],
        )
        .map_err(|_| Error(503, "storage_unavailable"))?;
        Self::log_audit(&tx, migration_id, "migration_revoked", dmrun_ckey, actor_ip, "revoked by owner", now)?;
        let rec = Self::load_record(&tx, migration_id, true)?.ok_or(Error(503, "storage_unavailable"))?;
        tx.commit().map_err(|_| Error(503, "storage_unavailable"))?;
        Ok(rec)
    }

    fn list_for_dmrun_ckey(&self, dmrun_ckey: &str) -> Result<Vec<MigrationRecord>, Error> {
        let db = self.connect()?;
        let mut stmt = db
            .prepare("SELECT id FROM byond_migrations WHERE dmrun_ckey = ?1 ORDER BY created_at DESC")
            .map_err(|_| Error(503, "storage_unavailable"))?;
        let ids: Vec<String> = stmt
            .query_map([dmrun_ckey], |r| r.get(0))
            .map_err(|_| Error(503, "storage_unavailable"))?
            .collect::<Result<_, _>>()
            .map_err(|_| Error(503, "storage_unavailable"))?;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(rec) = Self::load_record(&db, &id, true)? {
                out.push(rec);
            }
        }
        Ok(out)
    }

    fn lookup_verified_by_legacy(&self, legacy_byond_ckey: &str) -> Result<Option<MigrationRecord>, Error> {
        let db = self.connect()?;
        let id: Option<String> = db
            .query_row(
                "SELECT id FROM byond_migrations WHERE legacy_byond_ckey = ?1 AND verification_state = 'verified' LIMIT 1",
                [legacy_byond_ckey],
                |r| r.get(0),
            )
            .optional()
            .map_err(|_| Error(503, "storage_unavailable"))?;
        match id {
            Some(id) => Self::load_record(&db, &id, true),
            None => Ok(None),
        }
    }
}

struct HubState {
    auth: Arc<Auth>,
    static_specs: Arc<Vec<ServerSpec>>,
    static_cache: Arc<RwLock<Vec<PublicServer>>>,
    dynamic: Arc<RwLock<DynamicDirectory>>,
    limiter: Arc<RateLimiter>,
    policy: RatePolicy,
    migrations: Arc<MigrationStore>,
    clock: Arc<HubClock>,
    byond_url: String,
    register_key: Option<String>,
    admin_token: Option<String>,
}

fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(data);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

fn hex_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn generate_challenge_code() -> String {
    let mut rng = rand::rng();
    let mut out = String::from("DMRUN-");
    for i in 0..8 {
        if i == 4 {
            out.push('-');
        }
        out.push(CHALLENGE_ALPHABET[rng.random_range(0..CHALLENGE_ALPHABET.len())] as char);
    }
    out
}

fn normalize_challenge_code(raw: &str) -> String {
    raw.trim().to_ascii_uppercase()
}

fn constant_time_secret_eq(expected: &str, provided: &str) -> bool {
    bool::from(sha256_bytes(expected.as_bytes()).ct_eq(&sha256_bytes(provided.as_bytes())))
}

fn header(name: &str, value: &str) -> tiny_http::Header {
    tiny_http::Header::from_bytes(name.as_bytes(), value.as_bytes()).unwrap()
}

fn json_response(req: tiny_http::Request, status: u16, body: Value) {
    let response = tiny_http::Response::from_string(body.to_string())
        .with_status_code(status)
        .with_header(header("Content-Type", "application/json"))
        .with_header(header("Cache-Control", "no-store"))
        .with_header(header("X-Content-Type-Options", "nosniff"));
    let _ = req.respond(response);
}

fn rate_limited_response(req: tiny_http::Request, retry_after: u64) {
    let body = json!({ "error": "rate_limited", "retry_after": retry_after });
    let response = tiny_http::Response::from_string(body.to_string())
        .with_status_code(429)
        .with_header(header("Content-Type", "application/json"))
        .with_header(header("Cache-Control", "no-store"))
        .with_header(header("X-Content-Type-Options", "nosniff"))
        .with_header(header("Retry-After", &retry_after.to_string()));
    let _ = req.respond(response);
}

fn client_ip(req: &tiny_http::Request, bind_loopback: bool) -> String {
    let peer = req.remote_addr().map(|a| a.ip());
    if bind_loopback && peer.is_some_and(|ip| ip.is_loopback()) {
        for name in ["X-Real-IP", "X-Forwarded-For"] {
            if let Some(val) = req
                .headers()
                .iter()
                .find(|h| h.field.equiv(name))
                .map(|h| h.value.as_str())
            {
                let candidate = val.split(',').next_back().map(str::trim).unwrap_or("");
                if let Ok(ip) = candidate.parse::<IpAddr>() {
                    return ip.to_string();
                }
            }
        }
    }
    peer.map_or_else(|| "127.0.0.1".to_owned(), |ip| ip.to_string())
}

fn req_header<'a>(req: &'a tiny_http::Request, name: &str) -> Option<&'a str> {
    req.headers()
        .iter()
        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str())
}

fn bearer_token(req: &tiny_http::Request) -> &str {
    req_header(req, "Authorization")
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("")
}

fn read_json_body(req: &mut tiny_http::Request) -> Result<Value, Error> {
    if !req.headers().iter().any(|h| {
        h.field.equiv("Content-Type")
            && h.value
                .as_str()
                .split(';')
                .next()
                .is_some_and(|s| s.trim().eq_ignore_ascii_case("application/json"))
    }) {
        return Err(Error(415, "json_required"));
    }
    const MAX: usize = 16_384;
    if req.body_length().is_some_and(|n| n > MAX) {
        return Err(Error(413, "body_too_large"));
    }
    let mut bytes = Vec::new();
    req.as_reader()
        .take(MAX as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error(400, "invalid_input"))?;
    if bytes.len() > MAX {
        return Err(Error(413, "body_too_large"));
    }
    serde_json::from_slice(&bytes).map_err(|_| Error(400, "invalid_input"))
}

fn read_optional_json_body(req: &mut tiny_http::Request) -> Result<Value, Error> {
    let has_body = req.body_length().unwrap_or(0) > 0
        || req.headers().iter().any(|h| h.field.equiv("Transfer-Encoding"));
    if !has_body {
        return Ok(Value::Null);
    }
    read_json_body(req)
}

fn parse_query_map(query: &str) -> HashMap<String, String> {
    url::form_urlencoded::parse(query.as_bytes())
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect()
}

fn validate_server_id(raw: &str) -> Result<String, Error> {
    let id = raw.trim().to_ascii_lowercase();
    if !(2..=64).contains(&id.len())
        || !id.as_bytes()[0].is_ascii_alphanumeric()
        || !id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(Error(400, "invalid_server_id"));
    }
    Ok(id)
}

fn validate_optional_http_url(val: Option<&str>) -> Result<Option<String>, Error> {
    Ok(parse_http_url(val)?.map(|(raw, _)| raw.to_owned()))
}

fn parse_http_url(val: Option<&str>) -> Result<Option<(&str, url::Url)>, Error> {
    let Some(raw) = val.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if raw.len() > 512
        || raw.chars().any(|c| c.is_control() || c.is_whitespace())
        || !(raw.starts_with("http://") || raw.starts_with("https://"))
    {
        return Err(Error(400, "invalid_url"));
    }
    let parsed = url::Url::parse(raw).map_err(|_| Error(400, "invalid_url"))?;
    if !parsed.has_host() || !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(Error(400, "invalid_url"));
    }
    Ok(Some((raw, parsed)))
}

fn normalize_tags(val: Option<&Value>) -> Result<Vec<String>, Error> {
    let Some(v) = val else { return Ok(Vec::new()) };
    if v.is_null() {
        return Ok(Vec::new());
    }
    let arr = v.as_array().ok_or(Error(400, "invalid_tags"))?;
    if arr.len() > 16 {
        return Err(Error(400, "too_many_tags"));
    }
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let raw = item.as_str().ok_or(Error(400, "invalid_tags"))?.trim().to_ascii_lowercase();
        if raw.is_empty()
            || raw.len() > 32
            || !raw
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
        {
            return Err(Error(400, "invalid_tags"));
        }
        if !out.contains(&raw) {
            out.push(raw);
        }
    }
    Ok(out)
}

fn validate_status(raw: &str) -> Result<String, Error> {
    let status = raw.trim().to_ascii_lowercase();
    match status.as_str() {
        "online" | "restarting" | "draining" | "offline" => Ok(status),
        _ => Err(Error(400, "invalid_status")),
    }
}

fn optional_trimmed(body: &Value, key: &str, max_len: usize) -> Result<Option<String>, Error> {
    let Some(v) = body.get(key) else { return Ok(None) };
    if v.is_null() {
        return Ok(None);
    }
    let s = v.as_str().ok_or(Error(400, "invalid_input"))?.trim();
    if s.len() > max_len || s.chars().any(|c| c.is_control() && c != '\n') {
        return Err(Error(400, "invalid_input"));
    }
    Ok((!s.is_empty()).then(|| s.to_owned()))
}

fn load_servers(path: &Path) -> anyhow::Result<Vec<ServerSpec>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = std::fs::read_to_string(path)?;
    let list: Vec<ServerSpec> = serde_json::from_str(&raw)?;
    Ok(list)
}

fn poll_dmrun(agent: &ureq::Agent, url: &str) -> Option<(u64, Option<String>)> {
    let resp = agent.get(url).call().ok()?;
    let mut bytes = Vec::new();
    resp.into_reader().take(65536).read_to_end(&mut bytes).ok()?;
    let v: Value = serde_json::from_slice(&bytes).ok()?;
    // Older servers have no gate field. Only an explicit boolean false opts out.
    if v["admission_open"] == false {
        return None;
    }
    let players = v["players"].as_u64()?;
    let name = v["name"].as_str().map(str::to_owned);
    Some((players, name))
}

fn poll_byond(host: &str, port: u16) -> Option<(Option<u64>, Option<String>, Option<String>, Option<String>)> {
    let addr = format!("{host}:{port}");
    let res = dmrun_protocol::byond::request_plain(&addr, "?status", Duration::from_secs(3)).ok()?;
    let dmrun_protocol::byond::TopicResult::Text(bytes) = res else {
        return Some((None, None, None, None));
    };
    let text = String::from_utf8_lossy(&bytes);
    if let Ok(v) = serde_json::from_str::<Value>(&text) {
        return Some((
            v["players"].as_u64(),
            v["world_name"]
                .as_str()
                .or_else(|| v["host"].as_str())
                .map(str::to_owned),
            v["map_name"].as_str().map(str::to_owned),
            v["mode"].as_str().map(str::to_owned),
        ));
    }
    let mut players = None;
    let mut map_name = None;
    let mut mode = None;
    let mut world_name = None;
    for (k, v) in url::form_urlencoded::parse(text.trim_start_matches('?').as_bytes()) {
        match k.as_ref() {
            "players" => players = v.parse::<u64>().ok(),
            "map_name" | "map" => map_name = Some(v.into_owned()),
            "mode" | "game_mode" => mode = Some(v.into_owned()),
            "host" | "world_name" => world_name = Some(v.into_owned()),
            _ => {}
        }
    }
    Some((players, world_name, map_name, mode))
}

fn poll_all_servers(specs: &[ServerSpec], agent: &ureq::Agent, now: u64) -> Vec<PublicServer> {
    specs
        .iter()
        .map(|s| {
            let mut online = false;
            let mut players = None;
            let mut world_name = None;
            let mut map_name = None;
            let mut mode = None;
            if s.kind == "dmrun" {
                if let Some(url) = &s.status_url {
                    if let Some((p, name)) = poll_dmrun(agent, url) {
                        online = true;
                        players = Some(p);
                        world_name = name;
                    }
                }
            } else if s.kind == "byond" {
                if let (Some(host), Some(port)) = (&s.host, s.port) {
                    if let Some((p, wn, mn, md)) = poll_byond(host, port) {
                        online = true;
                        players = p;
                        world_name = wn;
                        map_name = mn;
                        mode = md;
                    }
                }
            }
            PublicServer {
                id: s.id.clone(),
                name: s.name.clone(),
                kind: s.kind.clone(),
                source: "static".into(),
                status: if online { "online".into() } else { "offline".into() },
                description: s.description.clone(),
                play_url: s.play_url.clone(),
                host: s.host.clone(),
                port: s.port,
                byond_port: None,
                bridge_url: s.bridge_url.clone(),
                online,
                players,
                max_players: None,
                world_name,
                map_name,
                mode,
                tags: s.tags.iter().map(|t| t.to_ascii_lowercase()).collect(),
                region: s.region.clone(),
                version: None,
                uptime_seconds: 0,
                registered_at: None,
                checked_at: now,
                expires_at: None,
            }
        })
        .collect()
}

// Convert only public connection metadata. The self-hosted registry uses seconds,
// optional counts and separate bridge URLs. Launcher v1 expects milliseconds,
// numeric counts and an explicit address even for a BYOND-only world.
fn launcher_server(s: &PublicServer) -> Option<Value> {
    // A malformed primary target must not hide a usable bridge or native address.
    // Match the launcher's authority checks without tightening legacy registration.
    let http = |url: &Option<String>| {
        let (raw, parsed) = parse_http_url(url.as_deref()).ok()??;
        let (_, endpoint) = raw.split_once("://")?;
        (parsed.port() != Some(0) && !endpoint.starts_with('/') && !endpoint.contains('\\'))
            .then(|| raw.to_owned())
    };
    let web = http(&s.play_url).or_else(|| http(&s.bridge_url));
    let byond = || {
        let port = s.byond_port.or(s.port.filter(|_| s.kind == "byond"))?;
        let host = s.host.as_deref()?.trim();
        if port == 0 || host.is_empty() {
            return None;
        }
        let host = if let Ok(ip) = host.parse::<std::net::Ipv6Addr>() {
            format!("[{ip}]")
        } else {
            url::Host::parse(host).ok()?.to_string()
        };
        Some(format!("byond://{host}:{port}"))
    };
    let address = if s.kind == "dmrun" {
        web.clone().or_else(byond)?
    } else {
        byond().or_else(|| web.clone())?
    };
    Some(json!({
        "id": s.id, "name": s.name, "address": address, "web_url": web,
        "tagline": s.description, "banner_url": null, "codebase": "", "language": "",
        "tags": s.tags, "players": s.players.unwrap_or(0), "max_players": s.max_players.unwrap_or(0),
        "auth_mode": "legacy", "pubkey_auth": false, "sso_label": null,
        "online": true, "last_seen_ms": s.checked_at.saturating_mul(1000),
    }))
}

fn launcher_directory(mut servers: Vec<PublicServer>, query: &str, now_ms: u64) -> Value {
    let params = parse_query_map(query);
    let filter = |key| params.get(key).map(|s| s.trim().to_lowercase()).unwrap_or_default();
    let q = filter("q");
    let tags = filter("tag");
    // The original registry has no language or codebase fields. Do not infer
    // them from a tag, a region or the server kind.
    if !filter("lang").is_empty() || !filter("codebase").is_empty() {
        servers.clear();
    }
    servers.retain(|s| {
        s.online && s.status == "online"
            && tags.split(',').map(str::trim).filter(|t| !t.is_empty())
                .all(|tag| s.tags.iter().any(|t| t.to_lowercase() == tag))
            && (q.is_empty() || format!("{} {} {} {}", s.id, s.name, s.description, s.tags.join(" "))
                .to_lowercase().contains(&q))
    });
    servers.sort_by(|a, b| b.players.unwrap_or(0).cmp(&a.players.unwrap_or(0))
        .then_with(|| a.name.cmp(&b.name)).then_with(|| a.id.cmp(&b.id)));
    let entries: Vec<Value> = servers.iter().filter_map(launcher_server).collect();
    json!({
        "schema_version": 1, "generated_at": now_ms, "hub_name": "DMRun Hub",
        "servers": entries, "mirrors": [],
    })
}

fn filter_and_sort_servers(mut servers: Vec<PublicServer>, params: &HashMap<String, String>) -> Vec<PublicServer> {
    if let Some(status) = params.get("status").map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty() && s != "all") {
        servers.retain(|s| s.status.eq_ignore_ascii_case(&status));
    }
    if let Some(kind) = params.get("kind").map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()) {
        servers.retain(|s| s.kind.eq_ignore_ascii_case(&kind));
    }
    if let Some(mode) = params.get("mode").map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()) {
        servers.retain(|s| s.mode.as_deref().is_some_and(|m| m.eq_ignore_ascii_case(&mode)));
    }
    if let Some(region) = params.get("region").map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()) {
        servers.retain(|s| s.region.as_deref().is_some_and(|r| r.eq_ignore_ascii_case(&region)));
    }
    if let Some(raw_tags) = params.get("tag").or_else(|| params.get("tags")).map(String::as_str) {
        let wanted: Vec<String> = raw_tags
            .split(',')
            .map(|t| t.trim().to_ascii_lowercase())
            .filter(|t| !t.is_empty())
            .collect();
        if !wanted.is_empty() {
            servers.retain(|s| wanted.iter().all(|w| s.tags.iter().any(|t| t.eq_ignore_ascii_case(w))));
        }
    }
    if let Some(q) = params.get("q").map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()) {
        servers.retain(|s| {
            s.id.to_ascii_lowercase().contains(&q)
                || s.name.to_ascii_lowercase().contains(&q)
                || s.description.to_ascii_lowercase().contains(&q)
                || s.world_name.as_deref().is_some_and(|v| v.to_ascii_lowercase().contains(&q))
                || s.map_name.as_deref().is_some_and(|v| v.to_ascii_lowercase().contains(&q))
                || s.mode.as_deref().is_some_and(|v| v.to_ascii_lowercase().contains(&q))
                || s.tags.iter().any(|t| t.to_ascii_lowercase().contains(&q))
        });
    }

    let sort_key = params
        .get("sort")
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_else(|| "players".to_owned());
    let asc = params
        .get("order")
        .map(|s| s.trim().eq_ignore_ascii_case("asc"))
        .unwrap_or_else(|| sort_key == "name");

    servers.sort_by(|a, b| {
        let primary = match sort_key.as_str() {
            "uptime" => a.uptime_seconds.cmp(&b.uptime_seconds),
            "name" => a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()),
            "recent" => a.checked_at.cmp(&b.checked_at),
            _ => a
                .online
                .cmp(&b.online)
                .then_with(|| a.players.unwrap_or(0).cmp(&b.players.unwrap_or(0))),
        };
        let ordered = if asc { primary } else { primary.reverse() };
        ordered
            .then_with(|| b.players.unwrap_or(0).cmp(&a.players.unwrap_or(0)))
            .then_with(|| a.id.cmp(&b.id))
    });
    servers
}

impl HubState {
    fn check_rate(&self, scope: &str, key: &str, (limit, window_ms): (usize, u64)) -> Result<(), u64> {
        self.limiter
            .check(scope, key, limit, window_ms, self.clock.now_ms())
            .map(|_| ())
    }

    fn is_admin(&self, req: &tiny_http::Request) -> bool {
        let Some(expected) = self.admin_token.as_deref().filter(|s| !s.is_empty()) else {
            return false;
        };
        req_header(req, "X-Hub-Admin-Token").is_some_and(|tok| constant_time_secret_eq(expected, tok))
    }

    fn handle_list_servers(&self, req: tiny_http::Request, query: &str, ip: &str, launcher: bool) {
        if let Err(retry) = self.check_rate("directory", ip, self.policy.directory_per_ip) {
            return rate_limited_response(req, retry);
        }
        let now = self.clock.now_secs();
        let mut combined = self.static_cache.read().unwrap().clone();
        {
            let mut dyn_dir = self.dynamic.write().unwrap();
            dyn_dir.prune_expired(now);
            for entry in dyn_dir.entries.values() {
                let mut srv = entry.server.clone();
                if srv.uptime_seconds == 0 {
                    srv.uptime_seconds = now.saturating_sub(entry.registered_at);
                }
                combined.push(srv);
            }
        }
        if launcher {
            return json_response(req, 200, launcher_directory(combined, query, self.clock.now_ms()));
        }
        let params = parse_query_map(query);
        let servers = filter_and_sort_servers(combined, &params);
        let online_servers = servers.iter().filter(|s| s.online).count();
        let total_players: u64 = servers.iter().filter_map(|s| s.players).sum();
        json_response(
            req,
            200,
            json!({
                "servers": servers,
                "total": servers.len(),
                "online_servers": online_servers,
                "total_players": total_players,
                "generated_at": now,
            }),
        );
    }

    fn handle_register_server(&self, mut req: tiny_http::Request, ip: &str) {
        if let Err(retry) = self.check_rate("register", ip, self.policy.register_per_ip) {
            return rate_limited_response(req, retry);
        }
        let header_reg_key = req_header(&req, "X-Hub-Register-Key").map(str::to_owned);
        let auth_bearer = bearer_token(&req).to_owned();
        let body = match read_json_body(&mut req) {
            Ok(v) => v,
            Err(Error(s, c)) => return json_response(req, s, json!({ "error": c })),
        };
        if let Some(expected_key) = self.register_key.as_deref().filter(|s| !s.is_empty()) {
            let provided = header_reg_key
                .as_deref()
                .or_else(|| body["register_key"].as_str())
                .unwrap_or("");
            if !constant_time_secret_eq(expected_key, provided) {
                return json_response(req, 401, json!({ "error": "invalid_register_key" }));
            }
        }

        let res: Result<(u16, Value), Error> = (|| {
            let name = body["name"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 120)
                .ok_or(Error(400, "invalid_name"))?
                .to_owned();
            let id = match body["id"].as_str().filter(|s| !s.trim().is_empty()) {
                Some(raw) => validate_server_id(raw)?,
                None => format!("srv-{}", hex_bytes(&rand::random::<[u8; 6]>())),
            };
            if self.static_specs.iter().any(|s| s.id.eq_ignore_ascii_case(&id)) {
                return Err(Error(409, "server_id_reserved"));
            }
            let kind = body["kind"]
                .as_str()
                .unwrap_or("dmrun")
                .trim()
                .to_ascii_lowercase();
            if !matches!(kind.as_str(), "dmrun" | "byond" | "hybrid") {
                return Err(Error(400, "invalid_kind"));
            }
            let description = optional_trimmed(&body, "description", 512)?.unwrap_or_default();
            let play_url = validate_optional_http_url(body["play_url"].as_str())?;
            let bridge_url = validate_optional_http_url(body["bridge_url"].as_str())?;
            let _status_url = validate_optional_http_url(body["status_url"].as_str())?;
            let host = optional_trimmed(&body, "host", 253)?;
            let port = body["port"].as_u64().and_then(|p| u16::try_from(p).ok());
            let byond_port = body["byond_port"].as_u64().and_then(|p| u16::try_from(p).ok());
            let tags = normalize_tags(body.get("tags"))?;
            let mode = optional_trimmed(&body, "mode", 64)?;
            let map_name = optional_trimmed(&body, "map_name", 64)?;
            let world_name = optional_trimmed(&body, "world_name", 120)?;
            let region = optional_trimmed(&body, "region", 32)?;
            let version = optional_trimmed(&body, "version", 32)?;
            let players = body["players"].as_u64().unwrap_or(0);
            let max_players = body["max_players"].as_u64();
            let status = match body["status"].as_str() {
                Some(s) => validate_status(s)?,
                None => "online".to_owned(),
            };
            let ttl_seconds = body["ttl_seconds"]
                .as_u64()
                .unwrap_or(DEFAULT_TTL_SECS)
                .clamp(MIN_TTL_SECS, MAX_TTL_SECS);
            let uptime_seconds = body["uptime_seconds"].as_u64().unwrap_or(0);

            let now = self.clock.now_secs();
            let mut dyn_dir = self.dynamic.write().unwrap();
            dyn_dir.prune_expired(now);

            let mut http_status = 201u16;
            let (server_token, token_hash, registered_at) = if let Some(existing) = dyn_dir.entries.get(&id) {
                if auth_bearer.is_empty()
                    || !bool::from(existing.token_hash.ct_eq(&sha256_bytes(auth_bearer.as_bytes())))
                {
                    return Err(Error(409, "server_already_registered"));
                }
                http_status = 200;
                (auth_bearer.clone(), existing.token_hash, existing.registered_at)
            } else {
                if dyn_dir.entries.len() >= MAX_DYNAMIC_SERVERS {
                    return Err(Error(503, "directory_full"));
                }
                let tok = hex_bytes(&rand::random::<[u8; 32]>());
                let hash = sha256_bytes(tok.as_bytes());
                (tok, hash, now)
            };

            let expires_at = now.saturating_add(ttl_seconds);
            let server = PublicServer {
                id: id.clone(),
                name,
                kind,
                source: "dynamic".into(),
                online: status != "offline",
                status,
                description,
                play_url,
                host,
                port,
                byond_port,
                bridge_url,
                players: Some(players),
                max_players,
                world_name,
                map_name,
                mode,
                tags,
                region,
                version,
                uptime_seconds,
                registered_at: Some(registered_at),
                checked_at: now,
                expires_at: Some(expires_at),
            };
            dyn_dir.entries.insert(
                id.clone(),
                DynamicServerEntry {
                    server: server.clone(),
                    token_hash,
                    ttl_seconds,
                    registered_at,
                    last_heartbeat_at: now,
                    expires_at,
                },
            );
            Ok((
                http_status,
                json!({
                    "ok": true,
                    "server_id": id,
                    "server_token": server_token,
                    "ttl_seconds": ttl_seconds,
                    "expires_at": expires_at,
                    "server": server,
                }),
            ))
        })();
        match res {
            Ok((status, payload)) => json_response(req, status, payload),
            Err(Error(s, c)) => json_response(req, s, json!({ "error": c })),
        }
    }

    fn handle_heartbeat(&self, mut req: tiny_http::Request, ip: &str) {
        if let Err(retry) = self.check_rate("heartbeat_ip", ip, self.policy.heartbeat_per_ip) {
            return rate_limited_response(req, retry);
        }
        let header_token = bearer_token(&req).to_owned();
        let body = match read_json_body(&mut req) {
            Ok(v) => v,
            Err(Error(s, c)) => return json_response(req, s, json!({ "error": c })),
        };
        let token = if !header_token.is_empty() {
            header_token
        } else {
            body["server_token"].as_str().unwrap_or("").to_owned()
        };
        if token.is_empty() {
            return json_response(req, 401, json!({ "error": "invalid_credentials" }));
        }

        let now = self.clock.now_secs();
        let target_id = {
            let mut dyn_dir = self.dynamic.write().unwrap();
            dyn_dir.prune_expired(now);
            match body["server_id"].as_str().filter(|s| !s.trim().is_empty()) {
                Some(raw) => match validate_server_id(raw) {
                    Ok(id) => id,
                    Err(Error(s, c)) => return json_response(req, s, json!({ "error": c })),
                },
                None => match dyn_dir.find_by_token(&token, now) {
                    Some(id) => id,
                    None => return json_response(req, 401, json!({ "error": "invalid_credentials" })),
                },
            }
        };

        if let Err(retry) = self.check_rate("heartbeat_server", &target_id, self.policy.heartbeat_per_server) {
            return rate_limited_response(req, retry);
        }

        let res: Result<Value, Error> = (|| {
            let mut dyn_dir = self.dynamic.write().unwrap();
            dyn_dir.prune_expired(now);
            let Some(entry) = dyn_dir.entries.get_mut(&target_id) else {
                return Err(Error(404, "server_not_found"));
            };
            if !bool::from(entry.token_hash.ct_eq(&sha256_bytes(token.as_bytes()))) {
                return Err(Error(401, "invalid_credentials"));
            }
            if let Some(p) = body["players"].as_u64() {
                entry.server.players = Some(p);
            }
            if let Some(mp) = body["max_players"].as_u64() {
                entry.server.max_players = Some(mp);
            }
            if let Some(s) = body["status"].as_str() {
                let status = validate_status(s)?;
                entry.server.online = status != "offline";
                entry.server.status = status;
            }
            if body.get("mode").is_some() {
                entry.server.mode = optional_trimmed(&body, "mode", 64)?;
            }
            if body.get("map_name").is_some() {
                entry.server.map_name = optional_trimmed(&body, "map_name", 64)?;
            }
            if body.get("world_name").is_some() {
                entry.server.world_name = optional_trimmed(&body, "world_name", 120)?;
            }
            if body.get("description").is_some() {
                entry.server.description = optional_trimmed(&body, "description", 512)?.unwrap_or_default();
            }
            if body.get("tags").is_some() {
                entry.server.tags = normalize_tags(body.get("tags"))?;
            }
            if body.get("version").is_some() {
                entry.server.version = optional_trimmed(&body, "version", 32)?;
            }
            if let Some(ttl) = body["ttl_seconds"].as_u64() {
                entry.ttl_seconds = ttl.clamp(MIN_TTL_SECS, MAX_TTL_SECS);
            }
            entry.server.uptime_seconds = body["uptime_seconds"]
                .as_u64()
                .unwrap_or_else(|| now.saturating_sub(entry.registered_at));
            entry.last_heartbeat_at = now;
            entry.expires_at = now.saturating_add(entry.ttl_seconds);
            entry.server.checked_at = now;
            entry.server.expires_at = Some(entry.expires_at);
            Ok(json!({
                "ok": true,
                "server_id": target_id,
                "ttl_seconds": entry.ttl_seconds,
                "expires_at": entry.expires_at,
                "server": entry.server,
            }))
        })();
        match res {
            Ok(v) => json_response(req, 200, v),
            Err(Error(s, c)) => json_response(req, s, json!({ "error": c })),
        }
    }

    fn handle_unregister(&self, mut req: tiny_http::Request, path_id: Option<&str>, query: &str, ip: &str) {
        if let Err(retry) = self.check_rate("register", ip, self.policy.register_per_ip) {
            return rate_limited_response(req, retry);
        }
        let token = bearer_token(&req).to_owned();
        if token.is_empty() {
            return json_response(req, 401, json!({ "error": "invalid_credentials" }));
        }
        let body = match read_optional_json_body(&mut req) {
            Ok(v) => v,
            Err(Error(s, c)) => return json_response(req, s, json!({ "error": c })),
        };
        let params = parse_query_map(query);
        let explicit_id = path_id
            .or_else(|| params.get("server_id").map(String::as_str))
            .or_else(|| body["server_id"].as_str())
            .filter(|s| !s.trim().is_empty());

        let now = self.clock.now_secs();
        let mut dyn_dir = self.dynamic.write().unwrap();
        dyn_dir.prune_expired(now);

        let target_id = match explicit_id {
            Some(raw) => match validate_server_id(raw) {
                Ok(id) => id,
                Err(Error(s, c)) => return json_response(req, s, json!({ "error": c })),
            },
            None => match dyn_dir.find_by_token(&token, now) {
                Some(id) => id,
                None => return json_response(req, 404, json!({ "error": "server_not_found" })),
            },
        };

        let Some(existing) = dyn_dir.entries.get(&target_id) else {
            return json_response(req, 404, json!({ "error": "server_not_found" }));
        };
        if !bool::from(existing.token_hash.ct_eq(&sha256_bytes(token.as_bytes()))) {
            return json_response(req, 401, json!({ "error": "invalid_credentials" }));
        }
        dyn_dir.entries.remove(&target_id);
        json_response(
            req,
            200,
            json!({ "ok": true, "server_id": target_id, "unregistered": true }),
        );
    }

    fn handle_migration_start(&self, mut req: tiny_http::Request, ip: &str) {
        if let Err(retry) = self.check_rate("migration", ip, self.policy.migration_per_ip) {
            return rate_limited_response(req, retry);
        }
        let token = bearer_token(&req).to_owned();
        let me = match self.auth.request("me", &token, &Value::Null, ip) {
            Ok(v) => v,
            Err(Error(s, c)) => return json_response(req, s, json!({ "error": c })),
        };
        let body = match read_json_body(&mut req) {
            Ok(v) => v,
            Err(Error(s, c)) => return json_response(req, s, json!({ "error": c })),
        };
        let Some(raw_byond_key) = body["byond_key"].as_str().map(str::trim).filter(|s| !s.is_empty() && s.len() <= 32) else {
            return json_response(req, 400, json!({ "error": "invalid_byond_key" }));
        };
        let legacy_ckey = dmrun_core::keys::ckey(raw_byond_key);
        if legacy_ckey.is_empty() || legacy_ckey.starts_with("guest") {
            return json_response(req, 400, json!({ "error": "invalid_byond_key" }));
        }
        let dmrun_ckey = me["ckey"].as_str().unwrap_or("");
        let dmrun_key = me["key"].as_str().unwrap_or(dmrun_ckey);
        let already_verified = me["byond_ckey"].as_str() == Some(legacy_ckey.as_str());
        let now = self.clock.now_secs();
        match self.migrations.start(
            dmrun_ckey,
            dmrun_key,
            &legacy_ckey,
            raw_byond_key,
            already_verified,
            ip,
            now,
        ) {
            Ok((record, challenge_code)) => {
                let status = if record.verification_state == "verified" { 200 } else { 201 };
                json_response(
                    req,
                    status,
                    json!({
                        "ok": true,
                        "migration": record,
                        "challenge_code": challenge_code,
                        "byond_url": self.byond_url,
                    }),
                );
            }
            Err(Error(s, c)) => json_response(req, s, json!({ "error": c })),
        }
    }

    fn handle_migration_verify(&self, mut req: tiny_http::Request, ip: &str) {
        if let Err(retry) = self.check_rate("migration", ip, self.policy.migration_per_ip) {
            return rate_limited_response(req, retry);
        }
        let token = bearer_token(&req).to_owned();
        let me = match self.auth.request("me", &token, &Value::Null, ip) {
            Ok(v) => v,
            Err(Error(s, c)) => return json_response(req, s, json!({ "error": c })),
        };
        let body = match read_json_body(&mut req) {
            Ok(v) => v,
            Err(Error(s, c)) => return json_response(req, s, json!({ "error": c })),
        };
        let Some(migration_id) = body["migration_id"].as_str().filter(|s| !s.trim().is_empty()) else {
            return json_response(req, 400, json!({ "error": "invalid_input" }));
        };
        let Some(challenge_code) = body["challenge_code"].as_str().filter(|s| !s.trim().is_empty()) else {
            return json_response(req, 400, json!({ "error": "invalid_code" }));
        };
        let Some(linked_byond) = me["byond_ckey"].as_str().filter(|s| !s.is_empty()) else {
            return json_response(req, 409, json!({ "error": "byond_verification_required" }));
        };
        let dmrun_ckey = me["ckey"].as_str().unwrap_or("");
        let now = self.clock.now_secs();
        match self.migrations.complete_verification(
            migration_id,
            challenge_code,
            Some(dmrun_ckey),
            linked_byond,
            "byond_auth_linked",
            dmrun_ckey,
            ip,
            now,
        ) {
            Ok(record) => json_response(req, 200, json!({ "ok": true, "migration": record })),
            Err(Error(s, c)) => json_response(req, s, json!({ "error": c })),
        }
    }

    fn handle_migration_attest(&self, mut req: tiny_http::Request, ip: &str) {
        if let Err(retry) = self.check_rate("migration", ip, self.policy.migration_per_ip) {
            return rate_limited_response(req, retry);
        }
        let now = self.clock.now_secs();
        let (actor, method) = if self.is_admin(&req) {
            ("hub-admin".to_owned(), "admin_attestation")
        } else {
            let tok = bearer_token(&req);
            if tok.is_empty() {
                return json_response(req, 401, json!({ "error": "invalid_credentials" }));
            }
            // Only explicitly configured static servers (never self-registered dynamic
            // server_tokens) may attest legacy BYOND ownership.
            let static_actor = self.static_specs.iter().find_map(|s| {
                s.secret
                    .as_deref()
                    .filter(|sec| !sec.is_empty() && constant_time_secret_eq(sec, tok))
                    .map(|_| format!("server:{}", s.id))
            });
            match static_actor {
                Some(a) => (a, "server_attestation"),
                None => return json_response(req, 401, json!({ "error": "invalid_credentials" })),
            }
        };
        let body = match read_json_body(&mut req) {
            Ok(v) => v,
            Err(Error(s, c)) => return json_response(req, s, json!({ "error": c })),
        };
        let Some(migration_id) = body["migration_id"].as_str().filter(|s| !s.trim().is_empty()) else {
            return json_response(req, 400, json!({ "error": "invalid_input" }));
        };
        let Some(challenge_code) = body["challenge_code"].as_str().filter(|s| !s.trim().is_empty()) else {
            return json_response(req, 400, json!({ "error": "invalid_code" }));
        };
        let verified_raw = body["verified_byond_ckey"]
            .as_str()
            .or_else(|| body["verified_byond_key"].as_str())
            .unwrap_or("");
        let proved_ckey = dmrun_core::keys::ckey(verified_raw);
        if proved_ckey.is_empty() || proved_ckey.starts_with("guest") {
            return json_response(req, 400, json!({ "error": "invalid_byond_key" }));
        }
        match self.migrations.complete_verification(
            migration_id,
            challenge_code,
            None,
            &proved_ckey,
            method,
            &actor,
            ip,
            now,
        ) {
            Ok(record) => json_response(req, 200, json!({ "ok": true, "migration": record })),
            Err(Error(s, c)) => json_response(req, s, json!({ "error": c })),
        }
    }

    fn handle_migration_status(&self, req: tiny_http::Request, query: &str, ip: &str) {
        if let Err(retry) = self.check_rate("migration", ip, self.policy.migration_per_ip) {
            return rate_limited_response(req, retry);
        }
        let params = parse_query_map(query);
        let token = bearer_token(&req);

        // Trusted static server or Hub admin lookup by `?legacy_byond_ckey=<ckey>`.
        if let Some(raw_legacy) = params.get("legacy_byond_ckey").filter(|s| !s.trim().is_empty()) {
            let authorized_service = self.is_admin(&req)
                || (!token.is_empty()
                    && self.static_specs.iter().any(|s| {
                        s.secret
                            .as_deref()
                            .is_some_and(|sec| !sec.is_empty() && constant_time_secret_eq(sec, token))
                    }));
            if !authorized_service {
                return json_response(req, 401, json!({ "error": "invalid_credentials" }));
            }
            let legacy = dmrun_core::keys::ckey(raw_legacy);
            match self.migrations.lookup_verified_by_legacy(&legacy) {
                Ok(Some(record)) => json_response(req, 200, json!({ "found": true, "migration": record })),
                Ok(None) => json_response(req, 200, json!({ "found": false, "migration": null })),
                Err(Error(s, c)) => json_response(req, s, json!({ "error": c })),
            }
            return;
        }

        let me = match self.auth.request("me", token, &Value::Null, ip) {
            Ok(v) => v,
            Err(Error(s, c)) => return json_response(req, s, json!({ "error": c })),
        };
        let dmrun_ckey = me["ckey"].as_str().unwrap_or("");
        match self.migrations.list_for_dmrun_ckey(dmrun_ckey) {
            Ok(migrations) => json_response(
                req,
                200,
                json!({
                    "dmrun_ckey": dmrun_ckey,
                    "byond_ckey": me["byond_ckey"],
                    "migrations": migrations,
                }),
            ),
            Err(Error(s, c)) => json_response(req, s, json!({ "error": c })),
        }
    }

    fn handle_migration_revoke(&self, mut req: tiny_http::Request, query: &str, ip: &str) {
        if let Err(retry) = self.check_rate("migration", ip, self.policy.migration_per_ip) {
            return rate_limited_response(req, retry);
        }
        let token = bearer_token(&req).to_owned();
        let me = match self.auth.request("me", &token, &Value::Null, ip) {
            Ok(v) => v,
            Err(Error(s, c)) => return json_response(req, s, json!({ "error": c })),
        };
        let body = match read_optional_json_body(&mut req) {
            Ok(v) => v,
            Err(Error(s, c)) => return json_response(req, s, json!({ "error": c })),
        };
        let params = parse_query_map(query);
        let Some(migration_id) = params
            .get("migration_id")
            .map(String::as_str)
            .or_else(|| body["migration_id"].as_str())
            .filter(|s| !s.trim().is_empty())
        else {
            return json_response(req, 400, json!({ "error": "invalid_input" }));
        };
        let dmrun_ckey = me["ckey"].as_str().unwrap_or("");
        let now = self.clock.now_secs();
        match self.migrations.revoke(migration_id, dmrun_ckey, ip, now) {
            Ok(record) => json_response(req, 200, json!({ "ok": true, "migration": record })),
            Err(Error(s, c)) => json_response(req, s, json!({ "error": c })),
        }
    }

    fn handle_sso_mint(&self, mut req: tiny_http::Request, ip: &str) {
        if let Err(retry) = self.check_rate("auth", ip, self.policy.auth_per_ip) {
            return rate_limited_response(req, retry);
        }
        let token = bearer_token(&req).to_owned();
        let now = self.clock.now_secs();
        let res = read_json_body(&mut req).and_then(|body| {
            let sid = body["server_id"].as_str().ok_or(Error(400, "invalid_input"))?;
            let play_url = self
                .static_specs
                .iter()
                .find(|s| s.id == sid && s.kind == "dmrun" && s.play_url.is_some())
                .and_then(|s| s.play_url.clone())
                .or_else(|| {
                    let dyn_dir = self.dynamic.read().unwrap();
                    dyn_dir
                        .entries
                        .get(sid)
                        .filter(|e| e.expires_at > now && matches!(e.server.kind.as_str(), "dmrun" | "hybrid"))
                        .and_then(|e| e.server.play_url.clone())
                })
                .ok_or(Error(404, "not_found"))?;
            let code = self.auth.hub_mint_sso(&token, sid)?;
            let base = play_url.split('#').next().unwrap_or(&play_url);
            Ok(json!({ "redirect_url": format!("{base}#hub-code={code}") }))
        });
        match res {
            Ok(v) => json_response(req, 200, v),
            Err(Error(s, c)) => json_response(req, s, json!({ "error": c })),
        }
    }

    fn handle_sso_exchange(&self, mut req: tiny_http::Request, ip: &str) {
        if let Err(retry) = self.check_rate("auth", ip, self.policy.auth_per_ip) {
            return rate_limited_response(req, retry);
        }
        let secret = bearer_token(&req).to_owned();
        let now = self.clock.now_secs();
        let server_id = self
            .static_specs
            .iter()
            .find(|s| {
                s.secret
                    .as_deref()
                    .is_some_and(|sec| !sec.is_empty() && constant_time_secret_eq(sec, &secret))
            })
            .map(|s| s.id.clone())
            .or_else(|| {
                if secret.is_empty() {
                    None
                } else {
                    self.dynamic.read().unwrap().find_by_token(&secret, now)
                }
            });
        let res = match server_id {
            None => Err(Error(401, "invalid_credentials")),
            Some(sid) => read_json_body(&mut req).and_then(|body| {
                let code = body["code"].as_str().ok_or(Error(400, "invalid_input"))?;
                self.auth.hub_exchange_sso(&sid, code)
            }),
        };
        match res {
            Ok(v) => json_response(req, 200, v),
            Err(Error(s, c)) => json_response(req, s, json!({ "error": c })),
        }
    }

    fn handle_request(&self, mut req: tiny_http::Request, ip: &str) {
        let full_url = req.url().to_owned();
        let (path, query) = full_url.split_once('?').unwrap_or((&full_url, ""));
        match (req.method(), path) {
            (&tiny_http::Method::Get, "/" | "/api/hub") => {
                let now = self.clock.now_secs();
                let static_count = self.static_cache.read().unwrap().len();
                let dyn_count = {
                    let mut d = self.dynamic.write().unwrap();
                    d.prune_expired(now);
                    d.entries.len()
                };
                json_response(
                    req,
                    200,
                    json!({
                        "service": "dmrun-hub",
                        "protocol": "dmrun-hub/v1",
                        "byond_url": self.byond_url,
                        "servers": { "static": static_count, "dynamic": dyn_count },
                        "endpoints": {
                            "servers": "/api/hub/servers",
                            "directory": "/api/v1/servers",
                            "register": "/api/hub/servers/register",
                            "heartbeat": "/api/hub/servers/heartbeat",
                            "unregister": "/api/hub/servers/unregister",
                            "byond_migration_start": "/api/hub/accounts/byond-migration/start",
                            "byond_migration_verify": "/api/hub/accounts/byond-migration/verify",
                            "byond_migration_attest": "/api/hub/accounts/byond-migration/attest",
                            "byond_migration_status": "/api/hub/accounts/byond-migration/status",
                            "byond_migration_revoke": "/api/hub/accounts/byond-migration/revoke",
                            "sso_mint": "/api/sso/mint",
                            "sso_exchange": "/api/sso/exchange",
                        },
                    }),
                );
            }
            (&tiny_http::Method::Get, "/api/config") => {
                json_response(
                    req,
                    200,
                    json!({
                        "byond_url": self.byond_url,
                        "mail_enabled": auth::config(Some(&self.auth))["mail_enabled"],
                        "federation_enabled": true,
                        "register_key_required": self.register_key.as_ref().is_some_and(|s| !s.is_empty()),
                    }),
                );
            }
            (&tiny_http::Method::Get, "/api/servers" | "/api/hub/servers") => {
                self.handle_list_servers(req, query, ip, false);
            }
            (&tiny_http::Method::Get, "/api/v1/servers" | "/servers.json") => {
                let filters = if path == "/servers.json" { "" } else { query };
                self.handle_list_servers(req, filters, ip, true);
            }
            (&tiny_http::Method::Post, "/api/hub/servers/register") => {
                self.handle_register_server(req, ip);
            }
            (&tiny_http::Method::Post, "/api/hub/servers/heartbeat") => {
                self.handle_heartbeat(req, ip);
            }
            (&tiny_http::Method::Delete | &tiny_http::Method::Post, "/api/hub/servers/unregister") => {
                self.handle_unregister(req, None, query, ip);
            }
            (&tiny_http::Method::Delete, p) if p.starts_with("/api/hub/servers/") => {
                let id = p.trim_start_matches("/api/hub/servers/");
                if id.is_empty() || id.contains('/') {
                    json_response(req, 404, json!({ "error": "not_found" }));
                } else {
                    self.handle_unregister(req, Some(id), query, ip);
                }
            }
            (&tiny_http::Method::Post, "/api/hub/accounts/byond-migration/start") => {
                self.handle_migration_start(req, ip);
            }
            (&tiny_http::Method::Post, "/api/hub/accounts/byond-migration/verify") => {
                self.handle_migration_verify(req, ip);
            }
            (&tiny_http::Method::Post, "/api/hub/accounts/byond-migration/attest") => {
                self.handle_migration_attest(req, ip);
            }
            (&tiny_http::Method::Get, "/api/hub/accounts/byond-migration/status") => {
                self.handle_migration_status(req, query, ip);
            }
            (
                &tiny_http::Method::Post | &tiny_http::Method::Delete,
                "/api/hub/accounts/byond-migration/revoke" | "/api/hub/accounts/byond-migration",
            ) => {
                self.handle_migration_revoke(req, query, ip);
            }
            (&tiny_http::Method::Get, "/api/auth/me") => {
                if let Err(retry) = self.check_rate("auth", ip, self.policy.auth_per_ip) {
                    return rate_limited_response(req, retry);
                }
                match self.auth.request("me", bearer_token(&req), &Value::Null, ip) {
                    Ok(v) => json_response(req, 200, v),
                    Err(Error(s, c)) => json_response(req, s, json!({ "error": c })),
                }
            }
            (&tiny_http::Method::Post, "/api/auth/logout") => {
                if let Err(retry) = self.check_rate("auth", ip, self.policy.auth_per_ip) {
                    return rate_limited_response(req, retry);
                }
                match self.auth.request("logout", bearer_token(&req), &Value::Null, ip) {
                    Ok(v) => json_response(req, 200, v),
                    Err(Error(s, c)) => json_response(req, s, json!({ "error": c })),
                }
            }
            (
                &tiny_http::Method::Post,
                p @ ("/api/auth/register"
                | "/api/auth/login"
                | "/api/auth/send-code"
                | "/api/auth/reset-password"
                | "/api/auth/change-password"
                | "/api/auth/byond/redeem"),
            ) => {
                if let Err(retry) = self.check_rate("auth", ip, self.policy.auth_per_ip) {
                    return rate_limited_response(req, retry);
                }
                let sub = p.trim_start_matches("/api/auth/");
                let token = bearer_token(&req).to_owned();
                let res = read_json_body(&mut req).and_then(|body| self.auth.request(sub, &token, &body, ip));
                match res {
                    Ok(v) => json_response(req, 200, v),
                    Err(Error(s, c)) => json_response(req, s, json!({ "error": c })),
                }
            }
            (&tiny_http::Method::Post, "/api/auth/byond/start") => {
                if let Err(retry) = self.check_rate("auth", ip, self.policy.auth_per_ip) {
                    return rate_limited_response(req, retry);
                }
                let token = bearer_token(&req).to_owned();
                let body = read_json_body(&mut req).unwrap_or(Value::Null);
                let mode = body["mode"].as_str().unwrap_or("login");
                match self
                    .auth
                    .byond_web_start(mode, (!token.is_empty()).then_some(token.as_str()), ip)
                {
                    Ok(mut v) => {
                        v["byond_url"] = json!(self.byond_url);
                        json_response(req, 200, v);
                    }
                    Err(Error(s, c)) => json_response(req, s, json!({ "error": c })),
                }
            }
            (&tiny_http::Method::Get, "/api/auth/byond/poll") => {
                if let Err(retry) = self.check_rate("auth", ip, self.policy.auth_per_ip) {
                    return rate_limited_response(req, retry);
                }
                let sid = query
                    .split('&')
                    .find_map(|p| p.strip_prefix("session="))
                    .unwrap_or("");
                match self.auth.byond_web_poll(sid, ip) {
                    Ok(v) => json_response(req, 200, v),
                    Err(Error(s, c)) => json_response(req, s, json!({ "error": c })),
                }
            }
            (&tiny_http::Method::Post, "/api/sso/mint") => self.handle_sso_mint(req, ip),
            (&tiny_http::Method::Post, "/api/sso/exchange") => self.handle_sso_exchange(req, ip),
            _ => json_response(req, 404, json!({ "error": "not_found" })),
        }
    }
}

pub fn run(cfg: HubConfig) -> anyhow::Result<()> {
    let db_path = match dmrun_core::settings::env_var("DMRUN_AUTH_DB").ok().filter(|v| !v.is_empty()) {
        Some(p) => PathBuf::from(p),
        None => cfg.data_dir.join("auth.sqlite"),
    };
    let migrations_path = cfg.data_dir.join("hub-migrations.sqlite");
    let auth = Arc::new(Auth::open_hub(&db_path, cfg.byond_port)?);
    let migrations = Arc::new(MigrationStore::open(migrations_path)?);
    let static_specs = Arc::new(load_servers(&cfg.servers_file)?);
    let static_cache = Arc::new(RwLock::new(Vec::<PublicServer>::new()));
    let dynamic = Arc::new(RwLock::new(DynamicDirectory::default()));
    let clock = Arc::new(HubClock::new());

    let agent = ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .timeout_connect(Duration::from_secs(3))
        .timeout(Duration::from_secs(3))
        .build();
    *static_cache.write().unwrap() = poll_all_servers(&static_specs, &agent, clock.now_secs());

    let poll_specs = static_specs.clone();
    let poll_cache = static_cache.clone();
    let poll_dynamic = dynamic.clone();
    let poll_clock = clock.clone();
    std::thread::Builder::new()
        .name("dmrun-hub-poll".into())
        .spawn(move || loop {
            std::thread::sleep(Duration::from_secs(15));
            let now = poll_clock.now_secs();
            let fresh = poll_all_servers(&poll_specs, &agent, now);
            *poll_cache.write().unwrap() = fresh;
            poll_dynamic.write().unwrap().prune_expired(now);
        })?;

    let state = Arc::new(HubState {
        auth,
        static_specs,
        static_cache,
        dynamic,
        limiter: Arc::new(RateLimiter::new()),
        policy: RatePolicy::default(),
        migrations,
        clock,
        byond_url: cfg.byond_url,
        register_key: dmrun_core::settings::env_var("DMRUN_HUB_REGISTER_KEY")
            .ok()
            .filter(|v| !v.is_empty()),
        admin_token: dmrun_core::settings::env_var("DMRUN_HUB_ADMIN_TOKEN")
            .ok()
            .filter(|v| !v.is_empty()),
    });

    let addr = SocketAddr::new(cfg.bind, cfg.http_port);
    let listener = dmrun_core::http_listener::http_listener(addr)?;
    let server = tiny_http::Server::from_listener(listener, None).map_err(|e| anyhow::anyhow!("{e}"))?;
    eprintln!(
        "[hub] JSON API & federated directory listening on http://{addr}/ (static_servers={})",
        state.static_specs.len()
    );
    let bind_loopback = cfg.bind.is_loopback();
    serve_requests(&server, &state, bind_loopback)
}

fn serve_requests(server: &tiny_http::Server, state: &HubState, bind_loopback: bool) -> anyhow::Result<()> {
    use std::sync::mpsc::{sync_channel, TrySendError};

    let workers = std::thread::available_parallelism().map_or(4, usize::from).clamp(4, 32);
    std::thread::scope(|scope| {
        let (tx, rx) = sync_channel::<(Instant, tiny_http::Request)>(MAX_HUB_CONCURRENT_REQUESTS - workers);
        let rx = Arc::new(Mutex::new(rx));
        for i in 0..workers {
            let rx = Arc::clone(&rx);
            std::thread::Builder::new().name(format!("dmrun-hub-{i}")).spawn_scoped(scope, move || loop {
                // Release the receiver before doing any socket or database work.
                let next = rx.lock().unwrap().recv();
                let Ok((queued, req)) = next else { break };
                if queued.elapsed() >= HUB_QUEUE_TIMEOUT {
                    json_response(req, 503, json!({ "error": "server_busy" }));
                    continue;
                }
                let ip = client_ip(&req, bind_loopback);
                state.handle_request(req, &ip);
            })?;
        }
        drop(rx);
        for req in server.incoming_requests() {
            match tx.try_send((Instant::now(), req)) {
                Ok(()) => {}
                Err(TrySendError::Full((_, req))) => {
                    json_response(req, 503, json!({ "error": "server_busy" }));
                }
                Err(TrySendError::Disconnected(_)) => anyhow::bail!("hub workers stopped"),
            }
        }
        // Dropping the sender lets all scoped workers drain and exit.
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    struct TestHub {
        _dir: tempfile::TempDir,
        base_url: String,
        state: Arc<HubState>,
        server: Arc<tiny_http::Server>,
        handle: Option<thread::JoinHandle<()>>,
    }

    impl TestHub {
        fn start(policy: RatePolicy, admin_token: Option<&str>) -> Self {
            Self::start_with_specs(policy, admin_token, Vec::new())
        }

        fn start_with_specs(
            policy: RatePolicy,
            admin_token: Option<&str>,
            static_specs: Vec<ServerSpec>,
        ) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let auth = Arc::new(Auth::open_hub(&dir.path().join("auth.sqlite"), Some(8382)).unwrap());
            let migrations = Arc::new(MigrationStore::open(dir.path().join("hub-migrations.sqlite")).unwrap());
            let state = Arc::new(HubState {
                auth,
                static_specs: Arc::new(static_specs),
                static_cache: Arc::new(RwLock::new(Vec::new())),
                dynamic: Arc::new(RwLock::new(DynamicDirectory::default())),
                limiter: Arc::new(RateLimiter::new()),
                policy,
                migrations,
                clock: Arc::new(HubClock::new()),
                byond_url: "byond://auth.example:8382".into(),
                register_key: None,
                admin_token: admin_token.map(str::to_owned),
            });
            let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
            let addr = server.server_addr().to_ip().unwrap();
            let server = Arc::new(server);
            let worker_server = Arc::clone(&server);
            let worker_state = state.clone();
            let handle = thread::spawn(move || {
                serve_requests(&worker_server, &worker_state, true).unwrap();
            });
            Self {
                _dir: dir,
                base_url: format!("http://{addr}"),
                state,
                server,
                handle: Some(handle),
            }
        }

        fn call(
            &self,
            method: &str,
            path: &str,
            headers: &[(&str, &str)],
            body: Option<Value>,
        ) -> (u16, HashMap<String, String>, Value) {
            let mut req = ureq::request(method, &format!("{}{path}", self.base_url));
            for (k, v) in headers {
                req = req.set(k, v);
            }
            let resp = if let Some(b) = body {
                req.set("Content-Type", "application/json")
                    .send_string(&b.to_string())
            } else {
                req.call()
            };
            let resp = match resp {
                Ok(r) | Err(ureq::Error::Status(_, r)) => r,
                Err(e) => panic!("transport error on {method} {path}: {e}"),
            };
            let status = resp.status();
            let mut hdrs = HashMap::new();
            for name in resp.headers_names() {
                if let Some(v) = resp.header(&name) {
                    hdrs.insert(name.to_ascii_lowercase(), v.to_owned());
                }
            }
            let mut raw = String::new();
            resp.into_reader().read_to_string(&mut raw).unwrap();
            let json = serde_json::from_str(&raw).unwrap_or(Value::Null);
            (status, hdrs, json)
        }
    }

    impl Drop for TestHub {
        fn drop(&mut self) {
            self.server.unblock();
            if let Some(h) = self.handle.take() {
                let _ = h.join();
            }
        }
    }

    #[test]
    fn full_rate_shard_keeps_existing_keys_and_bounds_new_ones() {
        let limiter = RateLimiter::new();
        for n in 0..MAX_RATE_BUCKETS * 2 {
            limiter.check("ip", &n.to_string(), 1, 60_000, 100_000).unwrap();
        }
        for shard in &limiter.buckets {
            let key = {
                let buckets = shard.lock().unwrap();
                assert!(buckets.len() <= MAX_RATE_BUCKETS / RATE_SHARDS);
                buckets.keys().next().unwrap()[3..].to_string()
            };
            assert_eq!(limiter.check("ip", &key, 1, 60_000, 101_000), Err(59));
            assert_eq!(limiter.check("ip", &key, 1, 60_000, 160_000), Ok(0));
        }
    }

    #[test]
    fn static_dmrun_poll_honors_closed_admission_and_accepts_legacy_status() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let url = format!("http://{}/status", server.server_addr().to_ip().unwrap());
        let worker = thread::spawn(move || {
            for body in [
                json!({"players": 0, "admission_open": false}),
                json!({"players": 0, "name": "Legacy"}),
                json!({"players": 4, "admission_open": true}),
                json!({"players": 2, "admission_open": "false"}),
            ] {
                let req = server.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
                req.respond(tiny_http::Response::from_string(body.to_string())).unwrap();
            }
        });
        let agent = ureq::AgentBuilder::new().try_proxy_from_env(false)
            .timeout(Duration::from_secs(5)).build();
        assert_eq!(poll_dmrun(&agent, &url), None);
        assert_eq!(poll_dmrun(&agent, &url), Some((0, Some("Legacy".into()))));
        assert_eq!(poll_dmrun(&agent, &url), Some((4, None)));
        assert_eq!(poll_dmrun(&agent, &url), Some((2, None)));
        worker.join().unwrap();
    }

    #[test]
    fn launcher_skips_zero_port_before_falling_back_without_changing_legacy_registration() {
        let hub = TestHub::start(RatePolicy::default(), None);
        for body in [
            json!({"id":"primary","name":"Primary","play_url":"https://primary.test:0/",
                "bridge_url":"https://bridge.test/path/","players":4}),
            json!({"id":"native","name":"Native","play_url":"https://invalid.test:0/",
                "host":"native.test","byond_port":8382,"players":2}),
            json!({"id":"invalid","name":"Invalid","play_url":"http://invalid.test:0/"}),
        ] {
            let (status, _, _) = hub.call("POST", "/api/hub/servers/register", &[], Some(body));
            assert_eq!(status, 201);
        }
        let (_, _, response) = hub.call("GET", "/api/v1/servers", &[], None);
        let servers = response["servers"].as_array().unwrap();
        assert_eq!(servers.len(), 2, "{response}");
        assert_eq!(servers[0]["address"], "https://bridge.test/path/");
        assert_eq!(servers[0]["web_url"], servers[0]["address"]);
        assert_eq!(servers[1]["address"], "byond://native.test:8382");
        assert!(servers[1]["web_url"].is_null());
        let (_, _, legacy) = hub.call("GET", "/api/hub/servers", &[], None);
        assert_eq!(legacy["total"], 3);
        assert!(legacy["servers"].as_array().unwrap().iter()
            .any(|s| s["play_url"] == "https://primary.test:0/"));
    }

    #[test]
    fn launcher_directory_handles_http_and_byond_without_changing_legacy_api() {
        let hub = TestHub::start(RatePolicy::default(), None);
        for body in [
            json!({"id":"web","name":"Station","play_url":"https://example.test/","players":2,
                   "tags":["rp","cn"], "description":"测试服", "ttl_seconds":45}),
            json!({"id":"classic","name":"Classic","kind":"byond","host":"::1","port":8382,
                   "bridge_url":"https://bridge.example.test/","players":5,"ttl_seconds":45}),
            json!({"id":"bad","name":"No target","kind":"byond","host":"bad/path","port":1234}),
            json!({"id":"busy","name":"Draining","play_url":"https://busy.test/","status":"draining"}),
        ] {
            let (status, _, _) = hub.call("POST", "/api/hub/servers/register", &[], Some(body));
            assert_eq!(status, 201);
        }
        let (status, _, response) = hub.call("GET", "/api/v1/servers", &[], None);
        assert_eq!(status, 200);
        assert_eq!(response["schema_version"], 1);
        assert_eq!(response["mirrors"], json!([]));
        let servers = response["servers"].as_array().unwrap();
        assert_eq!(servers.len(), 2, "{response}");
        assert_eq!(servers[0]["address"], "byond://[::1]:8382");
        assert_eq!(servers[0]["web_url"], "https://bridge.example.test/");
        assert_eq!(servers[1]["address"], "https://example.test/");
        assert_eq!(servers[1]["web_url"], servers[1]["address"]);
        assert_eq!(servers[1]["max_players"], 0);
        assert_eq!(servers[1]["tagline"], "测试服");
        assert!(servers[1]["last_seen_ms"].as_u64().unwrap() > 1_000_000_000_000);
        assert!(response["generated_at"].as_u64() >= servers[1]["last_seen_ms"].as_u64());
        assert!(!response.to_string().contains("token"));
        let (_, _, filtered) = hub.call("GET", "/api/v1/servers?tag=rp,CN&q=Station", &[], None);
        assert_eq!(filtered["servers"], json!([servers[1]]));
        let (_, _, all) = hub.call("GET", "/servers.json?tag=other", &[], None);
        assert_eq!(all["servers"], response["servers"]);
        let (_, _, legacy) = hub.call("GET", "/api/hub/servers", &[], None);
        assert_eq!(legacy["total"], 4);
        assert!(legacy["generated_at"].as_u64().unwrap() < 1_000_000_000_000);
        hub.state.clock.advance_secs(46);
        assert_eq!(hub.call("GET", "/api/v1/servers", &[], None).2["servers"], json!([]));
    }

    #[test]
    fn dynamic_registration_heartbeat_unregister_and_ttl_expiry() {
        let hub = TestHub::start(RatePolicy::default(), None);

        // Discovery root serves clean JSON, no HTML dependency.
        let (status, _, root) = hub.call("GET", "/", &[], None);
        assert_eq!(status, 200);
        assert_eq!(root["service"], "dmrun-hub");

        // 1. Register server A with 45s TTL.
        let (status, _, reg) = hub.call(
            "POST",
            "/api/hub/servers/register",
            &[],
            Some(json!({
                "id": "nova-alpha",
                "name": "Nova Alpha",
                "kind": "dmrun",
                "play_url": "https://nova.example.com/",
                "mode": "Extended",
                "tags": ["RP", "zh-cn"],
                "players": 12,
                "max_players": 100,
                "ttl_seconds": 45
            })),
        );
        assert_eq!(status, 201);
        let tok_a = reg["server_token"].as_str().unwrap().to_owned();
        assert_eq!(reg["server_id"], "nova-alpha");
        assert_eq!(reg["ttl_seconds"], 45);
        assert_eq!(reg["server"]["tags"], json!(["rp", "zh-cn"]));

        // Duplicate registration without token is rejected with 409.
        let (status, _, dup) = hub.call(
            "POST",
            "/api/hub/servers/register",
            &[],
            Some(json!({ "id": "nova-alpha", "name": "Hijack" })),
        );
        assert_eq!(status, 409);
        assert_eq!(dup["error"], "server_already_registered");

        // 2. Heartbeat with wrong token -> 401.
        let (status, _, _) = hub.call(
            "POST",
            "/api/hub/servers/heartbeat",
            &[("Authorization", "Bearer deadbeef")],
            Some(json!({ "server_id": "nova-alpha", "players": 99 })),
        );
        assert_eq!(status, 401);

        // 3. Valid heartbeat updates telemetry and extends expiry.
        hub.state.clock.advance_secs(30);
        let (status, _, hb) = hub.call(
            "POST",
            "/api/hub/servers/heartbeat",
            &[("Authorization", &format!("Bearer {tok_a}"))],
            Some(json!({
                "server_id": "nova-alpha",
                "players": 47,
                "mode": "Secret",
                "map_name": "MetaStation",
                "uptime_seconds": 3600
            })),
        );
        assert_eq!(status, 200);
        assert_eq!(hb["server"]["players"], 47);
        assert_eq!(hb["server"]["mode"], "Secret");
        assert_eq!(hb["server"]["map_name"], "MetaStation");
        assert_eq!(hb["server"]["uptime_seconds"], 3600);

        // 4. Register server B (30s TTL) and verify TTL expiration purges B while A survives.
        let (status, _, reg_b) = hub.call(
            "POST",
            "/api/hub/servers/register",
            &[],
            Some(json!({
                "id": "ephemeral-beta",
                "name": "Ephemeral Beta",
                "players": 5,
                "ttl_seconds": 30
            })),
        );
        assert_eq!(status, 201);
        let _tok_b = reg_b["server_token"].as_str().unwrap().to_owned();

        hub.state.clock.advance_secs(35);
        let (status, _, list) = hub.call("GET", "/api/hub/servers", &[], None);
        assert_eq!(status, 200);
        assert_eq!(list["total"], 1);
        assert_eq!(list["servers"][0]["id"], "nova-alpha");

        // 5. Advance past A's remaining 10s TTL -> A expires too.
        hub.state.clock.advance_secs(15);
        let (status, _, list) = hub.call("GET", "/api/hub/servers", &[], None);
        assert_eq!(status, 200);
        assert_eq!(list["total"], 0);

        // 6. Register again and cleanly DELETE /api/hub/servers/unregister.
        let (status, _, reg_c) = hub.call(
            "POST",
            "/api/hub/servers/register",
            &[],
            Some(json!({ "id": "gamma-one", "name": "Gamma One", "players": 3 })),
        );
        assert_eq!(status, 201);
        let tok_c = reg_c["server_token"].as_str().unwrap().to_owned();

        let (status, _, _) = hub.call(
            "DELETE",
            "/api/hub/servers/unregister?server_id=gamma-one",
            &[("Authorization", "Bearer wrong")],
            None,
        );
        assert_eq!(status, 401);

        let (status, _, unreg) = hub.call(
            "DELETE",
            "/api/hub/servers/unregister?server_id=gamma-one",
            &[("Authorization", &format!("Bearer {tok_c}"))],
            None,
        );
        assert_eq!(status, 200);
        assert_eq!(unreg["unregistered"], true);

        let (status, _, list) = hub.call("GET", "/api/hub/servers", &[], None);
        assert_eq!(status, 200);
        assert_eq!(list["total"], 0);
    }

    #[test]
    fn directory_filtering_and_sorting() {
        let hub = TestHub::start(RatePolicy::default(), None);

        let servers = [
            json!({
                "id": "srv-high-players",
                "name": "Charlie Station",
                "kind": "dmrun",
                "status": "online",
                "mode": "Secret",
                "tags": ["rp", "zh", "tg"],
                "players": 85,
                "uptime_seconds": 1200
            }),
            json!({
                "id": "srv-high-uptime",
                "name": "Alpha Classic",
                "kind": "hybrid",
                "status": "online",
                "mode": "Extended",
                "tags": ["rp", "en"],
                "players": 20,
                "uptime_seconds": 90_000
            }),
            json!({
                "id": "srv-draining",
                "name": "Bravo Restarting",
                "kind": "dmrun",
                "status": "draining",
                "mode": "Secret",
                "tags": ["zh", "classic"],
                "players": 40,
                "uptime_seconds": 50_000
            }),
        ];
        for s in servers {
            let (status, _, _) = hub.call("POST", "/api/hub/servers/register", &[], Some(s));
            assert_eq!(status, 201);
        }

        // Default sort: players desc
        let (status, _, list) = hub.call("GET", "/api/hub/servers", &[], None);
        assert_eq!(status, 200);
        let ids: Vec<&str> = list["servers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec!["srv-high-players", "srv-draining", "srv-high-uptime"]);

        // Sort by uptime desc
        let (_, _, list) = hub.call("GET", "/api/hub/servers?sort=uptime", &[], None);
        let ids: Vec<&str> = list["servers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec!["srv-high-uptime", "srv-draining", "srv-high-players"]);

        // Filter by status=online & tag=rp & mode=secret
        let (_, _, list) = hub.call(
            "GET",
            "/api/hub/servers?status=online&tag=rp&mode=secret",
            &[],
            None,
        );
        assert_eq!(list["total"], 1);
        assert_eq!(list["servers"][0]["id"], "srv-high-players");

        // Multi-tag filter: tag=rp,zh
        let (_, _, list) = hub.call("GET", "/api/hub/servers?tag=rp,zh", &[], None);
        assert_eq!(list["total"], 1);
        assert_eq!(list["servers"][0]["id"], "srv-high-players");

        // Filter by status=draining
        let (_, _, list) = hub.call("GET", "/api/hub/servers?status=draining", &[], None);
        assert_eq!(list["total"], 1);
        assert_eq!(list["servers"][0]["id"], "srv-draining");
    }

    #[test]
    fn per_ip_and_per_server_rate_limiting_returns_429_and_retry_after() {
        let policy = RatePolicy {
            register_per_ip: (2, 60_000),
            heartbeat_per_server: (2, 60_000),
            heartbeat_per_ip: (10, 60_000),
            directory_per_ip: (3, 60_000),
            migration_per_ip: (10, 60_000),
            auth_per_ip: (20, 60_000),
        };
        let hub = TestHub::start(policy, None);

        // Per-IP registration rate limit (limit 2 / 60s).
        let (s1, _, r1) = hub.call(
            "POST",
            "/api/hub/servers/register",
            &[("X-Real-IP", "198.51.100.10")],
            Some(json!({ "id": "rate-a", "name": "Rate A" })),
        );
        assert_eq!(s1, 201);
        let tok_a = r1["server_token"].as_str().unwrap().to_owned();

        let (s2, _, _) = hub.call(
            "POST",
            "/api/hub/servers/register",
            &[("X-Real-IP", "198.51.100.10")],
            Some(json!({ "id": "rate-b", "name": "Rate B" })),
        );
        assert_eq!(s2, 201);

        let (s3, hdrs, body) = hub.call(
            "POST",
            "/api/hub/servers/register",
            &[("X-Real-IP", "198.51.100.10")],
            Some(json!({ "id": "rate-c", "name": "Rate C" })),
        );
        assert_eq!(s3, 429);
        assert_eq!(body["error"], "rate_limited");
        let retry: u64 = hdrs.get("retry-after").expect("Retry-After header").parse().unwrap();
        assert!((1..=60).contains(&retry));

        // Distinct IP is unaffected.
        let (s_other, _, _) = hub.call(
            "POST",
            "/api/hub/servers/register",
            &[("X-Real-IP", "198.51.100.20")],
            Some(json!({ "id": "rate-other", "name": "Rate Other" })),
        );
        assert_eq!(s_other, 201);

        // Per-server heartbeat rate limit (limit 2 / 60s even across rotating IPs).
        for (i, ip) in ["203.0.113.1", "203.0.113.2", "203.0.113.3"].iter().enumerate() {
            let (status, hdrs, _) = hub.call(
                "POST",
                "/api/hub/servers/heartbeat",
                &[
                    ("X-Real-IP", ip),
                    ("Authorization", &format!("Bearer {tok_a}")),
                ],
                Some(json!({ "server_id": "rate-a", "players": i as u64 })),
            );
            if i < 2 {
                assert_eq!(status, 200);
            } else {
                assert_eq!(status, 429);
                assert!(hdrs.contains_key("retry-after"));
            }
        }

        // Advance past window -> requests succeed again.
        hub.state.clock.advance_secs(61);
        let (status, _, _) = hub.call(
            "POST",
            "/api/hub/servers/register",
            &[("X-Real-IP", "198.51.100.10")],
            Some(json!({ "id": "rate-after-window", "name": "Recovered" })),
        );
        assert_eq!(status, 201);
    }

    #[test]
    fn unified_account_byond_migration_audit_persistence_and_sso() {
        let trusted_server_secret = "static-trusted-server-secret-99";
        let hub = TestHub::start_with_specs(
            RatePolicy::default(),
            Some("super-admin-token"),
            vec![ServerSpec {
                id: "trusted-ss13".into(),
                name: "Trusted SS13".into(),
                kind: "dmrun".into(),
                description: String::new(),
                play_url: Some("https://trusted.example/".into()),
                status_url: None,
                host: None,
                port: None,
                bridge_url: None,
                secret: Some(trusted_server_secret.into()),
                tags: Vec::new(),
                region: None,
            }],
        );

        // Register two DMRun accounts via Hub auth API.
        let (status, _, u1) = hub.call(
            "POST",
            "/api/auth/register",
            &[],
            Some(json!({
                "email": "alice@example.com",
                "key": "AliceNova",
                "password": "StrongPassword123!"
            })),
        );
        assert_eq!(status, 200);
        let token1 = u1["session_token"].as_str().unwrap().to_owned();

        let (status, _, u2) = hub.call(
            "POST",
            "/api/auth/register",
            &[],
            Some(json!({
                "email": "bob@example.com",
                "key": "BobNova",
                "password": "StrongPassword123!"
            })),
        );
        assert_eq!(status, 200);
        let token2 = u2["session_token"].as_str().unwrap().to_owned();

        // Register a dynamic community server to attest BYOND ownership & test SSO.
        let (status, _, srv) = hub.call(
            "POST",
            "/api/hub/servers/register",
            &[],
            Some(json!({
                "id": "community-ss13",
                "name": "Community SS13",
                "kind": "dmrun",
                "play_url": "https://play.community.example/"
            })),
        );
        assert_eq!(status, 201);
        let srv_token = srv["server_token"].as_str().unwrap().to_owned();

        // 1. Alice starts legacy BYOND migration for "Legacy Captain".
        let (status, _, start) = hub.call(
            "POST",
            "/api/hub/accounts/byond-migration/start",
            &[("Authorization", &format!("Bearer {token1}"))],
            Some(json!({ "byond_key": "Legacy Captain" })),
        );
        assert_eq!(status, 201);
        let mig_id = start["migration"]["id"].as_str().unwrap().to_owned();
        let code = start["challenge_code"].as_str().unwrap().to_owned();
        assert_eq!(start["migration"]["verification_state"], "pending");
        assert_eq!(start["migration"]["legacy_byond_ckey"], "legacycaptain");
        assert!(start["migration"]["created_at"].as_u64().unwrap() > 0);
        assert!(start["migration"]["verified_at"].is_null());

        // Self-verify without BYOND link is rejected (no self-attestation bypass).
        let (status, _, self_v) = hub.call(
            "POST",
            "/api/hub/accounts/byond-migration/verify",
            &[("Authorization", &format!("Bearer {token1}"))],
            Some(json!({ "migration_id": mig_id, "challenge_code": code })),
        );
        assert_eq!(status, 409);
        assert_eq!(self_v["error"], "byond_verification_required");

        // Self-registered dynamic server_token MUST NOT be trusted to attest BYOND ownership
        // or query privileged legacy_byond_ckey migration records (prevents forgery).
        let (status, _, untrusted_att) = hub.call(
            "POST",
            "/api/hub/accounts/byond-migration/attest",
            &[("Authorization", &format!("Bearer {srv_token}"))],
            Some(json!({
                "migration_id": mig_id,
                "challenge_code": code,
                "verified_byond_key": "Legacy Captain"
            })),
        );
        assert_eq!(status, 401);
        assert_eq!(untrusted_att["error"], "invalid_credentials");

        let (status, _, untrusted_lookup) = hub.call(
            "GET",
            "/api/hub/accounts/byond-migration/status?legacy_byond_ckey=legacycaptain",
            &[("Authorization", &format!("Bearer {srv_token}"))],
            None,
        );
        assert_eq!(status, 401);
        assert_eq!(untrusted_lookup["error"], "invalid_credentials");

        // Wrong challenge code on attest from trusted static server -> 400 invalid_code.
        let (status, _, bad_code) = hub.call(
            "POST",
            "/api/hub/accounts/byond-migration/attest",
            &[("Authorization", &format!("Bearer {trusted_server_secret}"))],
            Some(json!({
                "migration_id": mig_id,
                "challenge_code": "DMRUN-0000-0000",
                "verified_byond_key": "Legacy Captain"
            })),
        );
        assert_eq!(status, 400);
        assert_eq!(bad_code["error"], "invalid_code");

        // 2. Trusted static server attests verified BYOND identity -> transitions to verified with timestamp & audit log.
        let (status, _, att) = hub.call(
            "POST",
            "/api/hub/accounts/byond-migration/attest",
            &[("Authorization", &format!("Bearer {trusted_server_secret}"))],
            Some(json!({
                "migration_id": mig_id,
                "challenge_code": code,
                "verified_byond_key": "Legacy Captain"
            })),
        );
        assert_eq!(status, 200);
        assert_eq!(att["migration"]["verification_state"], "verified");
        assert_eq!(att["migration"]["verification_method"], "server_attestation");
        assert!(att["migration"]["verified_at"].as_u64().unwrap() > 0);
        let events: Vec<&str> = att["migration"]["audit_events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["event"].as_str().unwrap())
            .collect();
        assert_eq!(events, vec!["migration_started", "verification_failed", "migration_verified"]);

        // 3. Bob cannot hijack Alice's verified legacy BYOND ckey -> 409.
        let (status, _, hijack) = hub.call(
            "POST",
            "/api/hub/accounts/byond-migration/start",
            &[("Authorization", &format!("Bearer {token2}"))],
            Some(json!({ "byond_key": "legacy_captain" })),
        );
        assert_eq!(status, 409);
        assert_eq!(hijack["error"], "byond_ckey_already_migrated");

        // 4. Trusted static server queries verified legacy binding -> resolves to Alice's DMRun account.
        let (status, _, lookup) = hub.call(
            "GET",
            "/api/hub/accounts/byond-migration/status?legacy_byond_ckey=legacycaptain",
            &[("Authorization", &format!("Bearer {trusted_server_secret}"))],
            None,
        );
        assert_eq!(status, 200);
        assert_eq!(lookup["found"], true);
        assert_eq!(lookup["migration"]["dmrun_ckey"], "alicenova");

        // 5. Persistence verified across fresh MigrationStore handle.
        let reopened = MigrationStore::open(hub._dir.path().join("hub-migrations.sqlite")).unwrap();
        let persisted = reopened.lookup_verified_by_legacy("legacycaptain").unwrap().unwrap();
        assert_eq!(persisted.dmrun_ckey, "alicenova");
        assert_eq!(persisted.verification_state, "verified");
        assert!(persisted.verified_at.is_some());

        // 6. Dynamically registered server works seamlessly with Hub SSO mint & exchange!
        let (status, _, mint) = hub.call(
            "POST",
            "/api/sso/mint",
            &[("Authorization", &format!("Bearer {token1}"))],
            Some(json!({ "server_id": "community-ss13" })),
        );
        assert_eq!(status, 200);
        let redirect = mint["redirect_url"].as_str().unwrap();
        let sso_code = redirect.split("#hub-code=").nth(1).unwrap();
        let (status, _, exchanged) = hub.call(
            "POST",
            "/api/sso/exchange",
            &[("Authorization", &format!("Bearer {srv_token}"))],
            Some(json!({ "code": sso_code })),
        );
        assert_eq!(status, 200);
        assert_eq!(exchanged["ckey"], "alicenova");

        // 7. Alice revokes her migration -> state becomes revoked with revoked_at timestamp.
        let (status, _, rev) = hub.call(
            "POST",
            "/api/hub/accounts/byond-migration/revoke",
            &[("Authorization", &format!("Bearer {token1}"))],
            Some(json!({ "migration_id": mig_id })),
        );
        assert_eq!(status, 200);
        assert_eq!(rev["migration"]["verification_state"], "revoked");
        assert!(rev["migration"]["revoked_at"].as_u64().unwrap() > 0);
    }
}
