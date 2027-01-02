//! RobustToolbox `299.2.2` wire protocol codecs: login handshake, core
//! bootstrap messages, ECS `GameState` (`MsgState`), and `MsgEntity` framing.
//!
//! Every field order, bit-packing rule, polymorphic TypeID, and compression
//! threshold is verified against `RobustToolbox 299.2.2` (`3016c8cb6795`) and
//! `tools/ss14-client-pack/schema/opendream_299.2.2.json`.

use anyhow::{bail, Context, Result};
use uuid::Uuid;

use crate::bitbuf::{BitReader, BitWriter};
use crate::netser::{MappedStrings, NetSerReader, NetSerWriter};
use crate::schema::{ProtocolSchema, MSG_STRING_TABLE_ENTRIES_ID};

/// `MsgState.CompressionThreshold`: uncompressed `GameState` payloads strictly
/// larger than 256 bytes are Zstd-compressed.
pub const MSG_STATE_COMPRESSION_THRESHOLD: usize = 256;

/// Default `MapGridComponent.DefaultChunkSize` (`16×16` tiles).
pub const DEFAULT_CHUNK_SIZE: u16 = 16;

/// Maximum byte length allowed for `MsgEncryptionResponse` fields (`NetMessageExt`).
const MAX_HANDSHAKE_BLOB_BYTES: usize = 1024;

/// Maximum `MsgMapStrServerHandshake` hash length (64 bytes in RobustToolbox).
const MAX_MAPSTR_HASH_BYTES: usize = 64;

/// `Robust.Shared.Network.LoginType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum LoginType {
    Guest = 0,
    LoggedIn = 1,
    GuestAssigned = 2,
}

impl LoginType {
    pub fn from_u8(v: u8) -> Result<Self> {
        match v {
            0 => Ok(Self::Guest),
            1 => Ok(Self::LoggedIn),
            2 => Ok(Self::GuestAssigned),
            _ => bail!("invalid LoginType value {v}"),
        }
    }
}

/// `Robust.Shared.Enums.SessionStatus`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SessionStatus {
    Zombie = 0,
    Connecting = 1,
    Connected = 2,
    InGame = 3,
    Disconnected = 4,
}

impl SessionStatus {
    pub fn from_u8(v: u8) -> Result<Self> {
        match v {
            0 => Ok(Self::Zombie),
            1 => Ok(Self::Connecting),
            2 => Ok(Self::Connected),
            3 => Ok(Self::InGame),
            4 => Ok(Self::Disconnected),
            _ => bail!("invalid SessionStatus value {v}"),
        }
    }
}

// ============================================================================
// Raw Login Handshake Messages (NO leading msg_id byte!)
// ============================================================================

/// Client -> Server initial handshake message (`MsgLoginStart`, raw framing).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgLoginStart {
    pub user_name: String,
    pub can_auth: bool,
    pub need_pub_key: bool,
    pub encrypt: bool,
}

impl MsgLoginStart {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = BitWriter::new();
        w.write_string(&self.user_name);
        w.write_bool(self.can_auth);
        w.write_bool(self.need_pub_key);
        w.write_bool(self.encrypt);
        w.into_bytes()
    }

    pub fn decode(buf: &[u8]) -> Result<Self> {
        let mut r = BitReader::new(buf);
        let user_name = r.read_string().context("MsgLoginStart.user_name")?;
        let can_auth = r.read_bool().context("MsgLoginStart.can_auth")?;
        let need_pub_key = r.read_bool().context("MsgLoginStart.need_pub_key")?;
        let encrypt = r.read_bool().context("MsgLoginStart.encrypt")?;
        Ok(Self {
            user_name,
            can_auth,
            need_pub_key,
            encrypt,
        })
    }
}

/// Server -> Client encryption/auth challenge (`MsgEncryptionRequest`, raw framing).
///
/// Prefixed on wire with `bit(0) + pad_bits` (`0x00`) matching
/// `NetManager.ServerAuth.cs` so the client distinguishes it from guest `MsgLoginSuccess`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgEncryptionRequest {
    pub verify_token: Vec<u8>,
    pub public_key: Vec<u8>,
    pub want_hwid: bool,
}

impl MsgEncryptionRequest {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = BitWriter::with_capacity_bytes(16 + self.verify_token.len() + self.public_key.len());
        // Branch indicator: false (0) = MsgEncryptionRequest, followed by WritePadBits() -> 0x00
        w.write_bool(false);
        w.write_pad_bits();
        w.write_varint32(self.verify_token.len() as i32);
        w.write_bytes(&self.verify_token);
        w.write_varint32(self.public_key.len() as i32);
        w.write_bytes(&self.public_key);
        w.write_bool(self.want_hwid);
        w.into_bytes()
    }

    pub fn decode(buf: &[u8]) -> Result<Self> {
        let mut r = BitReader::new(buf);
        let is_login_success = r.read_bool().context("MsgEncryptionRequest branch bit")?;
        if is_login_success {
            bail!("expected MsgEncryptionRequest (branch bit 0), got login-success branch bit 1");
        }
        r.skip_pad_bits();
        let token_len = r.read_varint32().context("MsgEncryptionRequest.token_len")?;
        if token_len < 0 || token_len as usize > MAX_HANDSHAKE_BLOB_BYTES {
            bail!("MsgEncryptionRequest verify_token length out of range: {token_len}");
        }
        let verify_token = r.read_bytes(token_len as usize)?;
        let key_len = r.read_varint32().context("MsgEncryptionRequest.key_len")?;
        if key_len < 0 || key_len as usize > MAX_HANDSHAKE_BLOB_BYTES {
            bail!("MsgEncryptionRequest public_key length out of range: {key_len}");
        }
        let public_key = r.read_bytes(key_len as usize)?;
        let want_hwid = r.read_bool().context("MsgEncryptionRequest.want_hwid")?;
        Ok(Self {
            verify_token,
            public_key,
            want_hwid,
        })
    }
}

/// Client -> Server encryption response (`MsgEncryptionResponse`, raw framing).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgEncryptionResponse {
    pub user_id: Uuid,
    pub sealed_data: Vec<u8>,
    pub legacy_hwid: Vec<u8>,
}

impl MsgEncryptionResponse {
    pub fn encode(&self) -> Vec<u8> {
        let mut w =
            BitWriter::with_capacity_bytes(24 + self.sealed_data.len() + self.legacy_hwid.len());
        w.write_guid_dotnet(self.user_id);
        w.write_varint32(self.sealed_data.len() as i32);
        w.write_bytes(&self.sealed_data);
        w.write_varint32(self.legacy_hwid.len() as i32);
        w.write_bytes(&self.legacy_hwid);
        w.into_bytes()
    }

    pub fn decode(buf: &[u8]) -> Result<Self> {
        let mut r = BitReader::new(buf);
        let user_id = r.read_guid_dotnet().context("MsgEncryptionResponse.user_id")?;
        let sealed_len = r
            .read_varint32()
            .context("MsgEncryptionResponse.sealed_len")?;
        if sealed_len < 0 || sealed_len as usize > MAX_HANDSHAKE_BLOB_BYTES {
            bail!("MsgEncryptionResponse sealed_data length out of range: {sealed_len}");
        }
        let sealed_data = r.read_bytes(sealed_len as usize)?;
        let hwid_len = r
            .read_varint32()
            .context("MsgEncryptionResponse.hwid_len")?;
        if hwid_len < 0 || hwid_len as usize > MAX_HANDSHAKE_BLOB_BYTES {
            bail!("MsgEncryptionResponse legacy_hwid length out of range: {hwid_len}");
        }
        let legacy_hwid = r.read_bytes(hwid_len as usize)?;
        Ok(Self {
            user_id,
            sealed_data,
            legacy_hwid,
        })
    }
}

/// Server -> Client login completion (`MsgLoginSuccess`, raw framing).
///
/// When `is_guest_branch` is `true` (server skipped `MsgEncryptionRequest`),
/// prepends `bit(1) + pad_bits` (`0x01`) matching `NetManager.ServerAuth.cs`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgLoginSuccess {
    pub is_guest_branch: bool,
    pub user_name: String,
    pub user_id: Uuid,
    pub patron_tier: Option<String>,
    pub login_type: LoginType,
}

impl MsgLoginSuccess {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = BitWriter::with_capacity_bytes(132 + self.user_name.len());
        if self.is_guest_branch {
            w.write_bool(true);
            w.write_pad_bits();
        }
        w.write_string(&self.user_name);
        w.write_guid_dotnet(self.user_id);
        w.write_string(self.patron_tier.as_deref().unwrap_or(""));
        w.write_u8(self.login_type as u8);
        w.write_bytes(&[0u8; 100]);
        w.into_bytes()
    }

    pub fn decode(buf: &[u8], is_guest_branch: bool) -> Result<Self> {
        let mut r = BitReader::new(buf);
        if is_guest_branch {
            let bit = r.read_bool().context("MsgLoginSuccess guest branch bit")?;
            if !bit {
                bail!("expected MsgLoginSuccess guest branch bit 1, got 0");
            }
            r.skip_pad_bits();
        }
        let user_name = r.read_string().context("MsgLoginSuccess.user_name")?;
        let user_id = r.read_guid_dotnet().context("MsgLoginSuccess.user_id")?;
        let raw_tier = r.read_string().context("MsgLoginSuccess.patron_tier")?;
        let patron_tier = if raw_tier.is_empty() {
            None
        } else {
            Some(raw_tier)
        };
        let login_type = LoginType::from_u8(r.read_u8().context("MsgLoginSuccess.login_type")?)?;
        Ok(Self {
            is_guest_branch,
            user_name,
            user_id,
            patron_tier,
            login_type,
        })
    }
}

// ============================================================================
// Post-Login RobustToolbox NetMessages (leading u8 msg_id)
// ============================================================================

/// Helper to verify and strip the leading `u8` `msg_id` from a post-login packet.
pub fn expect_msg_id<'a>(buf: &'a [u8], expected_id: u8, name: &str) -> Result<BitReader<'a>> {
    let mut r = BitReader::new(buf);
    let actual = r
        .read_u8()
        .with_context(|| format!("{name}: empty packet missing msg_id"))?;
    if actual != expected_id {
        bail!("{name}: expected msg_id {expected_id}, got {actual}");
    }
    Ok(r)
}

/// `MsgStringTableEntries` (`id = 0`) — synchronizes the `NetMessage` ID table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgStringTableEntries {
    pub entries: Vec<(i32, String)>,
}

impl MsgStringTableEntries {
    /// Builds the full 84-entry string table directly from [`ProtocolSchema`].
    pub fn from_schema(schema: &ProtocolSchema) -> Self {
        Self {
            entries: schema
                .string_table_entries()
                .into_iter()
                .map(|(id, name)| (id, name.to_string()))
                .collect(),
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = BitWriter::with_capacity_bytes(5 + self.entries.len() * 24);
        w.write_u8(MSG_STRING_TABLE_ENTRIES_ID);
        w.write_u32(self.entries.len() as u32);
        for (id, name) in &self.entries {
            w.write_varint32(*id);
            w.write_string(name);
        }
        w.into_bytes()
    }

    pub fn decode(buf: &[u8]) -> Result<Self> {
        let mut r = expect_msg_id(buf, MSG_STRING_TABLE_ENTRIES_ID, "MsgStringTableEntries")?;
        let count = r.read_u32()? as usize;
        if count > 1024 {
            bail!("MsgStringTableEntries count {count} exceeds limit");
        }
        let mut entries = Vec::with_capacity(count.min(r.remaining_bits() / 16).min(1024));
        for _ in 0..count {
            let id = r.read_varint32()?;
            let name = r.read_string()?;
            entries.push((id, name));
        }
        Ok(Self { entries })
    }
}

/// `MsgMapStrServerHandshake` — sends the 32-byte BLAKE2b-256 hash of `MappedStrings`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgMapStrServerHandshake {
    pub hash: Vec<u8>,
}

impl MsgMapStrServerHandshake {
    pub fn from_dict(dict: &MappedStrings) -> Self {
        Self {
            hash: dict.hash().to_vec(),
        }
    }

    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgMapStrServerHandshake")?;
        let mut w = BitWriter::with_capacity_bytes(4 + self.hash.len());
        w.write_u8(id);
        w.write_varint32(self.hash.len() as i32);
        w.write_bytes(&self.hash);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgMapStrServerHandshake")?;
        let mut r = expect_msg_id(buf, id, "MsgMapStrServerHandshake")?;
        let len = r.read_varint32()?;
        if len < 0 || len as usize > MAX_MAPSTR_HASH_BYTES {
            bail!("MsgMapStrServerHandshake hash length {len} out of range");
        }
        let hash = r.read_bytes(len as usize)?;
        Ok(Self { hash })
    }
}

/// `MsgMapStrClientHandshake` — client reports whether it needs the string package.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MsgMapStrClientHandshake {
    pub needs_strings: bool,
}

impl MsgMapStrClientHandshake {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgMapStrClientHandshake")?;
        let mut w = BitWriter::with_capacity_bytes(2);
        w.write_u8(id);
        w.write_bool(self.needs_strings);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgMapStrClientHandshake")?;
        let mut r = expect_msg_id(buf, id, "MsgMapStrClientHandshake")?;
        let needs_strings = r.read_bool()?;
        Ok(Self { needs_strings })
    }
}

/// `MsgMapStrStrings` — sends the Zstd-compressed mapped strings package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgMapStrStrings {
    pub package: Vec<u8>,
}

impl MsgMapStrStrings {
    pub fn from_dict(dict: &MappedStrings) -> Self {
        Self {
            package: dict.package().to_vec(),
        }
    }

    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgMapStrStrings")?;
        let mut w = BitWriter::with_capacity_bytes(6 + self.package.len());
        w.write_u8(id);
        w.write_varint32(self.package.len() as i32);
        w.write_bytes(&self.package);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgMapStrStrings")?;
        let mut r = expect_msg_id(buf, id, "MsgMapStrStrings")?;
        let len = r.read_varint32()?;
        if len < 0 || len as usize > 16 * 1024 * 1024 {
            bail!("MsgMapStrStrings package length {len} out of range");
        }
        let package = r.read_bytes(len as usize)?;
        Ok(Self { package })
    }
}

/// `MsgTransferInit` — initializes RobustToolbox transfer manager (`bit(false)` disables HTTP).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MsgTransferInit {
    pub http_info: Option<(String, Vec<u8>)>,
}

impl MsgTransferInit {
    pub fn disabled() -> Self {
        Self { http_info: None }
    }

    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgTransferInit")?;
        let mut w = BitWriter::new();
        w.write_u8(id);
        match &self.http_info {
            None => w.write_bool(false),
            Some((endpoint, key)) => {
                w.write_bool(true);
                w.write_pad_bits();
                w.write_string(endpoint);
                w.write_bytes(key);
            }
        }
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgTransferInit")?;
        let mut r = expect_msg_id(buf, id, "MsgTransferInit")?;
        let has_http = r.read_bool()?;
        if !has_http {
            return Ok(Self { http_info: None });
        }
        r.skip_pad_bits();
        let endpoint = r.read_string()?;
        let key = r.read_bytes(16)?;
        Ok(Self {
            http_info: Some((endpoint, key)),
        })
    }
}

/// `MsgTransferAckInit` — client ack for `MsgTransferInit` (empty body).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MsgTransferAckInit;

impl MsgTransferAckInit {
    pub fn encode(schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgTransferAckInit")?;
        Ok(vec![id])
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgTransferAckInit")?;
        let _ = expect_msg_id(buf, id, "MsgTransferAckInit")?;
        Ok(Self)
    }
}

/// `MsgSyncTimeBase` — synchronizes server simulation tick and `TimeSpan` ticks (100ns units).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MsgSyncTimeBase {
    pub tick: u32,
    pub time_ticks_100ns: i64,
}

impl MsgSyncTimeBase {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgSyncTimeBase")?;
        let mut w = BitWriter::with_capacity_bytes(13);
        w.write_u8(id);
        w.write_u32(self.tick);
        w.write_i64(self.time_ticks_100ns);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgSyncTimeBase")?;
        let mut r = expect_msg_id(buf, id, "MsgSyncTimeBase")?;
        let tick = r.read_u32()?;
        let time_ticks_100ns = r.read_i64()?;
        Ok(Self {
            tick,
            time_ticks_100ns,
        })
    }
}

/// Typed value inside `MsgConVars` (`MsgConVars.CvarType`).
#[derive(Clone, Debug, PartialEq)]
pub enum CvarValue {
    Int(i32),
    Long(i64),
    Bool(bool),
    String(String),
    Float(f32),
    Double(f64),
}

