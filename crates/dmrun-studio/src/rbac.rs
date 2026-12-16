//! Role-Based Access Control (RBAC), multi-token management, and persistent audit logging
//! for DMRun Studio.
//!
//! Backwards-compatible with the single master `--token` / `DMRUN_STUDIO_TOKEN` (which
//! authenticates as `Role::Owner` with `token_id = "root"`). Additional scoped tokens can
//! be issued, rotated, and revoked by an `Owner`, persisted with SHA-256 digests only in
//! `<data_dir>/studio-tokens.json`.

use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};

use anyhow::{bail, Context};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::auth::{generate_hex_token, hex_encode};
use crate::now_ms;

const TOKENS_FILE_NAME: &str = "studio-tokens.json";
const AUDIT_FILE_NAME: &str = "studio-audit.jsonl";
const MAX_AUDIT_IN_MEMORY: usize = 2_000;
const MAX_AUDIT_FILE_BYTES: u64 = 10 * 1024 * 1024;
const USAGE_FLUSH_INTERVAL_MS: u64 = 60_000;
const TOKEN_PREFIX_TAG: &str = "dmst_";

/// Access role assigned to a Studio token.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Full control including access token management, instance creation/deletion, and secrets.
    Owner,
    /// Server operations: lifecycle, Git/PR deploys, configs, replays, live ops, VV, audit view.
    Operator,
    /// Moderation & observation: status, logs, live players, read-only VV, replays (no delete), incidents.
    Moderator,
    /// Development & assets: Atelier, Developer tools, hot-reload, profiler, read-only VV, replays view.
    Developer,
    /// Strictly read-only visibility into allowed instances, telemetry, logs, players, and replays.
    Viewer,
}

impl Role {
    pub const ALL: &'static [Role] = &[
        Role::Owner,
        Role::Operator,
        Role::Moderator,
        Role::Developer,
        Role::Viewer,
    ];

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "owner" | "admin" | "superadmin" => Some(Self::Owner),
            "operator" | "ops" | "cohost" => Some(Self::Operator),
            "moderator" | "mod" => Some(Self::Moderator),
            "developer" | "dev" | "artist" => Some(Self::Developer),
            "viewer" | "readonly" | "read_only" => Some(Self::Viewer),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Operator => "operator",
            Self::Moderator => "moderator",
            Self::Developer => "developer",
            Self::Viewer => "viewer",
        }
    }

    pub fn has(self, perm: Permission) -> bool {
        use Permission::*;
        match self {
            Self::Owner => true,
            Self::Operator => matches!(
                perm,
                ViewFleet
                    | OperateInstance
                    | ManageGit
                    | ReadConfigs
                    | EditConfigs
                    | ViewReplays
                    | OperateReplays
                    | ManageReplays
                    | ManageHotReload
                    | ViewIncidents
                    | CaptureIncidents
                    | ViewPlayers
                    | InspectVv
                    | EditVv
                    | UseProfiler
                    | UseDeveloper
                    | UseSystem
                    | ViewAudit
            ),
            Self::Moderator => matches!(
                perm,
                ViewFleet
                    | ViewReplays
                    | OperateReplays
                    | ViewIncidents
                    | CaptureIncidents
                    | ViewPlayers
                    | InspectVv
            ),
            Self::Developer => matches!(
                perm,
                ViewFleet
                    | ReadConfigs
                    | ViewReplays
                    | ManageHotReload
                    | ViewIncidents
                    | CaptureIncidents
                    | ViewPlayers
                    | InspectVv
                    | UseProfiler
                    | UseDeveloper
                    | UseAtelier
                    | UseSystem
            ),
            Self::Viewer => matches!(
                perm,
                ViewFleet | ViewReplays | ViewIncidents | ViewPlayers
            ),
        }
    }

    pub fn permissions(self) -> Vec<&'static str> {
        Permission::ALL
            .iter()
            .copied()
            .filter(|p| self.has(*p))
            .map(Permission::as_str)
            .collect()
    }
}