/// `MsgConVars` — synchronizes replicated CVars.
///
/// Note: `CvarValue::Bool` writes a single bit (`Write(bool)`) in Lidgren
/// `BitWriter` without byte alignment!
#[derive(Clone, Debug, PartialEq)]
pub struct MsgConVars {
    pub tick: u32,
    pub vars: Vec<(String, CvarValue)>,
}

impl MsgConVars {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        if self.vars.len() > i16::MAX as usize {
            bail!("MsgConVars count {} exceeds i16::MAX", self.vars.len());
        }
        let id = schema.require_msg_id("MsgConVars")?;
        let mut w = BitWriter::with_capacity_bytes(16 + self.vars.len() * 24);
        w.write_u8(id);
        w.write_varuint32(self.tick);
        w.write_i16(self.vars.len() as i16);
        for (name, val) in &self.vars {
            w.write_string(name);
            match val {
                CvarValue::Int(v) => {
                    w.write_u8(1);
                    w.write_i32(*v);
                }
                CvarValue::Long(v) => {
                    w.write_u8(2);
                    w.write_i64(*v);
                }
                CvarValue::Bool(v) => {
                    w.write_u8(3);
                    w.write_bool(*v); // 1-bit Lidgren bool!
                }
                CvarValue::String(v) => {
                    w.write_u8(4);
                    w.write_string(v);
                }
                CvarValue::Float(v) => {
                    w.write_u8(5);
                    w.write_f32(*v);
                }
                CvarValue::Double(v) => {
                    w.write_u8(6);
                    w.write_f64(*v);
                }
            }
        }
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgConVars")?;
        let mut r = expect_msg_id(buf, id, "MsgConVars")?;
        let tick = r.read_varuint32()?;
        let count = r.read_i16()?;
        if count < 0 {
            bail!("MsgConVars negative count {count}");
        }
        let mut vars = Vec::with_capacity((count as usize).min(r.remaining_bits() / 16).min(1024));
        for _ in 0..count {
            let name = r.read_string()?;
            let tag = r.read_u8()?;
            let val = match tag {
                1 => CvarValue::Int(r.read_i32()?),
                2 => CvarValue::Long(r.read_i64()?),
                3 => CvarValue::Bool(r.read_bool()?),
                4 => CvarValue::String(r.read_string()?),
                5 => CvarValue::Float(r.read_f32()?),
                6 => CvarValue::Double(r.read_f64()?),
                _ => bail!("MsgConVars unknown CvarType tag {tag} for '{name}'"),
            };
            vars.push((name, val));
        }
        Ok(Self { tick, vars })
    }
}

/// `MsgPlayerListReq` — client request for player list (empty body).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MsgPlayerListReq;

impl MsgPlayerListReq {
    pub fn encode(schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgPlayerListReq")?;
        Ok(vec![id])
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgPlayerListReq")?;
        let _ = expect_msg_id(buf, id, "MsgPlayerListReq")?;
        Ok(Self)
    }
}

/// Entry in `MsgPlayerList`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerListEntry {
    pub user_id: Uuid,
    pub name: String,
    pub status: SessionStatus,
}

/// `MsgPlayerList` — server player roster response.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgPlayerList {
    pub players: Vec<PlayerListEntry>,
}

impl MsgPlayerList {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgPlayerList")?;
        let mut w = BitWriter::with_capacity_bytes(5 + self.players.len() * 32);
        w.write_u8(id);
        w.write_i32(self.players.len() as i32);
        for p in &self.players {
            w.write_guid_dotnet(p.user_id);
            w.write_string(&p.name);
            w.write_u8(p.status as u8);
        }
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgPlayerList")?;
        let mut r = expect_msg_id(buf, id, "MsgPlayerList")?;
        let count = r.read_i32()?;
        if !(0..=10_000).contains(&count) {
            bail!("MsgPlayerList count {count} out of range");
        }
        let mut players =
            Vec::with_capacity((count as usize).min(r.remaining_bits() / 144).min(1024));
        for _ in 0..count {
            let user_id = r.read_guid_dotnet()?;
            let name = r.read_string()?;
            let status = SessionStatus::from_u8(r.read_u8()?)?;
            players.push(PlayerListEntry {
                user_id,
                name,
                status,
            });
        }
        Ok(Self { players })
    }
}

// ============================================================================
// ECS GameState, Component States & MsgState
// ============================================================================

/// `OpenDreamShared.Dream.HorizontalAnchor` (enum underlying `System.Int32`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum HorizontalAnchor {
    #[default]
    West = 0,
    Left = 1,
    Center = 2,
    East = 3,
    Right = 4,
}

impl HorizontalAnchor {
    pub fn from_i32(v: i32) -> Result<Self> {
        match v {
            0 => Ok(Self::West),
            1 => Ok(Self::Left),
            2 => Ok(Self::Center),
            3 => Ok(Self::East),
            4 => Ok(Self::Right),
            _ => bail!("invalid HorizontalAnchor {v}"),
        }
    }
}

/// `OpenDreamShared.Dream.VerticalAnchor` (enum underlying `System.Int32`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum VerticalAnchor {
    #[default]
    South = 0,
    Bottom = 1,
    Center = 2,
    North = 3,
    Top = 4,
}

impl VerticalAnchor {
    pub fn from_i32(v: i32) -> Result<Self> {
        match v {
            0 => Ok(Self::South),
            1 => Ok(Self::Bottom),
            2 => Ok(Self::Center),
            3 => Ok(Self::North),
            4 => Ok(Self::Top),
            _ => bail!("invalid VerticalAnchor {v}"),
        }
    }
}

/// `OpenDreamShared.Dream.ScreenLocation` (TypeID `265`, fields in exact Ordinal order).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScreenLocation {
    pub horizontal_anchor: HorizontalAnchor,
    pub map_control: Option<String>,
    pub pixel_offset_x: i32,
    pub pixel_offset_y: i32,
    pub range: Option<Box<ScreenLocation>>,
    pub vertical_anchor: VerticalAnchor,
    pub x: i32,
    pub y: i32,
}

impl ScreenLocation {
    pub fn new(x: i32, y: i32, pixel_offset_x: i32, pixel_offset_y: i32) -> Self {
        Self {
            horizontal_anchor: HorizontalAnchor::West,
            map_control: None,
            pixel_offset_x,
            pixel_offset_y,
            range: None,
            vertical_anchor: VerticalAnchor::South,
            x,
            y,
        }
    }

    pub fn write_body(&self, w: &mut NetSerWriter<'_>, schema: &ProtocolSchema) {
        // Exact field order from schema/opendream_299.2.2.json:
        // 0: HorizontalAnchor, 1: MapControl, 2: PixelOffsetX, 3: PixelOffsetY,
        // 4: Range, 5: VerticalAnchor, 6: X, 7: Y
        w.write_i32(self.horizontal_anchor as i32);
        w.write_mapped_string_field(self.map_control.as_deref(), schema.core.string);
        w.write_i32(self.pixel_offset_x);
        w.write_i32(self.pixel_offset_y);
        match &self.range {
            None => w.write_varuint32(0),
            Some(range) => {
                w.write_varuint32(schema.core.screen_location);
                range.write_body(w, schema);
            }
        }
        w.write_i32(self.vertical_anchor as i32);
        w.write_i32(self.x);
        w.write_i32(self.y);
    }

    pub fn read_body(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Self> {
        Self::read_body_depth(r, schema, 0)
    }

    fn read_body_depth(
        r: &mut NetSerReader<'_>,
        schema: &ProtocolSchema,
        depth: u8,
    ) -> Result<Self> {
        if depth >= 2 {
            bail!("ScreenLocation nesting depth {depth} exceeds maximum allowed depth");
        }
        let horizontal_anchor = HorizontalAnchor::from_i32(r.read_i32()?)?;
        let map_control = r.read_mapped_string_field(schema.core.string)?;
        let pixel_offset_x = r.read_i32()?;
        let pixel_offset_y = r.read_i32()?;
        let range = match r.read_polymorphic_type_id()? {
            None => None,
            Some(tid) if tid == schema.core.screen_location => {
                Some(Box::new(Self::read_body_depth(r, schema, depth + 1)?))
            }
            Some(other) => bail!(
                "ScreenLocation.Range expected TypeID {}, got {other}",
                schema.core.screen_location
            ),
        };
        let vertical_anchor = VerticalAnchor::from_i32(r.read_i32()?)?;
        let x = r.read_i32()?;
        let y = r.read_i32()?;
        Ok(Self {
            horizontal_anchor,
            map_control,
            pixel_offset_x,
            pixel_offset_y,
            range,
            vertical_anchor,
            x,
            y,
        })
    }

    pub fn write_field(
        loc: Option<&Self>,
        w: &mut NetSerWriter<'_>,
        schema: &ProtocolSchema,
    ) {
        match loc {
            None => w.write_varuint32(0),
            Some(s) => {
                w.write_varuint32(schema.core.screen_location);
                s.write_body(w, schema);
            }
        }
    }

    pub fn read_field(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Option<Self>> {
        match r.read_polymorphic_type_id()? {
            None => Ok(None),
            Some(tid) if tid == schema.core.screen_location => Ok(Some(Self::read_body(r, schema)?)),
            Some(other) => bail!(
                "expected ScreenLocation TypeID {}, got {other}",
                schema.core.screen_location
            ),
        }
    }
}

/// `Robust.Shared.Maths.Box2i` (explicit union layout serialized as all 6 reflected fields).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Box2i {
    pub left: i32,
    pub bottom: i32,
    pub right: i32,
    pub top: i32,
}

impl Box2i {
    #[inline]
    pub const fn new(left: i32, bottom: i32, right: i32, top: i32) -> Self {
        Self {
            left,
            bottom,
            right,
            top,
        }
    }

    pub fn write(&self, w: &mut NetSerWriter<'_>) {
        // Exact field order from schema/opendream_299.2.2.json:
        // 0: _bottom, 1: _bottomLeft (Vector2i), 2: _left, 3: _right, 4: _top, 5: _topRight (Vector2i)
        w.write_i32(self.bottom);
        w.write_vec2i(self.left, self.bottom);
        w.write_i32(self.left);
        w.write_i32(self.right);
        w.write_i32(self.top);
        w.write_vec2i(self.right, self.top);
    }

    pub fn read(r: &mut NetSerReader<'_>) -> Result<Self> {
        let bottom = r.read_i32()?;
        let _bottom_left = r.read_vec2i()?;
        let left = r.read_i32()?;
        let right = r.read_i32()?;
        let top = r.read_i32()?;
        let _top_right = r.read_vec2i()?;
        Ok(Self {
            left,
            bottom,
            right,
            top,
        })
    }
}

/// `Robust.Shared.Map.Tile` (TypeID `146`, struct -> direct).
///
/// In OpenDream, `type_id` carries the turf `appearance_id` (`0` = empty/space).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tile {
    pub flags: u8,
    pub rotation_mirroring: u8,
    pub type_id: i32,
    pub variant: u8,
}

impl Tile {
    pub const EMPTY: Self = Self {
        flags: 0,
        rotation_mirroring: 0,
        type_id: 0,
        variant: 0,
    };

    #[inline]
    pub const fn from_appearance_id(appearance_id: u32) -> Self {
        Self {
            flags: 0,
            rotation_mirroring: 0,
            type_id: appearance_id as i32,
            variant: 0,
        }
    }

    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.type_id == 0
    }

    pub fn write(&self, w: &mut NetSerWriter<'_>) {
        // Exact order: 0: Flags, 1: RotationMirroring, 2: TypeId, 3: Variant
        w.write_u8(self.flags);
        w.write_u8(self.rotation_mirroring);
        w.write_i32(self.type_id);
        w.write_u8(self.variant);
    }

    pub fn read(r: &mut NetSerReader<'_>) -> Result<Self> {
        let flags = r.read_u8()?;
        let rotation_mirroring = r.read_u8()?;
        let type_id = r.read_i32()?;
        let variant = r.read_u8()?;
        Ok(Self {
            flags,
            rotation_mirroring,
            type_id,
            variant,
        })
    }
}

/// `Robust.Shared.GameStates.ChunkDatum` (TypeID `144`, struct -> direct).
///
/// Tile order in `tile_data` matches `SharedMapSystem.Grid.cs` (`x` outer, `y` inner):
/// `tile_data[x * chunk_size + y]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChunkDatum {
    pub cached_bounds: Option<Box2i>,
    pub fixtures: Option<Vec<String>>,
    pub tile_data: Option<Vec<Tile>>,
}

impl ChunkDatum {
    /// Deleted/empty chunk marker (`ChunkDatum.Empty`).
    pub fn deleted() -> Self {
        Self {
            cached_bounds: None,
            fixtures: None,
            tile_data: None,
        }
    }

    /// Computes the non-empty tile bounding box for a `chunk_size × chunk_size`
    /// column-major tile slice (`idx = x * chunk_size + y`), returning `None` if empty.
    fn compute_tile_bounds(chunk_size: u16, tiles: &[Tile]) -> Result<Option<Box2i>> {
        let expected = usize::from(chunk_size) * usize::from(chunk_size);
        if tiles.len() != expected {
            bail!(
                "ChunkDatum tile buffer len {} != chunk_size^2 ({})",
                tiles.len(),
                expected
            );
        }
        let cs = usize::from(chunk_size);
        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut max_x = i32::MIN;
        let mut max_y = i32::MIN;
        let mut any_filled = false;
        for x in 0..cs {
            for y in 0..cs {
                if !tiles[x * cs + y].is_empty() {
                    any_filled = true;
                    min_x = min_x.min(x as i32);
                    min_y = min_y.min(y as i32);
                    max_x = max_x.max(x as i32 + 1);
                    max_y = max_y.max(y as i32 + 1);
                }
            }
        }
        if !any_filled {
            Ok(None)
        } else {
            Ok(Some(Box2i::new(min_x, min_y, max_x, max_y)))
        }
    }

    /// Builds a valid `ChunkDatum` from a `chunk_size × chunk_size` column-major
    /// tile buffer (`idx = x * chunk_size + y`), automatically computing
    /// `cached_bounds` over non-empty tiles (or returning [`Self::deleted`] if empty).
    pub fn from_tiles(chunk_size: u16, tiles: Vec<Tile>) -> Result<Self> {
        let Some(bounds) = Self::compute_tile_bounds(chunk_size, &tiles)? else {
            return Ok(Self::deleted());
        };
        Ok(Self {
            cached_bounds: Some(bounds),
            fixtures: Some(Vec::new()),
            tile_data: Some(tiles),
        })
    }

    /// Builds a valid `ChunkDatum` from a borrowed slice, avoiding allocating a
    /// `Vec<Tile>` when the chunk contains no non-empty tiles.
    pub fn from_tiles_ref(chunk_size: u16, tiles: &[Tile]) -> Result<Self> {
        let Some(bounds) = Self::compute_tile_bounds(chunk_size, tiles)? else {
            return Ok(Self::deleted());
        };
        Ok(Self {
            cached_bounds: Some(bounds),
            fixtures: Some(Vec::new()),
            tile_data: Some(tiles.to_vec()),
        })
    }

    #[inline]
    pub fn is_deleted(&self) -> bool {
        self.tile_data.as_ref().is_none_or(|t| t.is_empty())
    }

    pub fn write(&self, w: &mut NetSerWriter<'_>, schema: &ProtocolSchema) {
        // Exact order: 0: CachedBounds, 1: Fixtures, 2: TileData
        w.write_nullable(self.cached_bounds, |w, b| b.write(w));
        w.write_hashset_field(
            self.fixtures.as_deref(),
            schema.core.hashset_string,
            schema.core.string_array,
            |w, s| w.write_mapped_string_field(Some(s.as_str()), schema.core.string),
        );
        w.write_array(self.tile_data.as_deref(), |w, t| t.write(w));
    }

    pub fn read(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Self> {
        let cached_bounds = r.read_nullable(Box2i::read)?;
        let fixtures = r.read_hashset_field(
            schema.core.hashset_string,
            schema.core.string_array,
            |r| Ok(r.read_mapped_string_field(schema.core.string)?.unwrap_or_default()),
        )?;
        let tile_data = r.read_array(Tile::read)?;
        Ok(Self {
            cached_bounds,
            fixtures,
            tile_data,
        })
    }
}

/// `Robust.Shared.GameObjects.MetaDataComponentState` (TypeID `210`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MetaDataComponentState {
    pub description: Option<String>,
    pub name: Option<String>,
    pub prototype_id: Option<String>,
    pub pause_time_ticks_100ns: Option<i64>,
}