/// Fine-grained Studio capability checked on every API endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Permission {
    ManageAccess,
    ViewAudit,
    ManageInstances,
    ViewFleet,
    OperateInstance,
    ManageGit,
    ReadConfigs,
    EditConfigs,
    ViewReplays,
    OperateReplays,
    ManageReplays,
    ManageHotReload,
    ViewIncidents,
    CaptureIncidents,
    ViewPlayers,
    InspectVv,
    EditVv,
    UseProfiler,
    UseDeveloper,
    UseAtelier,
    UseSystem,
}

impl Permission {
    pub const ALL: &'static [Permission] = &[
        Permission::ManageAccess,
        Permission::ViewAudit,
        Permission::ManageInstances,
        Permission::ViewFleet,
        Permission::OperateInstance,
        Permission::ManageGit,
        Permission::ReadConfigs,
        Permission::EditConfigs,
        Permission::ViewReplays,
        Permission::OperateReplays,
        Permission::ManageReplays,
        Permission::ManageHotReload,
        Permission::ViewIncidents,
        Permission::CaptureIncidents,
        Permission::ViewPlayers,
        Permission::InspectVv,
        Permission::EditVv,
        Permission::UseProfiler,
        Permission::UseDeveloper,
        Permission::UseAtelier,
        Permission::UseSystem,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ManageAccess => "manage_access",
            Self::ViewAudit => "view_audit",
            Self::ManageInstances => "manage_instances",
            Self::ViewFleet => "view_fleet",
            Self::OperateInstance => "operate_instance",
            Self::ManageGit => "manage_git",
            Self::ReadConfigs => "read_configs",
            Self::EditConfigs => "edit_configs",
            Self::ViewReplays => "view_replays",
            Self::OperateReplays => "operate_replays",
            Self::ManageReplays => "manage_replays",
            Self::ManageHotReload => "manage_hot_reload",
            Self::ViewIncidents => "view_incidents",
            Self::CaptureIncidents => "capture_incidents",
            Self::ViewPlayers => "view_players",
            Self::InspectVv => "inspect_vv",
            Self::EditVv => "edit_vv",
            Self::UseProfiler => "use_profiler",
            Self::UseDeveloper => "use_developer",
            Self::UseAtelier => "use_atelier",
            Self::UseSystem => "use_system",
        }
    }
}

/// Authenticated caller identity attached to every authorized Studio request.
#[derive(Clone, Debug, Serialize)]
pub struct Principal {
    pub token_id: String,
    pub label: String,
    pub role: Role,
    pub allowed_instances: Vec<String>,
    pub is_root: bool,
    pub permissions: Vec<&'static str>,
}

impl Principal {
    pub fn root_owner() -> Self {
        Self {
            token_id: "root".to_string(),
            label: "Master Owner".to_string(),
            role: Role::Owner,
            allowed_instances: Vec::new(),
            is_root: true,
            permissions: Role::Owner.permissions(),
        }
    }

    pub fn no_auth_owner() -> Self {
        Self {
            token_id: "no-auth".to_string(),
            label: "Local Loopback".to_string(),
            role: Role::Owner,
            allowed_instances: Vec::new(),
            is_root: true,
            permissions: Role::Owner.permissions(),
        }
    }

    pub fn has(&self, perm: Permission) -> bool {
        self.role.has(perm)
    }

    pub fn can_access_instance(&self, instance_id: &str) -> bool {
        self.allowed_instances.is_empty()
            || self.allowed_instances.iter().any(|id| id == instance_id)
    }

    pub fn is_owner(&self) -> bool {
        self.role == Role::Owner
    }
}

/// Persisted token record (never stores plaintext secrets).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TokenRecord {
    pub id: String,
    pub label: String,
    pub role: Role,
    pub token_hash: String,
    pub token_prefix: String,
    #[serde(default)]
    pub allowed_instances: Vec<String>,
    pub created_at_ms: u64,
    #[serde(default)]
    pub created_by: String,
    #[serde(default)]
    pub expires_at_ms: Option<u64>,
    #[serde(default)]
    pub revoked: bool,
    #[serde(default)]
    pub revoked_at_ms: Option<u64>,
    #[serde(default)]
    pub last_used_at_ms: Option<u64>,
    #[serde(default)]
    pub last_used_ip: Option<String>,
    #[serde(default)]
    pub use_count: u64,
}