impl MetaDataComponentState {
    pub fn named(name: impl Into<String>) -> Self {
        Self {
            description: Some(String::new()),
            name: Some(name.into()),
            prototype_id: None,
            pause_time_ticks_100ns: None,
        }
    }

    pub fn write_body(&self, w: &mut NetSerWriter<'_>, schema: &ProtocolSchema) {
        // Exact order: 0: Description, 1: Name, 2: PrototypeId, 3: PauseTime
        w.write_mapped_string_field(self.description.as_deref(), schema.core.string);
        w.write_mapped_string_field(self.name.as_deref(), schema.core.string);
        w.write_mapped_string_field(self.prototype_id.as_deref(), schema.core.string);
        w.write_nullable(self.pause_time_ticks_100ns, |w, t| w.write_timespan(t));
    }

    pub fn read_body(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Self> {
        let description = r.read_mapped_string_field(schema.core.string)?;
        let name = r.read_mapped_string_field(schema.core.string)?;
        let prototype_id = r.read_mapped_string_field(schema.core.string)?;
        let pause_time_ticks_100ns = r.read_nullable(|r| r.read_timespan())?;
        Ok(Self {
            description,
            name,
            prototype_id,
            pause_time_ticks_100ns,
        })
    }
}

/// `Robust.Shared.GameObjects.TransformComponentState` (TypeID `194`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TransformComponentState {
    pub anchored: bool,
    pub local_position: [f32; 2],
    pub no_local_rotation: bool,
    pub parent_id: i32,
    pub rotation: f64,
}

impl TransformComponentState {
    pub fn write_body(&self, w: &mut NetSerWriter<'_>) {
        // Exact order: 0: Anchored, 1: LocalPosition, 2: NoLocalRotation, 3: ParentID, 4: Rotation
        w.write_bool(self.anchored);
        w.write_vec2(self.local_position[0], self.local_position[1]);
        w.write_bool(self.no_local_rotation);
        w.write_i32(self.parent_id);
        w.write_angle(self.rotation);
    }

    pub fn read_body(r: &mut NetSerReader<'_>) -> Result<Self> {
        let anchored = r.read_bool()?;
        let local_position = r.read_vec2()?;
        let no_local_rotation = r.read_bool()?;
        let parent_id = r.read_i32()?;
        let rotation = r.read_angle()?;
        Ok(Self {
            anchored,
            local_position,
            no_local_rotation,
            parent_id,
            rotation,
        })
    }
}

/// `Robust.Shared.GameObjects.TransformComponentDeltaState` (TypeID `195`,
/// `NetComponentDeltaStateSerializer`: `ulong` bitmask + set fields in index order).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TransformComponentDeltaState {
    pub local_position: Option<[f32; 2]>, // bit 0
    pub rotation: Option<f64>,            // bit 1
    pub parent_id: Option<i32>,           // bit 2
    pub no_local_rotation: Option<bool>,  // bit 3
    pub anchored: Option<bool>,           // bit 4
}

impl TransformComponentDeltaState {
    pub fn changed_fields_mask(&self) -> u64 {
        let mut mask = 0u64;
        if self.local_position.is_some() {
            mask |= 1 << 0;
        }
        if self.rotation.is_some() {
            mask |= 1 << 1;
        }
        if self.parent_id.is_some() {
            mask |= 1 << 2;
        }
        if self.no_local_rotation.is_some() {
            mask |= 1 << 3;
        }
        if self.anchored.is_some() {
            mask |= 1 << 4;
        }
        mask
    }

    pub fn write_body(&self, w: &mut NetSerWriter<'_>) {
        w.write_u64(self.changed_fields_mask());
        if let Some([x, y]) = self.local_position {
            w.write_vec2(x, y);
        }
        if let Some(rot) = self.rotation {
            w.write_angle(rot);
        }
        if let Some(parent) = self.parent_id {
            w.write_i32(parent);
        }
        if let Some(no_rot) = self.no_local_rotation {
            w.write_bool(no_rot);
        }
        if let Some(anchored) = self.anchored {
            w.write_bool(anchored);
        }
    }

    pub fn read_body(r: &mut NetSerReader<'_>) -> Result<Self> {
        let mask = r.read_u64()?;
        let local_position = if (mask & (1 << 0)) != 0 {
            Some(r.read_vec2()?)
        } else {
            None
        };
        let rotation = if (mask & (1 << 1)) != 0 {
            Some(r.read_angle()?)
        } else {
            None
        };
        let parent_id = if (mask & (1 << 2)) != 0 {
            Some(r.read_i32()?)
        } else {
            None
        };
        let no_local_rotation = if (mask & (1 << 3)) != 0 {
            Some(r.read_bool()?)
        } else {
            None
        };
        let anchored = if (mask & (1 << 4)) != 0 {
            Some(r.read_bool()?)
        } else {
            None
        };
        Ok(Self {
            local_position,
            rotation,
            parent_id,
            no_local_rotation,
            anchored,
        })
    }
}

/// `Robust.Shared.GameObjects.EyeComponent+EyeComponent_AutoState` (TypeID `213`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EyeComponentState {
    pub draw_fov: bool,
    pub draw_light: bool,
    pub offset: [f32; 2],
    pub target: Option<i32>,
    pub visibility_mask: i32,
}

impl EyeComponentState {
    /// Default Eye component state for OpenDream (`DrawFov = false`, `DrawLight = false`,
    /// `Offset = (0, 0)`, `Target = None`, `VisibilityMask = 1`).
    pub const fn opendream_default() -> Self {
        Self {
            draw_fov: false,
            draw_light: false,
            offset: [0.0, 0.0],
            target: None,
            visibility_mask: 1,
        }
    }

    pub fn write_body(&self, w: &mut NetSerWriter<'_>) {
        // Exact order from schema/opendream_299.2.2.json:
        // 0: DrawFov, 1: DrawLight, 2: Offset, 3: Target, 4: VisibilityMask
        w.write_bool(self.draw_fov);
        w.write_bool(self.draw_light);
        w.write_vec2(self.offset[0], self.offset[1]);
        w.write_nullable(self.target, |w, eid| w.write_i32(eid));
        w.write_i32(self.visibility_mask);
    }

    pub fn read_body(r: &mut NetSerReader<'_>) -> Result<Self> {
        let draw_fov = r.read_bool()?;
        let draw_light = r.read_bool()?;
        let offset = r.read_vec2()?;
        let target = r.read_nullable(|r| r.read_i32())?;
        let visibility_mask = r.read_i32()?;
        Ok(Self {
            draw_fov,
            draw_light,
            offset,
            target,
            visibility_mask,
        })
    }
}

impl Default for EyeComponentState {
    fn default() -> Self {
        Self::opendream_default()
    }
}

/// `Robust.Shared.Map.Components.MapComponentState` (TypeID `153`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapComponentState {
    pub initialized: bool,
    pub lighting_enabled: bool,
    pub map_id: i32,
    pub map_paused: bool,
}

impl MapComponentState {
    pub fn new(map_id: i32) -> Self {
        Self {
            initialized: true,
            lighting_enabled: false,
            map_id,
            map_paused: false,
        }
    }

    pub fn write_body(&self, w: &mut NetSerWriter<'_>) {
        // Exact order: 0: Initialized, 1: LightingEnabled, 2: MapId, 3: MapPaused
        w.write_bool(self.initialized);
        w.write_bool(self.lighting_enabled);
        w.write_i32(self.map_id);
        w.write_bool(self.map_paused);
    }

    pub fn read_body(r: &mut NetSerReader<'_>) -> Result<Self> {
        Ok(Self {
            initialized: r.read_bool()?,
            lighting_enabled: r.read_bool()?,
            map_id: r.read_i32()?,
            map_paused: r.read_bool()?,
        })
    }
}

/// `Robust.Shared.Map.Components.MapGridComponentState` (TypeID `140`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapGridComponentState {
    pub chunk_size: u16,
    pub full_grid_data: Vec<((i32, i32), ChunkDatum)>,
    pub last_tile_modified_tick: u32,
}

impl MapGridComponentState {
    pub fn write_body(&self, w: &mut NetSerWriter<'_>, schema: &ProtocolSchema) {
        // Exact order: 0: ChunkSize, 1: FullGridData, 2: LastTileModifiedTick
        w.write_u16(self.chunk_size);
        w.write_dict_field(
            Some(&self.full_grid_data),
            schema.core.dict_vec2i_chunk,
            schema.core.kvp_vec2i_chunk_array,
            |w, &(cx, cy)| w.write_vec2i(cx, cy),
            |w, chunk| chunk.write(w, schema),
        );
        w.write_u32(self.last_tile_modified_tick);
    }

    pub fn read_body(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Self> {
        let chunk_size = r.read_u16()?;
        let full_grid_data = r
            .read_dict_field(
                schema.core.dict_vec2i_chunk,
                schema.core.kvp_vec2i_chunk_array,
                |r| r.read_vec2i(),
                |r| ChunkDatum::read(r, schema),
            )?
            .unwrap_or_default();
        let last_tile_modified_tick = r.read_u32()?;
        Ok(Self {
            chunk_size,
            full_grid_data,
            last_tile_modified_tick,
        })
    }
}

/// `Robust.Shared.Map.Components.MapGridComponentDeltaState` (TypeID `152`).
///
/// Note field order differs from `MapGridComponentState`: `ChunkData` sorts
/// before `ChunkSize` in `StringComparer.Ordinal`!
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapGridComponentDeltaState {
    pub chunk_data: Option<Vec<((i32, i32), ChunkDatum)>>,
    pub chunk_size: u16,
    pub last_tile_modified_tick: u32,
}

impl MapGridComponentDeltaState {
    pub fn write_body(&self, w: &mut NetSerWriter<'_>, schema: &ProtocolSchema) {
        // Exact order: 0: ChunkData, 1: ChunkSize, 2: LastTileModifiedTick
        w.write_dict_field(
            self.chunk_data.as_deref(),
            schema.core.dict_vec2i_chunk,
            schema.core.kvp_vec2i_chunk_array,
            |w, &(cx, cy)| w.write_vec2i(cx, cy),
            |w, chunk| chunk.write(w, schema),
        );
        w.write_u16(self.chunk_size);
        w.write_u32(self.last_tile_modified_tick);
    }

    pub fn read_body(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Self> {
        let chunk_data = r.read_dict_field(
            schema.core.dict_vec2i_chunk,
            schema.core.kvp_vec2i_chunk_array,
            |r| r.read_vec2i(),
            |r| ChunkDatum::read(r, schema),
        )?;
        let chunk_size = r.read_u16()?;
        let last_tile_modified_tick = r.read_u32()?;
        Ok(Self {
            chunk_data,
            chunk_size,
            last_tile_modified_tick,
        })
    }
}

/// `OpenDreamShared.Rendering.SharedDMISpriteComponent+DMISpriteComponentState` (TypeID `264`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DmiSpriteComponentState {
    pub appearance_id: Option<u32>,
    pub screen_location: Option<ScreenLocation>,
}

impl DmiSpriteComponentState {
    pub fn world_sprite(appearance_id: u32) -> Self {
        Self {
            appearance_id: Some(appearance_id),
            screen_location: None,
        }
    }

    pub fn screen_sprite(appearance_id: u32, screen_location: ScreenLocation) -> Self {
        Self {
            appearance_id: Some(appearance_id),
            screen_location: Some(screen_location),
        }
    }

    pub fn write_body(&self, w: &mut NetSerWriter<'_>, schema: &ProtocolSchema) {
        // Exact order: 0: AppearanceId, 1: ScreenLocation
        w.write_nullable(self.appearance_id, |w, id| w.write_u32(id));
        ScreenLocation::write_field(self.screen_location.as_ref(), w, schema);
    }

    pub fn read_body(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Self> {
        let appearance_id = r.read_nullable(|r| r.read_u32())?;
        let screen_location = ScreenLocation::read_field(r, schema)?;
        Ok(Self {
            appearance_id,
            screen_location,
        })
    }
}

/// `OpenDreamShared.Rendering.SightFlags` bit constants (underlying `System.Int32`).
pub mod sight_flags {
    pub const NONE: i32 = 0;
    pub const BLIND: i32 = 1;
    pub const SEE_MOBS: i32 = 4;
    pub const SEE_OBJS: i32 = 8;
    pub const SEE_TURFS: i32 = 16;
    pub const SEE_SELF: i32 = 32;
    pub const SEE_INFRARED: i32 = 64;
    pub const SEE_PIXELS: i32 = 256;
    pub const SEE_THROUGH_OPAQUE: i32 = 512;
    pub const SEE_BLACKNESS: i32 = 1024;
}

/// `OpenDreamShared.Rendering.DreamMobSightComponentState` (TypeID `298`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DreamMobSightComponentState {
    pub see_invisibility: i8,
    pub sight: i32,
}

impl Default for DreamMobSightComponentState {
    fn default() -> Self {
        Self {
            see_invisibility: 25,
            sight: sight_flags::NONE,
        }
    }
}

impl DreamMobSightComponentState {
    pub fn write_body(&self, w: &mut NetSerWriter<'_>) {
        // Exact order: 0: SeeInvisibility (sbyte), 1: Sight (SightFlags : int)
        w.write_i8(self.see_invisibility);
        w.write_i32(self.sight);
    }

    pub fn read_body(r: &mut NetSerReader<'_>) -> Result<Self> {
        let see_invisibility = r.read_i8()?;
        let sight = r.read_i32()?;
        Ok(Self {
            see_invisibility,
            sight,
        })
    }
}

/// `OpenDreamShared.Dream.GeneratorDistribution` (enum underlying `System.Int32`, TypeID `322`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum GeneratorDistribution {
    #[default]
    Constant = 0,
    Uniform = 1,
    Normal = 2,
    Linear = 3,
    Square = 4,
}

impl GeneratorDistribution {
    pub fn from_i32(v: i32) -> Result<Self> {
        match v {
            0 => Ok(Self::Constant),
            1 => Ok(Self::Uniform),
            2 => Ok(Self::Normal),
            3 => Ok(Self::Linear),
            4 => Ok(Self::Square),
            _ => bail!("invalid GeneratorDistribution {v}"),
        }
    }
}

/// `OpenDreamShared.Dream.GeneratorNum` (TypeID `326`, implements `IGeneratorNum` and `IGeneratorVector`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GeneratorNum {
    pub low: f32,
    pub high: f32,
    pub distribution: GeneratorDistribution,
    pub prefers_vector3: bool,
}

impl GeneratorNum {
    #[inline]
    pub const fn constant(value: f32) -> Self {
        Self {
            low: value,
            high: value,
            distribution: GeneratorDistribution::Constant,
            prefers_vector3: false,
        }
    }

    #[inline]
    pub const fn new(low: f32, high: f32, distribution: GeneratorDistribution) -> Self {
        Self {
            low,
            high,
            distribution,
            prefers_vector3: false,
        }
    }

    pub fn write_body(&self, w: &mut NetSerWriter<'_>) {
        // Exact Ordinal order: 0: <PrefersVector3>k__BackingField, 1: <distribution>P, 2: <high>P, 3: <low>P
        w.write_bool(self.prefers_vector3);
        w.write_i32(self.distribution as i32);
        w.write_f32(self.high);
        w.write_f32(self.low);
    }

    pub fn read_body(r: &mut NetSerReader<'_>) -> Result<Self> {
        let prefers_vector3 = r.read_bool()?;
        let distribution = GeneratorDistribution::from_i32(r.read_i32()?)?;
        let high = r.read_f32()?;
        let low = r.read_f32()?;
        Ok(Self {
            low,
            high,
            distribution,
            prefers_vector3,
        })
    }

    /// Writes a polymorphic `IGeneratorNum?` field (`0` = null, else `TypeID 326` + body).
    pub fn write_field(gen: Option<&Self>, w: &mut NetSerWriter<'_>, schema: &ProtocolSchema) {
        match gen {
            None => w.write_varuint32(0),
            Some(g) => {
                w.write_varuint32(schema.core.generator_num);
                g.write_body(w);
            }
        }
    }