impl TokenRecord {
    pub fn is_expired(&self, now: u64) -> bool {
        self.expires_at_ms.is_some_and(|exp| exp <= now)
    }

    pub fn is_active(&self, now: u64) -> bool {
        !self.revoked && !self.is_expired(now)
    }

    pub fn summary(&self, now: u64) -> TokenSummary {
        let status = if self.revoked {
            "revoked"
        } else if self.is_expired(now) {
            "expired"
        } else {
            "active"
        };
        TokenSummary {
            id: self.id.clone(),
            label: self.label.clone(),
            role: self.role,
            token_prefix: self.token_prefix.clone(),
            allowed_instances: self.allowed_instances.clone(),
            created_at_ms: self.created_at_ms,
            created_by: self.created_by.clone(),
            expires_at_ms: self.expires_at_ms,
            revoked: self.revoked,
            revoked_at_ms: self.revoked_at_ms,
            last_used_at_ms: self.last_used_at_ms,
            last_used_ip: self.last_used_ip.clone(),
            use_count: self.use_count,
            status: status.to_string(),
        }
    }
}

/// Public API view of an issued token (digest omitted).
#[derive(Clone, Debug, Serialize)]
pub struct TokenSummary {
    pub id: String,
    pub label: String,
    pub role: Role,
    pub token_prefix: String,
    pub allowed_instances: Vec<String>,
    pub created_at_ms: u64,
    pub created_by: String,
    pub expires_at_ms: Option<u64>,
    pub revoked: bool,
    pub revoked_at_ms: Option<u64>,
    pub last_used_at_ms: Option<u64>,
    pub last_used_ip: Option<String>,
    pub use_count: u64,
    pub status: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct CreateTokenRequest {
    pub label: String,
    pub role: String,
    #[serde(default)]
    pub allowed_instances: Vec<String>,
    /// Optional lifetime in hours (0 or None = never expires).
    #[serde(default)]
    pub expires_in_hours: Option<u64>,
    /// Optional explicit Unix ms expiry timestamp.
    #[serde(default)]
    pub expires_at_ms: Option<u64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct UpdateTokenRequest {
    pub label: Option<String>,
    pub role: Option<String>,
    pub allowed_instances: Option<Vec<String>>,
    /// Set to `Some(Some(ts))` to set expiry, `Some(None)` to clear expiry.
    pub expires_at_ms: Option<Option<u64>>,
    pub revoked: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuditEntry {
    pub seq: u64,
    pub ts_ms: u64,
    pub actor_id: String,
    pub actor_label: String,
    pub role: String,
    pub ip: String,
    pub method: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance_id: Option<String>,
    pub action: String,
    pub status: u16,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

#[derive(Clone, Debug, Default)]
pub struct AuditFilter {
    pub limit: usize,
    pub actor: Option<String>,
    pub role: Option<String>,
    pub instance_id: Option<String>,
    pub action: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct PersistedTokens {
    schema_version: u32,
    #[serde(default)]
    tokens: Vec<TokenRecord>,
}

struct AuditState {
    next_seq: u64,
    entries: VecDeque<AuditEntry>,
}

/// Thread-safe multi-token store and audit log manager.
pub struct AccessStore {
    tokens_path: PathBuf,
    audit_path: PathBuf,
    tokens: RwLock<Vec<TokenRecord>>,
    last_usage_flush_ms: Mutex<u64>,
    audit: Mutex<AuditState>,
}

impl AccessStore {
    pub fn open(data_dir: &Path) -> anyhow::Result<Self> {
        fs::create_dir_all(data_dir)
            .with_context(|| format!("create studio data dir {}", data_dir.display()))?;
        let tokens_path = data_dir.join(TOKENS_FILE_NAME);
        let audit_path = data_dir.join(AUDIT_FILE_NAME);

        let tokens = if tokens_path.is_file() {
            let raw = fs::read_to_string(&tokens_path)
                .with_context(|| format!("read {}", tokens_path.display()))?;
            let parsed: PersistedTokens = serde_json::from_str(&raw)
                .with_context(|| format!("parse {}", tokens_path.display()))?;
            parsed.tokens
        } else {
            Vec::new()
        };

        let mut entries = VecDeque::with_capacity(MAX_AUDIT_IN_MEMORY);
        let mut max_seq = 0u64;
        if audit_path.is_file() {
            if let Ok(raw) = fs::read_to_string(&audit_path) {
                for line in raw.lines() {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if let Ok(entry) = serde_json::from_str::<AuditEntry>(trimmed) {
                        max_seq = max_seq.max(entry.seq);
                        if entries.len() >= MAX_AUDIT_IN_MEMORY {
                            entries.pop_front();
                        }
                        entries.push_back(entry);
                    }
                }
            }
        }

        Ok(Self {
            tokens_path,
            audit_path,
            tokens: RwLock::new(tokens),
            last_usage_flush_ms: Mutex::new(now_ms()),
            audit: Mutex::new(AuditState {
                next_seq: max_seq + 1,
                entries,
            }),
        })
    }

    /// Authenticate a candidate token string against all active issued tokens.
    pub fn authenticate(&self, candidate: &str, client_ip: Option<&str>) -> Option<Principal> {
        if candidate.is_empty() {
            return None;
        }
        let cand_digest = sha256_hex(candidate);
        let cand_bytes = cand_digest.as_bytes();
        let now = now_ms();

        let matched_idx = {
            let guard = self.tokens.read().unwrap_or_else(|e| e.into_inner());
            let mut found = None;
            for (idx, rec) in guard.iter().enumerate() {
                if !rec.is_active(now) {
                    continue;
                }
                let rec_bytes = rec.token_hash.as_bytes();
                if rec_bytes.len() == cand_bytes.len() && bool::from(rec_bytes.ct_eq(cand_bytes)) {
                    found = Some(idx);
                }
            }
            found
        }?;

        let principal = {
            let mut guard = self.tokens.write().unwrap_or_else(|e| e.into_inner());
            let rec = guard.get_mut(matched_idx)?;
            if !rec.is_active(now) {
                return None;
            }
            rec.last_used_at_ms = Some(now);
            if let Some(ip) = client_ip.filter(|s| !s.is_empty()) {
                rec.last_used_ip = Some(ip.to_string());
            }
            rec.use_count = rec.use_count.saturating_add(1);
            let p = Principal {
                token_id: rec.id.clone(),
                label: rec.label.clone(),
                role: rec.role,
                allowed_instances: rec.allowed_instances.clone(),
                is_root: false,
                permissions: rec.role.permissions(),
            };
            let should_flush = {
                let mut last = self.last_usage_flush_ms.lock().unwrap();
                if now.saturating_sub(*last) >= USAGE_FLUSH_INTERVAL_MS {
                    *last = now;
                    true
                } else {
                    false
                }
            };
            if should_flush {
                let _ = self.save_tokens_locked(&guard);
            }
            p
        };

        Some(principal)
    }

    pub fn list_tokens(&self) -> Vec<TokenSummary> {
        let now = now_ms();
        let guard = self.tokens.read().unwrap_or_else(|e| e.into_inner());
        guard.iter().map(|r| r.summary(now)).collect()
    }

    pub fn create_token(
        &self,
        req: CreateTokenRequest,
        created_by: &str,
    ) -> anyhow::Result<(String, TokenSummary)> {
        let label = req.label.trim().to_string();
        if label.is_empty() || label.len() > 80 {
            bail!("token label must be 1..=80 characters");
        }
        let Some(role) = Role::parse(&req.role) else {
            bail!(
                "invalid role '{}'; expected owner, operator, moderator, developer, or viewer",
                req.role
            );
        };
        let now = now_ms();
        let expires_at_ms = if let Some(ts) = req.expires_at_ms {
            if ts <= now {
                bail!("expires_at_ms must be in the future");
            }
            Some(ts)
        } else if let Some(hours) = req.expires_in_hours.filter(|&h| h > 0) {
            Some(now.saturating_add(hours.saturating_mul(3_600_000)))
        } else {
            None
        };

        let allowed_instances = normalize_instance_scope(req.allowed_instances);
        let secret = format!("{TOKEN_PREFIX_TAG}{}", generate_hex_token(24));
        let token_prefix = format!("{}…", &secret[..11]);
        let token_hash = sha256_hex(&secret);
        let id = format!("tok_{}", generate_hex_token(6));

        let record = TokenRecord {
            id,
            label,
            role,
            token_hash,
            token_prefix,
            allowed_instances,
            created_at_ms: now,
            created_by: created_by.to_string(),
            expires_at_ms,
            revoked: false,
            revoked_at_ms: None,
            last_used_at_ms: None,
            last_used_ip: None,
            use_count: 0,
        };
        let summary = record.summary(now);

        let mut guard = self.tokens.write().unwrap_or_else(|e| e.into_inner());
        guard.push(record);
        self.save_tokens_locked(&guard)?;
        Ok((secret, summary))
    }

    pub fn update_token(&self, id: &str, req: UpdateTokenRequest) -> anyhow::Result<TokenSummary> {
        let now = now_ms();
        let mut guard = self.tokens.write().unwrap_or_else(|e| e.into_inner());
        let Some(rec) = guard.iter_mut().find(|r| r.id == id) else {
            bail!("token '{id}' not found");
        };
        if let Some(label) = req.label {
            let trimmed = label.trim().to_string();
            if trimmed.is_empty() || trimmed.len() > 80 {
                bail!("token label must be 1..=80 characters");
            }
            rec.label = trimmed;
        }
        if let Some(role_raw) = req.role {
            let Some(role) = Role::parse(&role_raw) else {
                bail!("invalid role '{role_raw}'");
            };
            rec.role = role;
        }
        if let Some(scope) = req.allowed_instances {
            rec.allowed_instances = normalize_instance_scope(scope);
        }
        if let Some(exp) = req.expires_at_ms {
            if let Some(ts) = exp {
                if ts <= now {
                    bail!("expires_at_ms must be in the future");
                }
            }
            rec.expires_at_ms = exp;
        }
        if let Some(revoked) = req.revoked {
            rec.revoked = revoked;
            rec.revoked_at_ms = revoked.then_some(now);
        }
        let summary = rec.summary(now);
        self.save_tokens_locked(&guard)?;
        Ok(summary)
    }

    pub fn revoke_token(&self, id: &str) -> anyhow::Result<TokenSummary> {
        self.update_token(
            id,
            UpdateTokenRequest {
                revoked: Some(true),
                ..Default::default()
            },
        )
    }

    pub fn rotate_token(&self, id: &str) -> anyhow::Result<(String, TokenSummary)> {
        let now = now_ms();
        let mut guard = self.tokens.write().unwrap_or_else(|e| e.into_inner());
        let Some(rec) = guard.iter_mut().find(|r| r.id == id) else {
            bail!("token '{id}' not found");
        };
        let secret = format!("{TOKEN_PREFIX_TAG}{}", generate_hex_token(24));
        rec.token_prefix = format!("{}…", &secret[..11]);
        rec.token_hash = sha256_hex(&secret);
        rec.revoked = false;
        rec.revoked_at_ms = None;
        let summary = rec.summary(now);
        self.save_tokens_locked(&guard)?;
        Ok((secret, summary))
    }

    pub fn delete_token(&self, id: &str) -> anyhow::Result<bool> {
        let mut guard = self.tokens.write().unwrap_or_else(|e| e.into_inner());
        let before = guard.len();
        guard.retain(|r| r.id != id);
        let removed = guard.len() != before;
        if removed {
            self.save_tokens_locked(&guard)?;
        }
        Ok(removed)
    }

    /// Append an audit entry to memory and persistent JSONL file.
    pub fn record_audit(
        &self,
        principal: Option<&Principal>,
        ip: &str,
        method: &str,
        path: &str,
        instance_id: Option<&str>,
        action: &str,
        status: u16,
        detail: impl Into<String>,
    ) {
        let mut detail = detail.into();
        if detail.len() > 240 {
            detail.truncate(239);
            detail.push('…');
        }
        let (actor_id, actor_label, role) = match principal {
            Some(p) => (p.token_id.clone(), p.label.clone(), p.role.as_str().to_string()),
            None => ("anonymous".to_string(), "Anonymous".to_string(), "none".to_string()),
        };

        let mut guard = self.audit.lock().unwrap_or_else(|e| e.into_inner());
        let entry = AuditEntry {
            seq: guard.next_seq,
            ts_ms: now_ms(),
            actor_id,
            actor_label,
            role,
            ip: ip.to_string(),
            method: method.to_string(),
            path: path.to_string(),
            instance_id: instance_id.map(str::to_string),
            action: action.to_string(),
            status,
            detail,
        };
        guard.next_seq += 1;
        if guard.entries.len() >= MAX_AUDIT_IN_MEMORY {
            guard.entries.pop_front();
        }
        guard.entries.push_back(entry.clone());
        let _ = self.append_audit_locked(&entry, &guard.entries);
    }

    /// Query recent audit entries (newest first), respecting caller scope.
    pub fn query_audit(&self, filter: &AuditFilter, principal: &Principal) -> Vec<AuditEntry> {
        let limit = filter.limit.clamp(1, 500);
        let actor_q = filter.actor.as_deref().map(str::to_ascii_lowercase);
        let role_q = filter.role.as_deref().map(str::to_ascii_lowercase);
        let inst_q = filter.instance_id.as_deref();
        let action_q = filter.action.as_deref().map(str::to_ascii_lowercase);

        let guard = self.audit.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .entries
            .iter()
            .rev()
            .filter(|e| {
                // Non-owners only see entries for instances they are allowed to access.
                if !principal.is_owner() {
                    if let Some(ref iid) = e.instance_id {
                        if !principal.can_access_instance(iid) {
                            return false;
                        }
                    } else if e.action.starts_with("access.") {
                        return false;
                    }
                }
                if let Some(ref a) = actor_q {
                    if !e.actor_id.to_ascii_lowercase().contains(a)
                        && !e.actor_label.to_ascii_lowercase().contains(a)
                    {
                        return false;
                    }
                }
                if let Some(ref r) = role_q {
                    if e.role.to_ascii_lowercase() != *r {
                        return false;
                    }
                }
                if let Some(iid) = inst_q {
                    if e.instance_id.as_deref() != Some(iid) {
                        return false;
                    }
                }
                if let Some(ref act) = action_q {
                    if !e.action.to_ascii_lowercase().contains(act)
                        && !e.path.to_ascii_lowercase().contains(act)
                    {
                        return false;
                    }
                }
                true
            })
            .take(limit)
            .cloned()
            .collect()
    }

    fn save_tokens_locked(&self, tokens: &[TokenRecord]) -> anyhow::Result<()> {
        let payload = PersistedTokens {
            schema_version: 1,
            tokens: tokens.to_vec(),
        };
        let bytes = serde_json::to_vec_pretty(&payload).context("serialize tokens")?;
        let tmp = self.tokens_path.with_extension("json.tmp");
        write_private_file(&tmp, &bytes)?;
        fs::rename(&tmp, &self.tokens_path)
            .with_context(|| format!("persist {}", self.tokens_path.display()))?;
        Ok(())
    }

    fn append_audit_locked(
        &self,
        entry: &AuditEntry,
        ring: &VecDeque<AuditEntry>,
    ) -> anyhow::Result<()> {
        let needs_compact = fs::metadata(&self.audit_path)
            .map(|m| m.len() >= MAX_AUDIT_FILE_BYTES)
            .unwrap_or(false);
        if needs_compact {
            let mut buf = Vec::new();
            for item in ring {
                if let Ok(line) = serde_json::to_string(item) {
                    buf.extend_from_slice(line.as_bytes());
                    buf.push(b'\n');
                }
            }
            let tmp = self.audit_path.with_extension("jsonl.tmp");
            write_private_file(&tmp, &buf)?;
            fs::rename(&tmp, &self.audit_path)?;
            return Ok(());
        }
        let line = serde_json::to_string(entry)?;
        let mut opts = OpenOptions::new();
        opts.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&self.audit_path)?;
        writeln!(f, "{line}")?;
        Ok(())
    }
}

fn write_private_file(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let mut opts = OpenOptions::new();
    opts.create(true).truncate(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts
        .open(path)
        .with_context(|| format!("open {}", path.display()))?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

fn sha256_hex(input: &str) -> String {
    hex_encode(&Sha256::digest(input.as_bytes()))
}

fn normalize_instance_scope(items: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = items
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s != "*")
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Returns true when an environment variable key likely carries credentials or secrets.
pub fn is_sensitive_env_key(key: &str) -> bool {
    let upper = key.trim().to_ascii_uppercase();
    [
        "TOKEN", "SECRET", "KEY", "PASS", "PWD", "AUTH", "COOKIE", "DSN", "CREDENTIAL",
        "WEBHOOK", "DATABASE", "DB_", "MYSQL", "MARIADB", "RESEND", "SMTP",
    ]
    .iter()
    .any(|needle| upper.contains(needle))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_lifecycle_rbac_and_audit_work_end_to_end() {
        let dir = tempfile::tempdir().unwrap();
        let store = AccessStore::open(dir.path()).unwrap();

        let (secret, summary) = store
            .create_token(
                CreateTokenRequest {
                    label: "Mod Alice".into(),
                    role: "moderator".into(),
                    allowed_instances: vec!["tianguan".into()],
                    expires_in_hours: Some(24),
                    expires_at_ms: None,
                },
                "root",
            )
            .unwrap();
        assert!(secret.starts_with("dmst_"));
        assert_eq!(summary.role, Role::Moderator);
        assert_eq!(summary.status, "active");

        let p = store.authenticate(&secret, Some("1.2.3.4")).unwrap();
        assert_eq!(p.role, Role::Moderator);
        assert!(p.has(Permission::ViewReplays));
        assert!(p.has(Permission::OperateReplays));
        assert!(!p.has(Permission::ManageReplays));
        assert!(!p.has(Permission::OperateInstance));
        assert!(!p.has(Permission::ManageAccess));
        assert!(p.can_access_instance("tianguan"));
        assert!(!p.can_access_instance("other"));

        // Rotate invalidates old secret and issues a fresh one.
        let (secret2, _) = store.rotate_token(&summary.id).unwrap();
        assert_ne!(secret, secret2);
        assert!(store.authenticate(&secret, None).is_none());
        assert!(store.authenticate(&secret2, None).is_some());

        // Revoke immediately blocks authentication.
        let revoked = store.revoke_token(&summary.id).unwrap();
        assert_eq!(revoked.status, "revoked");
        assert!(store.authenticate(&secret2, None).is_none());

        // Persistence across reopen.
        let reopened = AccessStore::open(dir.path()).unwrap();
        let list = reopened.list_tokens();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].status, "revoked");

        // Audit logging & scope filtering.
        reopened.record_audit(
            Some(&Principal::root_owner()),
            "127.0.0.1",
            "POST",
            "/api/v1/access/tokens",
            None,
            "access.create_token",
            201,
            "created Mod Alice",
        );
        reopened.record_audit(
            Some(&p),
            "1.2.3.4",
            "POST",
            "/api/v1/instances/tianguan/replay/bookmark",
            Some("tianguan"),
            "replay.bookmark",
            202,
            "event bookmark",
        );
        let owner_logs = reopened.query_audit(&AuditFilter { limit: 50, ..Default::default() }, &Principal::root_owner());
        assert_eq!(owner_logs.len(), 2);
        let op = Principal {
            token_id: "tok_op".into(),
            label: "Op".into(),
            role: Role::Operator,
            allowed_instances: vec!["tianguan".into()],
            is_root: false,
            permissions: Role::Operator.permissions(),
        };
        let op_logs = reopened.query_audit(&AuditFilter { limit: 50, ..Default::default() }, &op);
        assert_eq!(op_logs.len(), 1);
        assert_eq!(op_logs[0].instance_id.as_deref(), Some("tianguan"));
    }
}