    /// Reads a polymorphic `IGeneratorNum?` field.
    pub fn read_field(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Option<Self>> {
        match r.read_polymorphic_type_id()? {
            None => Ok(None),
            Some(tid) if tid == schema.core.generator_num => Ok(Some(Self::read_body(r)?)),
            Some(other) => bail!(
                "expected IGeneratorNum TypeID {}, got {other} ({})",
                schema.core.generator_num,
                schema.type_name(other).unwrap_or("unknown")
            ),
        }
    }
}

/// Polymorphic `OpenDreamShared.Dream.IGeneratorVector` concrete implementations (TypeIDs `321`, `323..=330`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParticleVectorGenerator {
    /// `GeneratorNum` (TypeID `326`).
    Num(GeneratorNum),
    /// `GeneratorVector2` (TypeID `323`).
    Vector2 {
        low: [f32; 2],
        high: [f32; 2],
        distribution: GeneratorDistribution,
        prefers_vector3: bool,
    },
    /// `GeneratorVector3` (TypeID `321`).
    Vector3 {
        low: [f32; 3],
        high: [f32; 3],
        distribution: GeneratorDistribution,
        prefers_vector3: bool,
    },
    /// `GeneratorBox2` (TypeID `330`).
    Box2 {
        low: [f32; 2],
        high: [f32; 2],
        distribution: GeneratorDistribution,
        prefers_vector3: bool,
    },
    /// `GeneratorBox3` (TypeID `329`).
    Box3 {
        low: [f32; 3],
        high: [f32; 3],
        distribution: GeneratorDistribution,
        prefers_vector3: bool,
    },
    /// `GeneratorSquare` (TypeID `324`).
    Square {
        low: [f32; 2],
        high: [f32; 2],
        distribution: GeneratorDistribution,
        prefers_vector3: bool,
    },
    /// `GeneratorCube` (TypeID `327`).
    Cube {
        low: [f32; 3],
        high: [f32; 3],
        distribution: GeneratorDistribution,
        prefers_vector3: bool,
    },
    /// `GeneratorCircle` (TypeID `328`).
    Circle {
        low: f32,
        high: f32,
        distribution: GeneratorDistribution,
        prefers_vector3: bool,
    },
    /// `GeneratorSphere` (TypeID `325`).
    Sphere {
        low: f32,
        high: f32,
        distribution: GeneratorDistribution,
        prefers_vector3: bool,
    },
}

impl ParticleVectorGenerator {
    #[inline]
    pub const fn constant_num(v: f32) -> Self {
        Self::Num(GeneratorNum::constant(v))
    }

    #[inline]
    pub const fn constant_vec2(v: [f32; 2]) -> Self {
        Self::Vector2 {
            low: v,
            high: v,
            distribution: GeneratorDistribution::Constant,
            prefers_vector3: false,
        }
    }

    #[inline]
    pub const fn constant_vec3(v: [f32; 3]) -> Self {
        Self::Vector3 {
            low: v,
            high: v,
            distribution: GeneratorDistribution::Constant,
            prefers_vector3: true,
        }
    }

    #[inline]
    pub const fn vector2(low: [f32; 2], high: [f32; 2], distribution: GeneratorDistribution) -> Self {
        Self::Vector2 {
            low,
            high,
            distribution,
            prefers_vector3: false,
        }
    }

    #[inline]
    pub const fn vector3(low: [f32; 3], high: [f32; 3], distribution: GeneratorDistribution) -> Self {
        Self::Vector3 {
            low,
            high,
            distribution,
            prefers_vector3: true,
        }
    }

    #[inline]
    pub const fn box2(low: [f32; 2], high: [f32; 2], distribution: GeneratorDistribution) -> Self {
        Self::Box2 {
            low,
            high,
            distribution,
            prefers_vector3: false,
        }
    }

    #[inline]
    pub const fn box3(low: [f32; 3], high: [f32; 3], distribution: GeneratorDistribution) -> Self {
        Self::Box3 {
            low,
            high,
            distribution,
            prefers_vector3: true,
        }
    }

    #[inline]
    pub const fn square(low: [f32; 2], high: [f32; 2], distribution: GeneratorDistribution) -> Self {
        Self::Square {
            low,
            high,
            distribution,
            prefers_vector3: false,
        }
    }

    #[inline]
    pub const fn cube(low: [f32; 3], high: [f32; 3], distribution: GeneratorDistribution) -> Self {
        Self::Cube {
            low,
            high,
            distribution,
            prefers_vector3: true,
        }
    }

    #[inline]
    pub const fn circle(low: f32, high: f32, distribution: GeneratorDistribution) -> Self {
        Self::Circle {
            low,
            high,
            distribution,
            prefers_vector3: false,
        }
    }

    #[inline]
    pub const fn sphere(low: f32, high: f32, distribution: GeneratorDistribution) -> Self {
        Self::Sphere {
            low,
            high,
            distribution,
            prefers_vector3: true,
        }
    }

    /// Writes a polymorphic `IGeneratorVector?` field (`0` = null, else concrete TypeID + body).
    pub fn write_field(gen: Option<&Self>, w: &mut NetSerWriter<'_>, schema: &ProtocolSchema) {
        let Some(g) = gen else {
            w.write_varuint32(0);
            return;
        };
        let c = &schema.core;
        match *g {
            Self::Num(n) => {
                w.write_varuint32(c.generator_num);
                n.write_body(w);
            }
            Self::Vector2 {
                low,
                high,
                distribution,
                prefers_vector3,
            } => {
                w.write_varuint32(c.generator_vector2);
                w.write_bool(prefers_vector3);
                w.write_i32(distribution as i32);
                w.write_vec2(high[0], high[1]);
                w.write_vec2(low[0], low[1]);
            }
            Self::Vector3 {
                low,
                high,
                distribution,
                prefers_vector3,
            } => {
                w.write_varuint32(c.generator_vector3);
                w.write_bool(prefers_vector3);
                w.write_i32(distribution as i32);
                w.write_vec3(high[0], high[1], high[2]);
                w.write_vec3(low[0], low[1], low[2]);
            }
            Self::Box2 {
                low,
                high,
                distribution,
                prefers_vector3,
            } => {
                w.write_varuint32(c.generator_box2);
                w.write_bool(prefers_vector3);
                w.write_i32(distribution as i32);
                w.write_vec2(high[0], high[1]);
                w.write_vec2(low[0], low[1]);
            }
            Self::Box3 {
                low,
                high,
                distribution,
                prefers_vector3,
            } => {
                w.write_varuint32(c.generator_box3);
                w.write_bool(prefers_vector3);
                w.write_i32(distribution as i32);
                w.write_vec3(high[0], high[1], high[2]);
                w.write_vec3(low[0], low[1], low[2]);
            }
            Self::Square {
                low,
                high,
                distribution,
                prefers_vector3,
            } => {
                w.write_varuint32(c.generator_square);
                w.write_bool(prefers_vector3);
                w.write_i32(distribution as i32);
                w.write_vec2(high[0], high[1]);
                w.write_vec2(low[0], low[1]);
            }
            Self::Cube {
                low,
                high,
                distribution,
                prefers_vector3,
            } => {
                w.write_varuint32(c.generator_cube);
                w.write_bool(prefers_vector3);
                w.write_i32(distribution as i32);
                w.write_vec3(high[0], high[1], high[2]);
                w.write_vec3(low[0], low[1], low[2]);
            }
            Self::Circle {
                low,
                high,
                distribution,
                prefers_vector3,
            } => {
                w.write_varuint32(c.generator_circle);
                w.write_bool(prefers_vector3);
                w.write_i32(distribution as i32);
                w.write_f32(high);
                w.write_f32(low);
            }
            Self::Sphere {
                low,
                high,
                distribution,
                prefers_vector3,
            } => {
                w.write_varuint32(c.generator_sphere);
                w.write_bool(prefers_vector3);
                w.write_i32(distribution as i32);
                w.write_f32(high);
                w.write_f32(low);
            }
        }
    }

    /// Reads a polymorphic `IGeneratorVector?` field.
    pub fn read_field(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Option<Self>> {
        let Some(tid) = r.read_polymorphic_type_id()? else {
            return Ok(None);
        };
        let c = &schema.core;
        let g = if tid == c.generator_num {
            Self::Num(GeneratorNum::read_body(r)?)
        } else if tid == c.generator_vector2 {
            let prefers_vector3 = r.read_bool()?;
            let distribution = GeneratorDistribution::from_i32(r.read_i32()?)?;
            let high = r.read_vec2()?;
            let low = r.read_vec2()?;
            Self::Vector2 {
                low,
                high,
                distribution,
                prefers_vector3,
            }
        } else if tid == c.generator_vector3 {
            let prefers_vector3 = r.read_bool()?;
            let distribution = GeneratorDistribution::from_i32(r.read_i32()?)?;
            let high = r.read_vec3()?;
            let low = r.read_vec3()?;
            Self::Vector3 {
                low,
                high,
                distribution,
                prefers_vector3,
            }
        } else if tid == c.generator_box2 {
            let prefers_vector3 = r.read_bool()?;
            let distribution = GeneratorDistribution::from_i32(r.read_i32()?)?;
            let high = r.read_vec2()?;
            let low = r.read_vec2()?;
            Self::Box2 {
                low,
                high,
                distribution,
                prefers_vector3,
            }
        } else if tid == c.generator_box3 {
            let prefers_vector3 = r.read_bool()?;
            let distribution = GeneratorDistribution::from_i32(r.read_i32()?)?;
            let high = r.read_vec3()?;
            let low = r.read_vec3()?;
            Self::Box3 {
                low,
                high,
                distribution,
                prefers_vector3,
            }
        } else if tid == c.generator_square {
            let prefers_vector3 = r.read_bool()?;
            let distribution = GeneratorDistribution::from_i32(r.read_i32()?)?;
            let high = r.read_vec2()?;
            let low = r.read_vec2()?;
            Self::Square {
                low,
                high,
                distribution,
                prefers_vector3,
            }
        } else if tid == c.generator_cube {
            let prefers_vector3 = r.read_bool()?;
            let distribution = GeneratorDistribution::from_i32(r.read_i32()?)?;
            let high = r.read_vec3()?;
            let low = r.read_vec3()?;
            Self::Cube {
                low,
                high,
                distribution,
                prefers_vector3,
            }
        } else if tid == c.generator_circle {
            let prefers_vector3 = r.read_bool()?;
            let distribution = GeneratorDistribution::from_i32(r.read_i32()?)?;
            let high = r.read_f32()?;
            let low = r.read_f32()?;
            Self::Circle {
                low,
                high,
                distribution,
                prefers_vector3,
            }
        } else if tid == c.generator_sphere {
            let prefers_vector3 = r.read_bool()?;
            let distribution = GeneratorDistribution::from_i32(r.read_i32()?)?;
            let high = r.read_f32()?;
            let low = r.read_f32()?;
            Self::Sphere {
                low,
                high,
                distribution,
                prefers_vector3,
            }
        } else {
            bail!(
                "unsupported IGeneratorVector TypeID {tid} ({})",
                schema.type_name(tid).unwrap_or("unknown")
            );
        };
        Ok(Some(g))
    }
}

/// Writes an `OpenDreamShared.Dream.ImmutableAppearance` (TypeID `283`) via `NetSerializer`
/// `GenericSerializer` carrying `registered_id` for `ParticleData.TextureList`.
///
/// `OpenDreamClient`'s `ClientDreamParticlesSystem` resolves each particle texture solely
/// via `appearance.MustGetId()` against `ClientAppearanceSystem`, so setting `_registeredId`
/// alongside default field values satisfies both `NetSerializer` deserialization and rendering.
fn write_particle_texture_appearance(
    appearance_id: u32,
    w: &mut NetSerWriter<'_>,
    schema: &ProtocolSchema,
) {
    const IDENTITY_COLOR_MATRIX_20: [f32; 20] = [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0,
        0.0, 0.0,
    ];
    const IDENTITY_TRANSFORM_6: [f32; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

    let s_tid = schema.core.string;
    w.write_varuint32(schema.core.immutable_appearance);
    // Exact 38-field Ordinal order from schema/opendream_299.2.2.json (TypeID 283):
    // 0: Alpha (u8)
    w.write_u8(255);
    // 1: AppearanceFlags (enum i32)
    w.write_i32(0);
    // 2: BlendMode (enum i32)
    w.write_i32(0);
    // 3: Color (A, B, G, R f32_le)
    w.write_color_rgba_f32(1.0, 1.0, 1.0, 1.0);
    // 4: ColorMatrix (20 x f32_le)
    for v in IDENTITY_COLOR_MATRIX_20 {
        w.write_f32(v);
    }
    // 5: Desc (string)
    w.write_mapped_string_field(Some(""), s_tid);
    // 6: Direction (AtomDirection : u8, South = 2)
    w.write_u8(2);
    // 7: EnabledMouseEvents (enum i32)
    w.write_i32(0);
    // 8: Filters (DreamFilter[] -> empty non-null array)
    w.write_varuint32(1);
    // 9: GlideSize (f32)
    w.write_f32(0.0);
    // 10: Icon (Nullable<i32>)
    w.write_nullable(None::<i32>, |w, v| w.write_i32(v));
    // 11: IconState (string)
    w.write_mapped_string_field(None, s_tid);
    // 12: InheritsDirection (bool)
    w.write_bool(true);
    // 13: Invisibility (i8)
    w.write_i8(0);
    // 14: Layer (f32)
    w.write_f32(-1.0);
    // 15: Maptext (string)
    w.write_mapped_string_field(None, s_tid);
    // 16: MaptextOffset (Vector2i)
    w.write_vec2i(0, 0);
    // 17: MaptextSize (Vector2i)
    w.write_vec2i(32, 32);
    // 18: MouseDragPointer (i32)
    w.write_i32(0);
    // 19: MouseDropPointer (i32)
    w.write_i32(0);
    // 20: MouseDropZone (bool)
    w.write_bool(false);
    // 21: MouseOpacity (enum i32, PixelOpaque = 1)
    w.write_i32(1);
    // 22: MouseOverPointer (i32)
    w.write_i32(0);
    // 23: Name (string)
    w.write_mapped_string_field(Some(""), s_tid);
    // 24: Opacity (bool)
    w.write_bool(false);
    // 25: Overlays (ImmutableAppearance[] -> empty non-null array)
    w.write_varuint32(1);
    // 26: Override (bool)
    w.write_bool(false);
    // 27: PixelOffset (Vector2i)
    w.write_vec2i(0, 0);
    // 28: PixelOffset2 (Vector2i)
    w.write_vec2i(0, 0);
    // 29: Plane (i32)
    w.write_i32(-32767);
    // 30: RenderSource (string)
    w.write_mapped_string_field(None, s_tid);
    // 31: RenderTarget (string)
    w.write_mapped_string_field(None, s_tid);
    // 32: Transform (float[])
    w.write_array(Some(&IDENTITY_TRANSFORM_6), |w, &f| w.write_f32(f));
    // 33: Underlays (ImmutableAppearance[] -> empty non-null array)
    w.write_varuint32(1);
    // 34: Verbs (int[] -> empty non-null array)
    w.write_varuint32(1);
    // 35: VisContents (NetEntity[] -> empty non-null array)
    w.write_varuint32(1);
    // 36: VisFlags (enum i32)
    w.write_i32(0);
    // 37: _registeredId (Nullable<u32>)
    w.write_nullable(Some(appearance_id), |w, id| w.write_u32(id));
}

/// Reads an `ImmutableAppearance` (TypeID `283`) encoded by `NetSerializer` and returns
/// its `_registeredId`, enforcing a strict nesting depth cap against stack-overflow DoS.
fn read_particle_texture_appearance(
    r: &mut NetSerReader<'_>,
    schema: &ProtocolSchema,
    depth: u8,
) -> Result<u32> {
    if depth > 8 {
        bail!("ImmutableAppearance nesting depth {depth} in ParticleData.TextureList exceeds cap 8");
    }
    let Some(tid) = r.read_polymorphic_type_id()? else {
        bail!("null ImmutableAppearance element in ParticleData.TextureList");
    };
    if tid != schema.core.immutable_appearance {
        bail!(
            "ParticleData.TextureList expected ImmutableAppearance TypeID {}, got {tid}",
            schema.core.immutable_appearance
        );
    }
    let s_tid = schema.core.string;
    let _alpha = r.read_u8()?;
    let _appearance_flags = r.read_i32()?;
    let _blend_mode = r.read_i32()?;
    let _color = r.read_color_rgba_f32()?;
    for _ in 0..20 {
        let _ = r.read_f32()?;
    }
    let _desc = r.read_mapped_string_field(s_tid)?;
    let _dir = r.read_u8()?;
    let _mouse_events = r.read_i32()?;
    let filters_raw_len = r.read_varuint32()?;
    if filters_raw_len > 1 {
        bail!("non-empty DreamFilter[] inside ParticleData.TextureList is unsupported");
    }
    let _glide_size = r.read_f32()?;
    let _icon = r.read_nullable(|r| r.read_i32())?;
    let _icon_state = r.read_mapped_string_field(s_tid)?;
    let _inherits_dir = r.read_bool()?;
    let _invisibility = r.read_i8()?;
    let _layer = r.read_f32()?;
    let _maptext = r.read_mapped_string_field(s_tid)?;
    let _maptext_offset = r.read_vec2i()?;
    let _maptext_size = r.read_vec2i()?;
    let _mouse_drag_pointer = r.read_i32()?;
    let _mouse_drop_pointer = r.read_i32()?;
    let _mouse_drop_zone = r.read_bool()?;
    let _mouse_opacity = r.read_i32()?;
    let _mouse_over_pointer = r.read_i32()?;
    let _name = r.read_mapped_string_field(s_tid)?;
    let _opacity = r.read_bool()?;
    let _overlays = r.read_array(|r| read_particle_texture_appearance(r, schema, depth + 1))?;
    let _override_flag = r.read_bool()?;
    let _pixel_offset = r.read_vec2i()?;
    let _pixel_offset2 = r.read_vec2i()?;
    let _plane = r.read_i32()?;
    let _render_source = r.read_mapped_string_field(s_tid)?;
    let _render_target = r.read_mapped_string_field(s_tid)?;
    let _transform = r.read_array(|r| r.read_f32())?;
    let _underlays = r.read_array(|r| read_particle_texture_appearance(r, schema, depth + 1))?;
    let _verbs = r.read_array(|r| r.read_i32())?;
    let _vis_contents = r.read_array(|r| r.read_i32())?;
    let _vis_flags = r.read_i32()?;
    let registered_id = r.read_nullable(|r| r.read_u32())?;
    registered_id.ok_or_else(|| {
        anyhow::anyhow!("ImmutableAppearance in ParticleData.TextureList missing _registeredId")
    })
}

/// `OpenDreamShared.Rendering.DreamParticlesComponent+ParticleData` (TypeID `280`).
#[derive(Clone, Debug, PartialEq)]
pub struct ParticleData {
    pub width: i32,
    pub height: i32,
    pub count: i32,
    pub spawning: f32,
    pub bound1: [f32; 3],
    pub bound2: [f32; 3],
    pub gravity: [f32; 3],
    /// RGBA float colors `[r, g, b, a]` in `0.0..=1.0`.
    pub gradient: Vec<[f32; 4]>,
    /// `System.Numerics.Matrix3x2` (`[m11, m12, m21, m22, m31, m32]`).
    pub transform: [f32; 6],
    /// Registered appearance IDs (`ImmutableAppearance._registeredId`) referenced as particle textures.
    pub texture_list: Vec<u32>,
    pub lifespan: Option<GeneratorNum>,
    pub fade_in: Option<GeneratorNum>,
    pub fade_out: Option<GeneratorNum>,
    pub spawn_position: Option<ParticleVectorGenerator>,
    pub spawn_velocity: Option<ParticleVectorGenerator>,
    pub friction: Option<ParticleVectorGenerator>,
    /// Scaling generator (defaults to `Some(ParticleVectorGenerator::constant_num(1.0))` matching
    /// `ParticleData.Scale` because `ClientDreamParticlesSystem` dereferences `data.Scale` directly).
    pub scale: Option<ParticleVectorGenerator>,
    pub rotation: Option<GeneratorNum>,
    pub growth: Option<ParticleVectorGenerator>,
    pub spin: Option<GeneratorNum>,
    pub drift: Option<ParticleVectorGenerator>,
}

impl Default for ParticleData {
    fn default() -> Self {
        Self {
            width: 32,
            height: 32,
            count: 0,
            spawning: 0.0,
            bound1: [-1000.0, -1000.0, -1000.0],
            bound2: [1000.0, 1000.0, 1000.0],
            gravity: [0.0, 0.0, 0.0],
            gradient: Vec::new(),
            transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            texture_list: Vec::new(),
            lifespan: None,
            fade_in: None,
            fade_out: None,
            spawn_position: None,
            spawn_velocity: None,
            friction: None,
            scale: Some(ParticleVectorGenerator::constant_num(1.0)),
            rotation: None,
            growth: None,
            spin: None,
            drift: None,
        }
    }
}

impl ParticleData {
    pub fn write_body(&self, w: &mut NetSerWriter<'_>, schema: &ProtocolSchema) {
        // Exact 21-field Ordinal order from schema/opendream_299.2.2.json (TypeID 280):
        // 0: Bound1, 1: Bound2, 2: Count, 3: Drift, 4: FadeIn, 5: FadeOut, 6: Friction,
        // 7: Gradient, 8: Gravity, 9: Growth, 10: Height, 11: Lifespan, 12: Rotation,
        // 13: Scale, 14: SpawnPosition, 15: SpawnVelocity, 16: Spawning, 17: Spin,
        // 18: TextureList, 19: Transform, 20: Width
        w.write_vec3(self.bound1[0], self.bound1[1], self.bound1[2]);
        w.write_vec3(self.bound2[0], self.bound2[1], self.bound2[2]);
        w.write_i32(self.count);
        ParticleVectorGenerator::write_field(self.drift.as_ref(), w, schema);
        GeneratorNum::write_field(self.fade_in.as_ref(), w, schema);
        GeneratorNum::write_field(self.fade_out.as_ref(), w, schema);
        ParticleVectorGenerator::write_field(self.friction.as_ref(), w, schema);
        w.write_array(Some(&self.gradient), |w, &[r, g, b, a]| {
            w.write_color_rgba_f32(r, g, b, a);
        });
        w.write_vec3(self.gravity[0], self.gravity[1], self.gravity[2]);
        ParticleVectorGenerator::write_field(self.growth.as_ref(), w, schema);
        w.write_i32(self.height);
        GeneratorNum::write_field(self.lifespan.as_ref(), w, schema);
        GeneratorNum::write_field(self.rotation.as_ref(), w, schema);
        ParticleVectorGenerator::write_field(self.scale.as_ref(), w, schema);
        ParticleVectorGenerator::write_field(self.spawn_position.as_ref(), w, schema);
        ParticleVectorGenerator::write_field(self.spawn_velocity.as_ref(), w, schema);
        w.write_f32(self.spawning);
        GeneratorNum::write_field(self.spin.as_ref(), w, schema);
        w.write_array(Some(&self.texture_list), |w, &app_id| {
            write_particle_texture_appearance(app_id, w, schema);
        });
        w.write_matrix3x2(self.transform);
        w.write_i32(self.width);
    }

    pub fn read_body(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Self> {
        let bound1 = r.read_vec3()?;
        let bound2 = r.read_vec3()?;
        let count = r.read_i32()?;
        let drift = ParticleVectorGenerator::read_field(r, schema)?;
        let fade_in = GeneratorNum::read_field(r, schema)?;
        let fade_out = GeneratorNum::read_field(r, schema)?;
        let friction = ParticleVectorGenerator::read_field(r, schema)?;
        let gradient = r
            .read_array(|r| r.read_color_rgba_f32())?
            .unwrap_or_default();
        let gravity = r.read_vec3()?;
        let growth = ParticleVectorGenerator::read_field(r, schema)?;
        let height = r.read_i32()?;
        let lifespan = GeneratorNum::read_field(r, schema)?;
        let rotation = GeneratorNum::read_field(r, schema)?;
        let scale = ParticleVectorGenerator::read_field(r, schema)?;
        let spawn_position = ParticleVectorGenerator::read_field(r, schema)?;
        let spawn_velocity = ParticleVectorGenerator::read_field(r, schema)?;
        let spawning = r.read_f32()?;
        let spin = GeneratorNum::read_field(r, schema)?;
        let texture_list = r
            .read_array(|r| read_particle_texture_appearance(r, schema, 0))?
            .unwrap_or_default();
        let transform = r.read_matrix3x2()?;
        let width = r.read_i32()?;
        Ok(Self {
            width,
            height,
            count,
            spawning,
            bound1,
            bound2,
            gravity,
            gradient,
            transform,
            texture_list,
            lifespan,
            fade_in,
            fade_out,
            spawn_position,
            spawn_velocity,
            friction,
            scale,
            rotation,
            growth,
            spin,
            drift,
        })
    }
}

/// `OpenDreamShared.Rendering.DreamParticlesComponent+DreamParticlesComponent_AutoState` (TypeID `297`, ComponentNetID `11`).
///
/// Boxes [`ParticleData`] so [`ComponentState`] stays compact for transform/sprite-heavy ticks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DreamParticlesComponentState {
    pub data: Option<Box<ParticleData>>,
}

impl DreamParticlesComponentState {
    pub fn new(data: ParticleData) -> Self {
        Self {
            data: Some(Box::new(data)),
        }
    }

    pub const fn none() -> Self {
        Self { data: None }
    }

    pub fn write_body(&self, w: &mut NetSerWriter<'_>, schema: &ProtocolSchema) {
        // Exact order: 0: Data (ParticleData, sealed reference class -> ObjectSerializer TypeID 280 or 0)
        match &self.data {
            None => w.write_varuint32(0),
            Some(data) => {
                w.write_varuint32(schema.core.particle_data);
                data.write_body(w, schema);
            }
        }
    }

    pub fn read_body(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Self> {
        let data = match r.read_polymorphic_type_id()? {
            None => None,
            Some(tid) if tid == schema.core.particle_data => {
                Some(Box::new(ParticleData::read_body(r, schema)?))
            }
            Some(other) => bail!(
                "DreamParticlesComponent_AutoState.Data expected TypeID {}, got {other}",
                schema.core.particle_data
            ),
        };
        Ok(Self { data })
    }
}

/// Polymorphic `IComponentState` payload carried by [`ComponentChange`].
#[derive(Clone, Debug, PartialEq)]
pub enum ComponentState {
    MetaData(MetaDataComponentState),
    Transform(TransformComponentState),
    TransformDelta(TransformComponentDeltaState),
    Eye(EyeComponentState),
    Map(MapComponentState),
    MapGrid(MapGridComponentState),
    MapGridDelta(MapGridComponentDeltaState),
    DmiSprite(DmiSpriteComponentState),
    DreamMobSight(DreamMobSightComponentState),
    DreamParticles(DreamParticlesComponentState),
    /// Pre-encoded NetSerializer body for any other component state TypeID.
    Raw { type_id: u32, body: Vec<u8> },
}

impl ComponentState {
    pub fn write_polymorphic(&self, w: &mut NetSerWriter<'_>, schema: &ProtocolSchema) {
        let c = &schema.core;
        match self {
            Self::MetaData(s) => {
                w.write_varuint32(c.metadata_state);
                s.write_body(w, schema);
            }
            Self::Transform(s) => {
                w.write_varuint32(c.transform_state);
                s.write_body(w);
            }
            Self::TransformDelta(s) => {
                w.write_varuint32(c.transform_delta);
                s.write_body(w);
            }
            Self::Eye(s) => {
                w.write_varuint32(c.eye_state);
                s.write_body(w);
            }
            Self::Map(s) => {
                w.write_varuint32(c.map_state);
                s.write_body(w);
            }
            Self::MapGrid(s) => {
                w.write_varuint32(c.map_grid_state);
                s.write_body(w, schema);
            }
            Self::MapGridDelta(s) => {
                w.write_varuint32(c.map_grid_delta);
                s.write_body(w, schema);
            }
            Self::DmiSprite(s) => {
                w.write_varuint32(c.dmi_sprite_state);
                s.write_body(w, schema);
            }
            Self::DreamMobSight(s) => {
                w.write_varuint32(c.dream_mob_sight_state);
                s.write_body(w);
            }
            Self::DreamParticles(s) => {
                w.write_varuint32(c.dream_particles_state);
                s.write_body(w, schema);
            }
            Self::Raw { type_id, body } => {
                w.write_varuint32(*type_id);
                w.write_raw_bytes(body);
            }
        }
    }

    pub fn read_polymorphic(
        r: &mut NetSerReader<'_>,
        schema: &ProtocolSchema,
    ) -> Result<Option<Self>> {
        let Some(tid) = r.read_polymorphic_type_id()? else {
            return Ok(None);
        };
        let c = &schema.core;
        let state = if tid == c.metadata_state {
            Self::MetaData(MetaDataComponentState::read_body(r, schema)?)
        } else if tid == c.transform_state {
            Self::Transform(TransformComponentState::read_body(r)?)
        } else if tid == c.transform_delta {
            Self::TransformDelta(TransformComponentDeltaState::read_body(r)?)
        } else if tid == c.eye_state {
            Self::Eye(EyeComponentState::read_body(r)?)
        } else if tid == c.map_state {
            Self::Map(MapComponentState::read_body(r)?)
        } else if tid == c.map_grid_state {
            Self::MapGrid(MapGridComponentState::read_body(r, schema)?)
        } else if tid == c.map_grid_delta {
            Self::MapGridDelta(MapGridComponentDeltaState::read_body(r, schema)?)
        } else if tid == c.dmi_sprite_state {
            Self::DmiSprite(DmiSpriteComponentState::read_body(r, schema)?)
        } else if tid == c.dream_mob_sight_state {
            Self::DreamMobSight(DreamMobSightComponentState::read_body(r)?)
        } else if tid == c.dream_particles_state {
            Self::DreamParticles(DreamParticlesComponentState::read_body(r, schema)?)
        } else {
            bail!(
                "unsupported IComponentState TypeID {tid} ({})",
                schema.type_name(tid).unwrap_or("unknown")
            );
        };
        Ok(Some(state))
    }
}

/// `Robust.Shared.GameObjects.ComponentChange` (TypeID `175`, struct -> direct).
#[derive(Clone, Debug, PartialEq)]
pub struct ComponentChange {
    pub last_modified_tick: u32,
    pub net_id: u16,
    pub state: Option<ComponentState>,
}

impl ComponentChange {
    pub fn new(last_modified_tick: u32, net_id: u16, state: ComponentState) -> Self {
        Self {
            last_modified_tick,
            net_id,
            state: Some(state),
        }
    }

    pub fn write(&self, w: &mut NetSerWriter<'_>, schema: &ProtocolSchema) {
        // Exact order: 0: LastModifiedTick, 1: NetID, 2: State
        w.write_u32(self.last_modified_tick);
        w.write_u16(self.net_id);
        match &self.state {
            None => w.write_varuint32(0),
            Some(s) => s.write_polymorphic(w, schema),
        }
    }

    pub fn read(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Self> {
        let last_modified_tick = r.read_u32()?;
        let net_id = r.read_u16()?;
        let state = ComponentState::read_polymorphic(r, schema)?;
        Ok(Self {
            last_modified_tick,
            net_id,
            state,
        })
    }
}

/// `Robust.Shared.GameObjects.EntityState` (TypeID `170`).
#[derive(Clone, Debug, PartialEq)]
pub struct EntityState {
    pub component_changes: Option<Vec<ComponentChange>>,
    pub entity_last_modified: u32,
    pub net_components: Option<Vec<u16>>,
    pub net_entity: i32,
}

impl EntityState {
    pub fn write_body(&self, w: &mut NetSerWriter<'_>, schema: &ProtocolSchema) {
        // Exact order: 0: ComponentChanges, 1: EntityLastModified, 2: NetComponents, 3: NetEntity
        w.write_array(self.component_changes.as_deref(), |w, ch| {
            ch.write(w, schema)
        });
        w.write_u32(self.entity_last_modified);
        w.write_hashset_field(
            self.net_components.as_deref(),
            schema.core.hashset_uint16,
            schema.core.uint16_array,
            |w, &net_id| w.write_u16(net_id),
        );
        w.write_i32(self.net_entity);
    }

    pub fn read_body(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Self> {
        let component_changes = r.read_array(|r| ComponentChange::read(r, schema))?;
        let entity_last_modified = r.read_u32()?;
        let net_components = r.read_hashset_field(
            schema.core.hashset_uint16,
            schema.core.uint16_array,
            |r| r.read_u16(),
        )?;
        let net_entity = r.read_i32()?;
        Ok(Self {
            component_changes,
            entity_last_modified,
            net_components,
            net_entity,
        })
    }
}

/// `Robust.Shared.GameStates.SessionState` (TypeID `162`, formerly `PlayerState`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionState {
    pub controlled_entity: Option<i32>,
    pub name: Option<String>,
    pub ping: i16,
    pub status: SessionStatus,
    pub user_id: Uuid,
}

/// Backwards-compatible alias for [`SessionState`].
pub type PlayerState = SessionState;

impl SessionState {
    pub fn write_body(&self, w: &mut NetSerWriter<'_>, schema: &ProtocolSchema) {
        // Exact order: 0: ControlledEntity, 1: Name, 2: Ping, 3: Status, 4: UserId
        w.write_nullable(self.controlled_entity, |w, eid| w.write_i32(eid));
        w.write_mapped_string_field(self.name.as_deref(), schema.core.string);
        w.write_i16(self.ping);
        w.write_u8(self.status as u8);
        w.write_guid_netser(self.user_id);
    }

    pub fn read_body(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Self> {
        let controlled_entity = r.read_nullable(|r| r.read_i32())?;
        let name = r.read_mapped_string_field(schema.core.string)?;
        let ping = r.read_i16()?;
        let status = SessionStatus::from_u8(r.read_u8()?)?;
        let user_id = r.read_guid_netser()?;
        Ok(Self {
            controlled_entity,
            name,
            ping,
            status,
            user_id,
        })
    }
}

/// `Robust.Shared.GameStates.GameState` (TypeID `164`).
///
/// Encoded with `SerializeDirect` inside `MsgState` (no leading root TypeID).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameState {
    pub entity_deletions: Option<Vec<i32>>,
    pub entity_states: Option<Vec<EntityState>>,
    pub force_send_reliably: bool,
    pub from_sequence: u32,
    pub last_processed_input: u32,
    pub player_states: Option<Vec<SessionState>>,
    pub to_sequence: u32,
}

impl GameState {
    pub fn encode_direct(&self, schema: &ProtocolSchema, dict: &MappedStrings) -> Vec<u8> {
        let mut w = NetSerWriter::with_capacity(dict, 256);
        self.write_direct(&mut w, schema);
        w.into_bytes()
    }

    pub fn write_direct(&self, w: &mut NetSerWriter<'_>, schema: &ProtocolSchema) {
        // Exact order from schema/opendream_299.2.2.json:
        // 0: EntityDeletions, 1: EntityStates, 2: ForceSendReliably, 3: FromSequence,
        // 4: LastProcessedInput, 5: PlayerStates, 6: ToSequence
        w.write_array(self.entity_deletions.as_deref(), |w, &eid| w.write_i32(eid));
        w.write_array(self.entity_states.as_deref(), |w, es| {
            w.write_varuint32(schema.core.entity_state);
            es.write_body(w, schema);
        });
        w.write_bool(self.force_send_reliably);
        w.write_u32(self.from_sequence);
        w.write_u32(self.last_processed_input);
        w.write_array(self.player_states.as_deref(), |w, ps| {
            w.write_varuint32(schema.core.session_state);
            ps.write_body(w, schema);
        });
        w.write_u32(self.to_sequence);
    }

    pub fn decode_direct(
        bytes: &[u8],
        schema: &ProtocolSchema,
        dict: &MappedStrings,
    ) -> Result<Self> {
        let mut r = NetSerReader::new(bytes, dict);
        let state = Self::read_direct(&mut r, schema)?;
        if r.remaining() != 0 {
            bail!(
                "GameState trailing unread bytes: {} remaining",
                r.remaining()
            );
        }
        Ok(state)
    }

    pub fn read_direct(r: &mut NetSerReader<'_>, schema: &ProtocolSchema) -> Result<Self> {
        let entity_deletions = r.read_array(|r| r.read_i32())?;
        let entity_states = r.read_array(|r| {
            let tid = r.read_varuint32()?;
            if tid != schema.core.entity_state {
                bail!(
                    "GameState.EntityStates expected TypeID {}, got {tid}",
                    schema.core.entity_state
                );
            }
            EntityState::read_body(r, schema)
        })?;
        let force_send_reliably = r.read_bool()?;
        let from_sequence = r.read_u32()?;
        let last_processed_input = r.read_u32()?;
        let player_states = r.read_array(|r| {
            let tid = r.read_varuint32()?;
            if tid != schema.core.session_state {
                bail!(
                    "GameState.PlayerStates expected TypeID {}, got {tid}",
                    schema.core.session_state
                );
            }
            SessionState::read_body(r, schema)
        })?;
        let to_sequence = r.read_u32()?;
        Ok(Self {
            entity_deletions,
            entity_states,
            force_send_reliably,
            from_sequence,
            last_processed_input,
            player_states,
            to_sequence,
        })
    }
}

/// `MsgState` — wraps a `GameState` with optional Zstd compression (`> 256` bytes).
#[derive(Clone, Debug, PartialEq)]
pub struct MsgState {
    pub state: GameState,
}

impl MsgState {
    pub fn new(state: GameState) -> Self {
        Self { state }
    }

    /// Zero-allocation fast-path encoder for an empty delta heartbeat `MsgState`
    /// (`entity_deletions = None`, `entity_states = None`, `player_states = None`,
    /// `force_send_reliably = false`). Writes exact wire bytes into `out` and
    /// returns the encoded byte length (`<= 24` bytes).
    pub fn encode_empty_delta_into(
        from_sequence: u32,
        to_sequence: u32,
        last_processed_input: u32,
        schema: &ProtocolSchema,
        out: &mut [u8; 32],
    ) -> Result<usize> {
        #[inline]
        fn push_varuint32(buf: &mut [u8], pos: &mut usize, mut value: u32) {
            while value >= 0x80 {
                buf[*pos] = (value as u8) | 0x80;
                *pos += 1;
                value >>= 7;
            }
            buf[*pos] = value as u8;
            *pos += 1;
        }

        let id = schema.require_msg_id("MsgState")?;
        let mut raw = [0u8; 24];
        let mut raw_len = 0usize;
        // 0: EntityDeletions = null, 1: EntityStates = null, 2: ForceSendReliably = false
        raw[0] = 0;
        raw[1] = 0;
        raw[2] = 0;
        raw_len += 3;
        // 3: FromSequence, 4: LastProcessedInput
        push_varuint32(&mut raw, &mut raw_len, from_sequence);
        push_varuint32(&mut raw, &mut raw_len, last_processed_input);
        // 5: PlayerStates = null
        raw[raw_len] = 0;
        raw_len += 1;
        // 6: ToSequence
        push_varuint32(&mut raw, &mut raw_len, to_sequence);

        // Header: [msg_id][varint32(raw_len)][varint32(0)][raw..]
        // raw_len is always 7..=19, so zigzag32(raw_len) = raw_len * 2 fits in 1 byte (< 128).
        out[0] = id;
        out[1] = (raw_len as u8) << 1;
        out[2] = 0;
        out[3..3 + raw_len].copy_from_slice(&raw[..raw_len]);
        Ok(3 + raw_len)
    }

    /// Encodes `[msg_id][varint32 uncomp_len][varint32 comp_len][payload]`,
    /// compressing with Zstd whenever `uncomp_len > 256` and compression actually
    /// shrinks the payload (otherwise falls back to `comp_len = 0`).
    pub fn encode(&self, schema: &ProtocolSchema, dict: &MappedStrings) -> Result<Vec<u8>> {
        self.encode_inner(schema, dict, None)
    }

    /// Encodes `MsgState` reusing a caller-provided [`zstd::bulk::Compressor`]
    /// context (eliminating per-tick Zstd context allocation on hot server ticks),
    /// falling back to uncompressed (`comp_len = 0`) if `compressed.len() >= raw.len()`.
    pub fn encode_with_compressor(
        &self,
        schema: &ProtocolSchema,
        dict: &MappedStrings,
        compressor: &mut zstd::bulk::Compressor<'_>,
    ) -> Result<Vec<u8>> {
        self.encode_inner(schema, dict, Some(compressor))
    }

    /// Zero-allocation-after-warmup variant of [`Self::encode_with_compressor`] that
    /// reuses caller-owned scratch buffers for raw `NetSerializer` bytes, Zstd output,
    /// and the final `MsgState` wire frame.
    pub fn encode_with_compressor_into(
        &self,
        schema: &ProtocolSchema,
        dict: &MappedStrings,
        compressor: &mut zstd::bulk::Compressor<'_>,
        raw_scratch: &mut Vec<u8>,
        comp_scratch: &mut Vec<u8>,
        wire_out: &mut Vec<u8>,
    ) -> Result<()> {
        wire_out.clear();
        if self.state.entity_deletions.is_none()
            && self.state.entity_states.is_none()
            && self.state.player_states.is_none()
            && !self.state.force_send_reliably
        {
            let mut buf = [0u8; 32];
            let len = Self::encode_empty_delta_into(
                self.state.from_sequence,
                self.state.to_sequence,
                self.state.last_processed_input,
                schema,
                &mut buf,
            )?;
            wire_out.extend_from_slice(&buf[..len]);
            return Ok(());
        }

        #[inline]
        fn push_varint32(dst: &mut Vec<u8>, value: i32) {
            let mut zz = ((value << 1) ^ (value >> 31)) as u32;
            loop {
                let mut byte = (zz & 0x7F) as u8;
                zz >>= 7;
                if zz != 0 {
                    byte |= 0x80;
                }
                dst.push(byte);
                if zz == 0 {
                    break;
                }
            }
        }

        let id = schema.require_msg_id("MsgState")?;
        let mut nw = NetSerWriter::from_vec(dict, std::mem::take(raw_scratch));
        self.state.write_direct(&mut nw, schema);
        *raw_scratch = nw.into_bytes();
        let uncomp_len = raw_scratch.len();

        if uncomp_len > MSG_STATE_COMPRESSION_THRESHOLD {
            // Conservative ZSTD_compressBound upper bound without needing direct zstd_safe dep.
            let bound = uncomp_len
                .saturating_add(uncomp_len >> 7)
                .saturating_add(512);
            comp_scratch.clear();
            if comp_scratch.capacity() < bound {
                comp_scratch.reserve(bound - comp_scratch.len());
            }
            let comp_res = compressor.compress_to_buffer(raw_scratch, comp_scratch);
            let used_compressed = match comp_res {
                Ok(_) => comp_scratch.len() < uncomp_len,
                Err(_) => {
                    *comp_scratch = compressor
                        .compress(raw_scratch)
                        .context("MsgState Zstd compression failed")?;
                    comp_scratch.len() < uncomp_len
                }
            };
            if used_compressed {
                wire_out.reserve(11 + comp_scratch.len());
                wire_out.push(id);
                push_varint32(wire_out, uncomp_len as i32);
                push_varint32(wire_out, comp_scratch.len() as i32);
                wire_out.extend_from_slice(comp_scratch);
            } else {
                wire_out.reserve(11 + uncomp_len);
                wire_out.push(id);
                push_varint32(wire_out, uncomp_len as i32);
                push_varint32(wire_out, 0);
                wire_out.extend_from_slice(raw_scratch);
            }
        } else {
            wire_out.reserve(11 + uncomp_len);
            wire_out.push(id);
            push_varint32(wire_out, uncomp_len as i32);
            push_varint32(wire_out, 0);
            wire_out.extend_from_slice(raw_scratch);
        }

        Ok(())
    }

    fn encode_inner(
        &self,
        schema: &ProtocolSchema,
        dict: &MappedStrings,
        compressor: Option<&mut zstd::bulk::Compressor<'_>>,
    ) -> Result<Vec<u8>> {
        if self.state.entity_deletions.is_none()
            && self.state.entity_states.is_none()
            && self.state.player_states.is_none()
            && !self.state.force_send_reliably
        {
            let mut buf = [0u8; 32];
            let len = Self::encode_empty_delta_into(
                self.state.from_sequence,
                self.state.to_sequence,
                self.state.last_processed_input,
                schema,
                &mut buf,
            )?;
            return Ok(buf[..len].to_vec());
        }

        let id = schema.require_msg_id("MsgState")?;
        let raw = self.state.encode_direct(schema, dict);
        let uncomp_len = raw.len();

        let mut w = BitWriter::with_capacity_bytes(16 + uncomp_len.min(512));
        w.write_u8(id);
        w.write_varint32(uncomp_len as i32);

        if uncomp_len > MSG_STATE_COMPRESSION_THRESHOLD {
            let compressed = match compressor {
                Some(comp) => comp
                    .compress(&raw)
                    .context("MsgState Zstd compression failed")?,
                None => zstd::bulk::compress(&raw, 3)
                    .context("MsgState Zstd compression failed")?,
            };
            if compressed.len() < raw.len() {
                w.write_varint32(compressed.len() as i32);
                w.write_bytes(&compressed);
            } else {
                w.write_varint32(0);
                w.write_bytes(&raw);
            }
        } else {
            w.write_varint32(0);
            w.write_bytes(&raw);
        }

        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema, dict: &MappedStrings) -> Result<Self> {
        let id = schema.require_msg_id("MsgState")?;
        let mut r = expect_msg_id(buf, id, "MsgState")?;
        let uncomp_len = r.read_varint32()?;
        let comp_len = r.read_varint32()?;
        if uncomp_len < 0 || uncomp_len as usize > 32 * 1024 * 1024 {
            bail!("MsgState uncomp_len {uncomp_len} out of range");
        }
        if comp_len < 0 || comp_len as usize > 32 * 1024 * 1024 {
            bail!("MsgState comp_len {comp_len} out of range");
        }
        let raw = if comp_len > 0 {
            let compressed = r.read_bytes(comp_len as usize)?;
            let decompressed = zstd::bulk::decompress(&compressed, uncomp_len as usize)
                .context("MsgState Zstd decompression failed")?;
            if decompressed.len() != uncomp_len as usize {
                bail!(
                    "MsgState decompressed len {} != header {}",
                    decompressed.len(),
                    uncomp_len
                );
            }
            decompressed
        } else {
            r.read_bytes(uncomp_len as usize)?
        };
        let state = GameState::decode_direct(&raw, schema, dict)?;
        Ok(Self { state })
    }
}

/// `MsgStateAck` — client acknowledges reception of `GameState` tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MsgStateAck {
    pub tick: u32,
}

impl MsgStateAck {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgStateAck")?;
        let mut w = BitWriter::with_capacity_bytes(5);
        w.write_u8(id);
        w.write_u32(self.tick);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgStateAck")?;
        let mut r = expect_msg_id(buf, id, "MsgStateAck")?;
        Ok(Self { tick: r.read_u32()? })
    }
}

/// `MsgStateRequestFull` — client requests a full state resync.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MsgStateRequestFull {
    pub tick: u32,
    pub missing_entity: i32,
}

impl MsgStateRequestFull {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgStateRequestFull")?;
        let mut w = BitWriter::with_capacity_bytes(9);
        w.write_u8(id);
        w.write_u32(self.tick);
        w.write_i32(self.missing_entity);
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgStateRequestFull")?;
        let mut r = expect_msg_id(buf, id, "MsgStateRequestFull")?;
        let tick = r.read_u32()?;
        let missing_entity = r.read_i32()?;
        Ok(Self {
            tick,
            missing_entity,
        })
    }
}

/// `MsgStateLeavePvs` — notifies client of entities leaving PVS range.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MsgStateLeavePvs {
    pub tick: u32,
    pub entities: Vec<i32>,
    pub chunk_entities: Vec<i32>,
}

impl MsgStateLeavePvs {
    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgStateLeavePvs")?;
        let mut w = BitWriter::with_capacity_bytes(
            13 + (self.entities.len() + self.chunk_entities.len()) * 4,
        );
        w.write_u8(id);
        w.write_u32(self.tick);
        w.write_i32(self.entities.len() as i32);
        for &e in &self.entities {
            w.write_i32(e);
        }
        w.write_i32(self.chunk_entities.len() as i32);
        for &e in &self.chunk_entities {
            w.write_i32(e);
        }
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgStateLeavePvs")?;
        let mut r = expect_msg_id(buf, id, "MsgStateLeavePvs")?;
        let tick = r.read_u32()?;
        let len = r.read_i32()?;
        if !(0..=1_000_000).contains(&len) {
            bail!("MsgStateLeavePvs entities len {len} out of range");
        }
        let mut entities =
            Vec::with_capacity((len as usize).min(r.remaining_bits() / 32).min(1024));
        for _ in 0..len {
            entities.push(r.read_i32()?);
        }
        let chunk_len = r.read_i32()?;
        if !(0..=1_000_000).contains(&chunk_len) {
            bail!("MsgStateLeavePvs chunk_entities len {chunk_len} out of range");
        }
        let mut chunk_entities =
            Vec::with_capacity((chunk_len as usize).min(r.remaining_bits() / 32).min(1024));
        for _ in 0..chunk_len {
            chunk_entities.push(r.read_i32()?);
        }
        Ok(Self {
            tick,
            entities,
            chunk_entities,
        })
    }
}

// ============================================================================
// MsgEntity (EntitySystem Networked Events)
// ============================================================================

/// `Robust.Shared.GameObjects.EntityMessageType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum EntityMessageType {
    Error = 0,
    SystemMessage = 1,
}

impl EntityMessageType {
    pub fn from_u8(v: u8) -> Result<Self> {
        match v {
            0 => Ok(Self::Error),
            1 => Ok(Self::SystemMessage),
            _ => bail!("invalid EntityMessageType {v}"),
        }
    }
}

/// `MsgEntity` — transports polymorphic `NetSerializer`-encoded `EntityEventArgs`.
///
/// Wire layout:
/// `[msg_id][u8 type(1=SystemMessage)][u32_le source_tick][u32_le seq][varint32 len][payload]`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsgEntity {
    pub msg_type: EntityMessageType,
    pub source_tick: u32,
    pub sequence: u32,
    /// Polymorphic `NetSerializer` payload (starts with `varuint32(event_type_id)`).
    pub payload: Vec<u8>,
}

impl MsgEntity {
    pub fn system_message(source_tick: u32, sequence: u32, payload: Vec<u8>) -> Self {
        Self {
            msg_type: EntityMessageType::SystemMessage,
            source_tick,
            sequence,
            payload,
        }
    }

    pub fn encode(&self, schema: &ProtocolSchema) -> Result<Vec<u8>> {
        let id = schema.require_msg_id("MsgEntity")?;
        let mut w = BitWriter::with_capacity_bytes(16 + self.payload.len());
        w.write_u8(id);
        w.write_u8(self.msg_type as u8);
        w.write_u32(self.source_tick);
        w.write_u32(self.sequence);
        if self.msg_type == EntityMessageType::SystemMessage {
            w.write_varint32(self.payload.len() as i32);
            w.write_bytes(&self.payload);
        }
        Ok(w.into_bytes())
    }

    pub fn decode(buf: &[u8], schema: &ProtocolSchema) -> Result<Self> {
        let id = schema.require_msg_id("MsgEntity")?;
        let mut r = expect_msg_id(buf, id, "MsgEntity")?;
        let msg_type = EntityMessageType::from_u8(r.read_u8()?)?;
        let source_tick = r.read_u32()?;
        let sequence = r.read_u32()?;
        let payload = if msg_type == EntityMessageType::SystemMessage {
            let len = r.read_varint32()?;
            if len < 0 || len as usize > 16 * 1024 * 1024 {
                bail!("MsgEntity payload length {len} out of range");
            }
            r.read_bytes(len as usize)?
        } else {
            Vec::new()
        };
        Ok(Self {
            msg_type,
            source_tick,
            sequence,
            payload,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_raw_login_handshake_messages() {
        let login = MsgLoginStart {
            user_name: "SpaceEngineer".into(),
            can_auth: true,
            need_pub_key: false,
            encrypt: true,
        };
        let encoded = login.encode();
        assert_eq!(MsgLoginStart::decode(&encoded).unwrap(), login);

        let enc_req = MsgEncryptionRequest {
            verify_token: vec![0x11, 0x22, 0x33, 0x44],
            public_key: vec![0xAB; 32],
            want_hwid: false,
        };
        let req_bytes = enc_req.encode();
        assert_eq!(req_bytes[0], 0x00); // bit(0) + pad
        assert_eq!(MsgEncryptionRequest::decode(&req_bytes).unwrap(), enc_req);

        let uid = Uuid::parse_str("12345678-9abc-def0-1234-56789abcdef0").unwrap();
        let enc_resp = MsgEncryptionResponse {
            user_id: uid,
            sealed_data: vec![0x5A; 84],
            legacy_hwid: vec![0xCC; 32],
        };
        let resp_bytes = enc_resp.encode();
        assert_eq!(
            MsgEncryptionResponse::decode(&resp_bytes).unwrap(),
            enc_resp
        );

        let guest_ok = MsgLoginSuccess {
            is_guest_branch: true,
            user_name: "guest@Bob".into(),
            user_id: uid,
            patron_tier: None,
            login_type: LoginType::Guest,
        };
        let guest_bytes = guest_ok.encode();
        assert_eq!(guest_bytes[0], 0x01); // bit(1) + pad
        assert_eq!(
            MsgLoginSuccess::decode(&guest_bytes, true).unwrap(),
            guest_ok
        );

        let auth_ok = MsgLoginSuccess {
            is_guest_branch: false,
            user_name: "Alice".into(),
            user_id: uid,
            patron_tier: Some("tier1".into()),
            login_type: LoginType::LoggedIn,
        };
        let auth_bytes = auth_ok.encode();
        assert_eq!(
            MsgLoginSuccess::decode(&auth_bytes, false).unwrap(),
            auth_ok
        );
    }

    #[test]
    fn roundtrips_bootstrap_messages_string_table_mapstr_convars_playerlist() {
        let schema = ProtocolSchema::opendream_299_2_2();

        // MsgStringTableEntries: all 84 entries, id 0 = MsgStringTableEntries
        let st = MsgStringTableEntries::from_schema(schema);
        assert_eq!(st.entries.len(), 84);
        assert_eq!(st.entries[0], (0, "MsgStringTableEntries".to_string()));
        let st_bytes = st.encode();
        assert_eq!(st_bytes[0], 0);
        assert_eq!(MsgStringTableEntries::decode(&st_bytes).unwrap(), st);

        // MsgMapStr*
        let dict = MappedStrings::from_strings(["floor", "wall", "DMISprite"]);
        let srv_hs = MsgMapStrServerHandshake::from_dict(&dict);
        let srv_bytes = srv_hs.encode(schema).unwrap();
        assert_eq!(
            MsgMapStrServerHandshake::decode(&srv_bytes, schema).unwrap(),
            srv_hs
        );

        let cli_hs = MsgMapStrClientHandshake {
            needs_strings: true,
        };
        let cli_bytes = cli_hs.encode(schema).unwrap();
        assert_eq!(
            MsgMapStrClientHandshake::decode(&cli_bytes, schema).unwrap(),
            cli_hs
        );

        let str_pkg = MsgMapStrStrings::from_dict(&dict);
        let pkg_bytes = str_pkg.encode(schema).unwrap();
        assert_eq!(
            MsgMapStrStrings::decode(&pkg_bytes, schema).unwrap(),
            str_pkg
        );

        // Transfer & SyncTimeBase
        let ti = MsgTransferInit::disabled();
        assert_eq!(
            MsgTransferInit::decode(&ti.encode(schema).unwrap(), schema).unwrap(),
            ti
        );
        assert_eq!(
            MsgTransferAckInit::decode(&MsgTransferAckInit::encode(schema).unwrap(), schema)
                .unwrap(),
            MsgTransferAckInit
        );
        let tb = MsgSyncTimeBase {
            tick: 100,
            time_ticks_100ns: 50_000_000,
        };
        assert_eq!(
            MsgSyncTimeBase::decode(&tb.encode(schema).unwrap(), schema).unwrap(),
            tb
        );

        // MsgConVars with bit-packed Bools interleaved with Int/Float/String!
        let cvars = MsgConVars {
            tick: 42,
            vars: vec![
                ("net.tickrate".into(), CvarValue::Int(20)),
                ("net.interp".into(), CvarValue::Bool(true)),
                ("net.pvs".into(), CvarValue::Bool(false)),
                ("game.hostname".into(), CvarValue::String("DMRun".into())),
                ("net.rate".into(), CvarValue::Float(1.5)),
                ("net.max".into(), CvarValue::Long(999_999_999)),
                ("net.ratio".into(), CvarValue::Double(0.125)),
            ],
        };
        let cvar_bytes = cvars.encode(schema).unwrap();
        assert_eq!(MsgConVars::decode(&cvar_bytes, schema).unwrap(), cvars);

        // MsgPlayerList
        let uid = Uuid::parse_str("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee").unwrap();
        let plist = MsgPlayerList {
            players: vec![PlayerListEntry {
                user_id: uid,
                name: "Captain".into(),
                status: SessionStatus::InGame,
            }],
        };
        assert_eq!(
            MsgPlayerList::decode(&plist.encode(schema).unwrap(), schema).unwrap(),
            plist
        );
    }

    #[test]
    fn roundtrips_full_zstd_compressed_game_state_with_map_grid_eye_movable_and_session() {
        let schema = ProtocolSchema::opendream_299_2_2();
        let dict = MappedStrings::from_strings(["Map1", "Grid1", "PlayerEye", "Toolbox"]);
        let uid = Uuid::parse_str("01234567-89ab-cdef-0123-456789abcdef").unwrap();

        // Build a 16x16 chunk of tiles (256 tiles -> guarantees > 256B -> exercises Zstd path!)
        let mut tiles = vec![Tile::from_appearance_id(1); 256];
        tiles[3 * 16 + 5] = Tile::from_appearance_id(2);
        let chunk = ChunkDatum::from_tiles(DEFAULT_CHUNK_SIZE, tiles).unwrap();
        assert_eq!(chunk.cached_bounds, Some(Box2i::new(0, 0, 16, 16)));

        let comp = &schema.components;
        let state = GameState {
            entity_deletions: Some(vec![99]),
            entity_states: Some(vec![
                // Map entity (id=1)
                EntityState {
                    net_entity: 1,
                    entity_last_modified: 1,
                    net_components: Some(vec![comp.metadata, comp.transform, comp.map]),
                    component_changes: Some(vec![
                        ComponentChange::new(
                            1,
                            comp.metadata,
                            ComponentState::MetaData(MetaDataComponentState::named("Map1")),
                        ),
                        ComponentChange::new(
                            1,
                            comp.transform,
                            ComponentState::Transform(TransformComponentState {
                                anchored: false,
                                local_position: [0.0, 0.0],
                                no_local_rotation: false,
                                parent_id: 0,
                                rotation: 0.0,
                            }),
                        ),
                        ComponentChange::new(
                            1,
                            comp.map,
                            ComponentState::Map(MapComponentState::new(1)),
                        ),
                    ]),
                },
                // MapGrid entity (id=2, child of Map 1)
                EntityState {
                    net_entity: 2,
                    entity_last_modified: 1,
                    net_components: Some(vec![comp.metadata, comp.transform, comp.map_grid]),
                    component_changes: Some(vec![
                        ComponentChange::new(
                            1,
                            comp.metadata,
                            ComponentState::MetaData(MetaDataComponentState::named("Grid1")),
                        ),
                        ComponentChange::new(
                            1,
                            comp.transform,
                            ComponentState::Transform(TransformComponentState {
                                anchored: false,
                                local_position: [0.0, 0.0],
                                no_local_rotation: false,
                                parent_id: 1,
                                rotation: 0.0,
                            }),
                        ),
                        ComponentChange::new(
                            1,
                            comp.map_grid,
                            ComponentState::MapGrid(MapGridComponentState {
                                chunk_size: DEFAULT_CHUNK_SIZE,
                                full_grid_data: vec![((0, 0), chunk)],
                                last_tile_modified_tick: 1,
                            }),
                        ),
                    ]),
                },
                // Eye entity (id=3, child of Grid 2)
                EntityState {
                    net_entity: 3,
                    entity_last_modified: 1,
                    net_components: Some(vec![
                        comp.metadata,
                        comp.transform,
                        comp.eye,
                        comp.dmi_sprite,
                        comp.dream_mob_sight,
                    ]),
                    component_changes: Some(vec![
                        ComponentChange::new(
                            1,
                            comp.metadata,
                            ComponentState::MetaData(MetaDataComponentState::named("PlayerEye")),
                        ),
                        ComponentChange::new(
                            1,
                            comp.transform,
                            ComponentState::Transform(TransformComponentState {
                                anchored: false,
                                local_position: [8.5, 8.5],
                                no_local_rotation: true,
                                parent_id: 2,
                                rotation: 0.0,
                            }),
                        ),
                        ComponentChange::new(
                            1,
                            comp.eye,
                            ComponentState::Eye(EyeComponentState::opendream_default()),
                        ),
                        ComponentChange::new(
                            1,
                            comp.dmi_sprite,
                            ComponentState::DmiSprite(DmiSpriteComponentState::world_sprite(5)),
                        ),
                        ComponentChange::new(
                            1,
                            comp.dream_mob_sight,
                            ComponentState::DreamMobSight(DreamMobSightComponentState {
                                see_invisibility: 25,
                                sight: sight_flags::SEE_SELF,
                            }),
                        ),
                    ]),
                },
                // Movable atom entity (id=4) with TransformDelta
                EntityState {
                    net_entity: 4,
                    entity_last_modified: 2,
                    net_components: None,
                    component_changes: Some(vec![
                        ComponentChange::new(
                            2,
                            comp.transform,
                            ComponentState::TransformDelta(TransformComponentDeltaState {
                                local_position: Some([10.5, 11.5]),
                                rotation: None,
                                parent_id: None,
                                no_local_rotation: None,
                                anchored: None,
                            }),
                        ),
                        ComponentChange::new(
                            2,
                            comp.dmi_sprite,
                            ComponentState::DmiSprite(DmiSpriteComponentState::screen_sprite(
                                7,
                                ScreenLocation::new(1, 2, 4, -4),
                            )),
                        ),
                    ]),
                },
            ]),
            force_send_reliably: true,
            from_sequence: 0,
            last_processed_input: 12,
            player_states: Some(vec![SessionState {
                controlled_entity: Some(3),
                name: Some("Captain".into()),
                ping: 15,
                status: SessionStatus::InGame,
                user_id: uid,
            }]),
            to_sequence: 2,
        };

        let raw = state.encode_direct(schema, &dict);
        assert!(
            raw.len() > MSG_STATE_COMPRESSION_THRESHOLD,
            "expected large GameState (>256B) to test Zstd path, got {}B",
            raw.len()
        );

        let msg = MsgState::new(state.clone());
        let wire = msg.encode(schema, &dict).unwrap();
        // Verify Zstd compression actually kicked in (comp_len > 0)
        let mut hdr = BitReader::new(&wire);
        assert_eq!(hdr.read_u8().unwrap(), schema.msg_id("MsgState").unwrap());
        let uncomp_len = hdr.read_varint32().unwrap();
        let comp_len = hdr.read_varint32().unwrap();
        assert_eq!(uncomp_len as usize, raw.len());
        assert!(comp_len > 0 && comp_len < uncomp_len);

        let decoded = MsgState::decode(&wire, schema, &dict).unwrap();
        assert_eq!(decoded.state, state);

        // Also test uncompressed small MsgState + MsgStateAck + MsgStateRequestFull + MsgEntity
        let small = MsgState::new(GameState {
            from_sequence: 2,
            to_sequence: 3,
            ..Default::default()
        });
        let small_wire = small.encode(schema, &dict).unwrap();
        let mut shdr = BitReader::new(&small_wire);
        assert_eq!(shdr.read_u8().unwrap(), schema.msg_id("MsgState").unwrap());
        let _u = shdr.read_varint32().unwrap();
        assert_eq!(shdr.read_varint32().unwrap(), 0); // uncompressed!
        assert_eq!(MsgState::decode(&small_wire, schema, &dict).unwrap(), small);

        let ack = MsgStateAck { tick: 3 };
        assert_eq!(
            MsgStateAck::decode(&ack.encode(schema).unwrap(), schema).unwrap(),
            ack
        );
        let req_full = MsgStateRequestFull {
            tick: 3,
            missing_entity: 42,
        };
        assert_eq!(
            MsgStateRequestFull::decode(&req_full.encode(schema).unwrap(), schema).unwrap(),
            req_full
        );

        let ent_msg = MsgEntity::system_message(3, 7, vec![0x87, 0x02, 0x05]);
        assert_eq!(
            MsgEntity::decode(&ent_msg.encode(schema).unwrap(), schema).unwrap(),
            ent_msg
        );
    }

    #[test]
    fn roundtrips_eye_component_state_with_exact_netserializer_wire_layout() {
        let schema = ProtocolSchema::opendream_299_2_2();
        let dict = MappedStrings::new_empty();
        assert_eq!(schema.components.eye, 12);
        assert_eq!(schema.core.eye_state, 213);

        // 1. OpenDream default Eye state: exact wire bytes check
        // DrawFov=0, DrawLight=0, Offset=(0.0, 0.0), Target=null(0), VisibilityMask=1 (zigzag=2)
        let default_eye = EyeComponentState::opendream_default();
        let mut w = NetSerWriter::new(&dict);
        ComponentState::Eye(default_eye).write_polymorphic(&mut w, schema);
        let expected_default_wire: &[u8] = &[
            0xD5, 0x01, // TypeID 213 as LEB128
            0x00, // DrawFov = false
            0x00, // DrawLight = false
            0x00, 0x00, 0x00, 0x00, // Offset.X = 0.0f32
            0x00, 0x00, 0x00, 0x00, // Offset.Y = 0.0f32
            0x00, // Target = null
            0x02, // VisibilityMask = 1 (32-bit zigzag)
        ];
        assert_eq!(w.as_bytes(), expected_default_wire);

        let mut r = NetSerReader::new(w.as_bytes(), &dict);
        assert_eq!(
            ComponentState::read_polymorphic(&mut r, schema).unwrap(),
            Some(ComponentState::Eye(default_eye))
        );
        assert_eq!(r.remaining(), 0);

        // 2. Non-default Eye state with Target = Some(NetEntity(42)), offset, flags, visibility_mask
        let custom_eye = EyeComponentState {
            draw_fov: true,
            draw_light: true,
            offset: [1.5, -2.25],
            target: Some(42),
            visibility_mask: 0x07,
        };
        let change = ComponentChange::new(
            9,
            schema.components.eye,
            ComponentState::Eye(custom_eye),
        );
        let mut cw = NetSerWriter::new(&dict);
        change.write(&mut cw, schema);
        let mut cr = NetSerReader::new(cw.as_bytes(), &dict);
        assert_eq!(ComponentChange::read(&mut cr, schema).unwrap(), change);
        assert_eq!(cr.remaining(), 0);
    }

    #[test]
    fn roundtrips_dream_particles_component_state_with_all_9_generators_and_textures() {
        let schema = ProtocolSchema::opendream_299_2_2();
        let dict = MappedStrings::new_empty();
        assert_eq!(schema.components.dream_particles, 11);
        assert_eq!(schema.core.dream_particles_state, 297);
        assert_eq!(schema.core.particle_data, 280);
        assert_eq!(schema.core.immutable_appearance, 283);

        // 1. Verify exact wire layout of GeneratorNum:
        //    TypeID 326 ([0xC6, 0x02]), PrefersVector3=false (0), distribution=Uniform(1, zigzag=2),
        //    high=5.0f32 BEFORE low=2.0f32!
        let mut gw = NetSerWriter::new(&dict);
        GeneratorNum::write_field(
            Some(&GeneratorNum::new(2.0, 5.0, GeneratorDistribution::Uniform)),
            &mut gw,
            schema,
        );
        let mut expected_gen_wire = vec![0xC6, 0x02, 0x00, 0x02];
        expected_gen_wire.extend_from_slice(&5.0f32.to_le_bytes());
        expected_gen_wire.extend_from_slice(&2.0f32.to_le_bytes());
        assert_eq!(
            gw.as_bytes(),
            expected_gen_wire.as_slice(),
            "GeneratorNum wire layout must encode <high>P before <low>P"
        );

        // 2. Roundtrip all 9 concrete IGeneratorVector variants & all 5 GeneratorDistribution values.
        let all_vector_gens = [
            ParticleVectorGenerator::Num(GeneratorNum::new(
                1.0,
                3.0,
                GeneratorDistribution::Constant,
            )),
            ParticleVectorGenerator::Vector2 {
                low: [-1.0, -2.0],
                high: [3.0, 4.0],
                distribution: GeneratorDistribution::Uniform,
                prefers_vector3: false,
            },
            ParticleVectorGenerator::Vector3 {
                low: [-1.0, -2.0, -3.0],
                high: [4.0, 5.0, 6.0],
                distribution: GeneratorDistribution::Normal,
                prefers_vector3: true,
            },
            ParticleVectorGenerator::Box2 {
                low: [-8.0, -4.0],
                high: [8.0, 4.0],
                distribution: GeneratorDistribution::Linear,
                prefers_vector3: false,
            },
            ParticleVectorGenerator::Box3 {
                low: [-8.0, -4.0, -2.0],
                high: [8.0, 4.0, 2.0],
                distribution: GeneratorDistribution::Square,
                prefers_vector3: true,
            },
            ParticleVectorGenerator::Square {
                low: [-5.0, -5.0],
                high: [5.0, 5.0],
                distribution: GeneratorDistribution::Uniform,
                prefers_vector3: false,
            },
            ParticleVectorGenerator::Cube {
                low: [-3.0, -3.0, -3.0],
                high: [3.0, 3.0, 3.0],
                distribution: GeneratorDistribution::Normal,
                prefers_vector3: true,
            },
            ParticleVectorGenerator::Circle {
                low: 2.0,
                high: 16.0,
                distribution: GeneratorDistribution::Linear,
                prefers_vector3: false,
            },
            ParticleVectorGenerator::Sphere {
                low: 1.0,
                high: 12.0,
                distribution: GeneratorDistribution::Square,
                prefers_vector3: true,
            },
        ];

        for gen in all_vector_gens {
            let mut w = NetSerWriter::new(&dict);
            ParticleVectorGenerator::write_field(Some(&gen), &mut w, schema);
            let mut r = NetSerReader::new(w.as_bytes(), &dict);
            let decoded = ParticleVectorGenerator::read_field(&mut r, schema).unwrap();
            assert_eq!(decoded, Some(gen));
            assert_eq!(r.remaining(), 0);
        }

        // 3. Full ParticleData with textures, gradient, non-identity Matrix3x2, and mixed generators
        let rich = ParticleData {
            width: 128,
            height: 96,
            count: 250,
            spawning: 6.5,
            bound1: [-500.0, -500.0, -100.0],
            bound2: [500.0, 500.0, 100.0],
            gravity: [0.0, -9.8, 0.0],
            gradient: vec![[1.0, 0.5, 0.0, 1.0], [0.2, 0.2, 0.2, 0.0]],
            transform: [1.5, 0.25, -0.25, 1.5, 4.0, -2.0],
            texture_list: vec![11, 42, 99],
            lifespan: Some(GeneratorNum::new(10.0, 30.0, GeneratorDistribution::Normal)),
            fade_in: Some(GeneratorNum::constant(2.0)),
            fade_out: Some(GeneratorNum::new(3.0, 6.0, GeneratorDistribution::Linear)),
            spawn_position: Some(ParticleVectorGenerator::Circle {
                low: 0.0,
                high: 16.0,
                distribution: GeneratorDistribution::Uniform,
                prefers_vector3: false,
            }),
            spawn_velocity: Some(ParticleVectorGenerator::Vector3 {
                low: [-2.0, 1.0, 0.0],
                high: [2.0, 5.0, 1.0],
                distribution: GeneratorDistribution::Square,
                prefers_vector3: true,
            }),
            friction: Some(ParticleVectorGenerator::constant_num(0.15)),
            scale: Some(ParticleVectorGenerator::Vector2 {
                low: [0.5, 0.5],
                high: [1.5, 2.0],
                distribution: GeneratorDistribution::Uniform,
                prefers_vector3: false,
            }),
            rotation: Some(GeneratorNum::new(0.0, 360.0, GeneratorDistribution::Uniform)),
            growth: Some(ParticleVectorGenerator::Box2 {
                low: [-0.1, -0.1],
                high: [0.2, 0.2],
                distribution: GeneratorDistribution::Constant,
                prefers_vector3: false,
            }),
            spin: Some(GeneratorNum::new(-5.0, 5.0, GeneratorDistribution::Normal)),
            drift: Some(ParticleVectorGenerator::Sphere {
                low: 0.0,
                high: 1.5,
                distribution: GeneratorDistribution::Linear,
                prefers_vector3: true,
            }),
        };

        let state = DreamParticlesComponentState::new(rich.clone());
        let mut w = NetSerWriter::new(&dict);
        ComponentState::DreamParticles(state.clone()).write_polymorphic(&mut w, schema);
        let mut r = NetSerReader::new(w.as_bytes(), &dict);
        assert_eq!(
            ComponentState::read_polymorphic(&mut r, schema).unwrap(),
            Some(ComponentState::DreamParticles(state.clone()))
        );
        assert_eq!(r.remaining(), 0);

        // 4. Null ParticleData inside DreamParticlesComponent_AutoState
        let null_state = DreamParticlesComponentState { data: None };
        let mut nw = NetSerWriter::new(&dict);
        ComponentState::DreamParticles(null_state.clone()).write_polymorphic(&mut nw, schema);
        assert_eq!(nw.as_bytes(), &[0xA9, 0x02, 0x00]); // TypeID 297 + null(0)
        let mut nr = NetSerReader::new(nw.as_bytes(), &dict);
        assert_eq!(
            ComponentState::read_polymorphic(&mut nr, schema).unwrap(),
            Some(ComponentState::DreamParticles(null_state))
        );

        // 5. Full Zstd-compressed MsgState roundtrip carrying DreamParticlesComponent
        let msg = MsgState::new(GameState {
            from_sequence: 4,
            to_sequence: 5,
            last_processed_input: 1,
            force_send_reliably: false,
            entity_states: Some(vec![EntityState {
                net_entity: 10_005,
                entity_last_modified: 5,
                component_changes: Some(vec![ComponentChange::new(
                    5,
                    schema.components.dream_particles,
                    ComponentState::DreamParticles(state),
                )]),
                net_components: Some(vec![
                    schema.components.metadata,
                    schema.components.transform,
                    schema.components.dmi_sprite,
                    schema.components.dream_particles,
                ]),
            }]),
            player_states: None,
            entity_deletions: None,
        });
        let wire = msg.encode(schema, &dict).unwrap();
        let decoded = MsgState::decode(&wire, schema, &dict).unwrap();
        assert_eq!(decoded, msg);
    }

    #[test]
    fn empty_delta_fast_path_matches_full_game_state_encoder_bit_for_bit() {
        let schema = ProtocolSchema::opendream_299_2_2();
        let dict = MappedStrings::new_empty();
        let msg_id = schema.msg_id("MsgState").unwrap();

        for (from_seq, to_seq, last_input) in [
            (0u32, 1u32, 0u32),
            (1, 2, 0),
            (127, 128, 63),
            (16_384, 16_385, 1_000),
            (u32::MAX - 1, u32::MAX, u32::MAX),
        ] {
            let mut stack_buf = [0u8; 32];
            let fast_len = MsgState::encode_empty_delta_into(
                from_seq,
                to_seq,
                last_input,
                schema,
                &mut stack_buf,
            )
            .unwrap();
            let fast_bytes = &stack_buf[..fast_len];

            // Build reference bytes via full NetSerWriter + BitWriter path
            let gs = GameState {
                from_sequence: from_seq,
                to_sequence: to_seq,
                last_processed_input: last_input,
                force_send_reliably: false,
                entity_states: None,
                player_states: None,
                entity_deletions: None,
            };
            let mut nw = NetSerWriter::new(&dict);
            gs.write_direct(&mut nw, schema);
            let raw = nw.into_bytes();
            let mut bw = BitWriter::with_capacity_bytes(raw.len() + 12);
            bw.write_u8(msg_id);
            bw.write_varint32(raw.len() as i32);
            bw.write_varint32(0); // uncompressed
            bw.write_bytes(&raw);
            let reference_bytes = bw.into_bytes();

            assert_eq!(
                fast_bytes,
                reference_bytes.as_slice(),
                "mismatch for ({from_seq}, {to_seq}, {last_input})"
            );

            // Also verify MsgState::encode takes the same fast path and decodes identically
            let msg = MsgState::new(gs);
            assert_eq!(msg.encode(schema, &dict).unwrap(), fast_bytes);
            assert_eq!(MsgState::decode(fast_bytes, schema, &dict).unwrap(), msg);
        }
    }

    #[test]
    fn screen_location_read_body_rejects_deep_recursion_dos() {
        let schema = ProtocolSchema::opendream_299_2_2();
        let dict = MappedStrings::new_empty();

        // Depth 1 (root -> range) is valid (e.g. "WEST,SOUTH to EAST,NORTH")
        let valid = ScreenLocation {
            range: Some(Box::new(ScreenLocation::new(15, 15, 0, 0))),
            ..ScreenLocation::new(1, 1, 0, 0)
        };
        let mut w_ok = NetSerWriter::new(&dict);
        valid.write_body(&mut w_ok, schema);
        let mut r_ok = NetSerReader::new(w_ok.as_bytes(), &dict);
        assert_eq!(ScreenLocation::read_body(&mut r_ok, schema).unwrap(), valid);

        // Depth 2 (root -> range -> range) MUST be rejected to prevent remote stack-overflow DoS!
        let deep = ScreenLocation {
            range: Some(Box::new(ScreenLocation {
                range: Some(Box::new(ScreenLocation::new(3, 3, 0, 0))),
                ..ScreenLocation::new(2, 2, 0, 0)
            })),
            ..ScreenLocation::new(1, 1, 0, 0)
        };
        let mut w_bad = NetSerWriter::new(&dict);
        deep.write_body(&mut w_bad, schema);
        let mut r_bad = NetSerReader::new(w_bad.as_bytes(), &dict);
        let err = ScreenLocation::read_body(&mut r_bad, schema)
            .expect_err("ScreenLocation nesting depth >= 2 must fail");
        assert!(err.to_string().contains("depth"));
    }

    #[test]
    fn msg_state_encode_with_compressor_reuses_context_and_falls_back_when_incompressible() {
        let schema = ProtocolSchema::opendream_299_2_2();
        let dict = MappedStrings::new_empty();
        let mut compressor = zstd::bulk::Compressor::new(3).unwrap();

        // Pseudo-random incompressible entity deletion IDs (> 256 bytes raw)
        let mut deletions = Vec::with_capacity(120);
        let mut x: u32 = 0x9E37_79B9;
        for _ in 0..120 {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            deletions.push(x as i32);
        }
        let state = GameState {
            entity_deletions: Some(deletions),
            from_sequence: 1,
            to_sequence: 2,
            ..Default::default()
        };
        let raw = state.encode_direct(schema, &dict);
        assert!(raw.len() > MSG_STATE_COMPRESSION_THRESHOLD);

        let msg = MsgState::new(state.clone());
        let wire = msg
            .encode_with_compressor(schema, &dict, &mut compressor)
            .unwrap();
        let mut r = BitReader::new(&wire);
        assert_eq!(r.read_u8().unwrap(), schema.msg_id("MsgState").unwrap());
        let uncomp = r.read_varint32().unwrap();
        let comp = r.read_varint32().unwrap();
        assert_eq!(uncomp as usize, raw.len());
        // Incompressible data should fall back to uncompressed (comp_len == 0)
        assert_eq!(comp, 0);
        assert_eq!(MsgState::decode(&wire, schema, &dict).unwrap(), msg);
    }

    #[test]
    fn msg_state_encode_with_compressor_into_matches_encode_across_all_modes() {
        let schema = ProtocolSchema::opendream_299_2_2();
        let dict = MappedStrings::new_empty();
        let mut comp_a = zstd::bulk::Compressor::new(0).unwrap();
        let mut comp_b = zstd::bulk::Compressor::new(0).unwrap();

        let mut raw_scratch = Vec::new();
        let mut comp_scratch = Vec::new();
        let mut wire_out = Vec::new();

        // 1. Empty heartbeat delta
        let empty = MsgState::new(GameState {
            from_sequence: 10,
            to_sequence: 11,
            last_processed_input: 4,
            ..Default::default()
        });

        // 2. Small uncompressed delta (< 256B)
        let small = MsgState::new(GameState {
            from_sequence: 11,
            to_sequence: 12,
            entity_deletions: Some(vec![100, 101, 102]),
            ..Default::default()
        });

        // 3. Large highly compressible state (> 256B, Zstd compressed)
        let compressible = MsgState::new(GameState {
            from_sequence: 12,
            to_sequence: 13,
            entity_deletions: Some((1..=400).collect()),
            ..Default::default()
        });

        // 4. Large incompressible state (> 256B, falls back to comp_len == 0)
        let mut x: u32 = 0x1234_5678;
        let rand_dels: Vec<i32> = (0..120)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as i32
            })
            .collect();
        let incompressible = MsgState::new(GameState {
            from_sequence: 13,
            to_sequence: 14,
            entity_deletions: Some(rand_dels),
            ..Default::default()
        });

        // Re-run all 4 cases twice with the same scratch buffers to ensure clean resets & capacity reuse
        for _round in 0..2 {
            for msg in [&empty, &small, &compressible, &incompressible] {
                let expected = msg
                    .encode_with_compressor(schema, &dict, &mut comp_a)
                    .unwrap();
                msg.encode_with_compressor_into(
                    schema,
                    &dict,
                    &mut comp_b,
                    &mut raw_scratch,
                    &mut comp_scratch,
                    &mut wire_out,
                )
                .unwrap();
                assert_eq!(wire_out, expected);
                assert_eq!(MsgState::decode(&wire_out, schema, &dict).unwrap(), *msg);
            }
        }
    }
}
