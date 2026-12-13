//! BYOND 516 TCP framing codec, `0x0083` Topic status prober, and native session
//! handshake state machine matching `crates/dmrun-protocol/src/byond.rs` and `byond_client.rs`.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

/// BYOND plaintext `world.Topic` packet signature (`0x0083`).
pub const TOPIC_SIGNATURE: [u8; 2] = [0x00, 0x83];
/// BYOND encrypted world-to-world handshake signature (`0x0015`).
pub const WORLD_HANDSHAKE_SIGNATURE: [u8; 2] = [0x00, 0x15];
const TOPIC_REQUEST_PREFIX: [u8; 5] = [0; 5];

/// Extended-length framing marker (`[0x00a0][0x0006][kind u16 BE][len u32 BE]`).
pub const KIND_EXTENDED: u16 = 0x00a0;
/// Native client/server handshake packet kind.
pub const KIND_HANDSHAKE: u16 = 0x0001;
/// Native client command packet (move / verb).
pub const KIND_CLIENT_CMD: u16 = 0x0002;
/// Native client credential / guest authentication packet.
pub const KIND_AUTH: u16 = 0x001a;
/// Native client Topic invocation packet.
pub const KIND_CLIENT_TOPIC: u16 = 0x0081;
/// Plaintext server-to-server / status Topic probe kind.
pub const KIND_TOPIC: u16 = 0x0083;
/// Native client disconnect packet.
pub const KIND_QUIT: u16 = 0x0000;

/// Stock DreamSeeker 516.1689 protocol constants.
pub const PROTOCOL_VERSION: u32 = 516;
pub const CLIENT_MINOR: u32 = 276;
pub const CLIENT_BUILD: u16 = 1689;
pub const HANDSHAKE_TAIL: u16 = 0x4100;

/// Maximum permitted BYOND frame body size (16 MiB).
pub const MAX_FRAME_BODY: usize = 16 << 20;
const MAX_EXT_FRAME: usize = 0x00ff_ffff;
const MAX_PLAIN_TOPIC_BODY: usize = u16::MAX as usize;

fn invalid(msg: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

// ── RUNSUB Stream Cipher (BYOND 516) ─────────────────────────────────────────

/// RUNSUB-encrypt a plaintext BYOND 516 packet body and append its running checksum byte.
/// Uses unsigned logical shift on `key` matching stock BYOND 516 wire captures.
pub fn runsub_encrypt(data: &[u8], key: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 1);
    out.extend_from_slice(data);
    let mut checksum = 0u8;
    for i in 0..data.len() {
        let round = checksum.wrapping_add((key >> (checksum % 32)) as u8);
        checksum = checksum.wrapping_add(data[i]);
        out[i] = out[i].wrapping_add(round);
    }
    out.push(checksum);
    out
}

/// RUNSUB-decrypt a BYOND 516 packet body, verify its trailing checksum, and return plaintext.
pub fn runsub_decrypt(data: &[u8], key: u32) -> io::Result<Vec<u8>> {
    if data.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = data.to_vec();
    let mut checksum = 0u8;
    for i in 0..data.len() - 1 {
        let round = checksum.wrapping_add((key >> (checksum % 32)) as u8);
        out[i] = out[i].wrapping_sub(round);
        checksum = checksum.wrapping_add(out[i]);
    }
    if checksum != data[data.len() - 1] {
        return Err(invalid("BYOND 516 RUNSUB checksum mismatch"));
    }
    out.truncate(data.len() - 1);
    Ok(out)
}

// ── 0x0083 Plaintext Topic Query & Live Status Probe ─────────────────────────

/// Decoded return value of a BYOND `0x0083` `world.Topic` request.
#[derive(Debug, Clone, PartialEq)]
pub enum ByondTopicResult {
    Null,
    Number(f32),
    Text(Vec<u8>),
}

impl ByondTopicResult {
    pub fn as_lossy_string(&self) -> String {
        match self {
            Self::Null => String::new(),
            Self::Number(n) => format!("{n}"),
            Self::Text(bytes) => String::from_utf8_lossy(bytes).into_owned(),
        }
    }

    /// Parse standard SS13 `?status` URL-encoded query output (`key=val&key2=val2`)
    /// into a map of lowercased keys.
    pub fn parse_status_kv(&self) -> HashMap<String, String> {
        let mut map = HashMap::new();
        let text = self.as_lossy_string();
        for pair in text.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (raw_k, raw_v) = pair.split_once('=').unwrap_or((pair, ""));
            let k = percent_decode(raw_k).trim().to_ascii_lowercase();
            let v = percent_decode(raw_v).trim().to_string();
            if !k.is_empty() {
                map.insert(k, v);
            }
        }
        map
    }
}

/// Encode a canonical BYOND 516 `0x0083` Topic probe request.
/// Matches `crates/dmrun-protocol/src/byond.rs::encode_request` byte-for-byte.
pub fn encode_topic_request(query: &str) -> io::Result<Vec<u8>> {
    let normalized = if query.starts_with('?') {
        query.to_string()
    } else {
        format!("?{query}")
    };
    let q_bytes = normalized.as_bytes();
    let body_len = TOPIC_REQUEST_PREFIX.len() + q_bytes.len() + 1;
    if body_len > MAX_PLAIN_TOPIC_BODY || q_bytes.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid BYOND Topic query length or embedded NUL",
        ));
    }
    let mut frame = Vec::with_capacity(4 + body_len);
    frame.extend_from_slice(&TOPIC_SIGNATURE);
    frame.extend_from_slice(&(body_len as u16).to_be_bytes());
    frame.extend_from_slice(&TOPIC_REQUEST_PREFIX);
    frame.extend_from_slice(q_bytes);
    frame.push(0);
    Ok(frame)
}

/// Encode a BYOND `0x0083` Topic response frame (useful for loopback tests and bridges).
pub fn encode_topic_response(result: &ByondTopicResult) -> io::Result<Vec<u8>> {
    let (tag, payload): (u8, &[u8]) = match result {
        ByondTopicResult::Null => (0x00, &[]),
        ByondTopicResult::Number(n) => (0x2a, &n.to_le_bytes()),
        ByondTopicResult::Text(text) => (0x06, text),
    };
    let trailing = usize::from(tag == 0x06);
    let body_len = 1 + payload.len() + trailing;
    if body_len > MAX_PLAIN_TOPIC_BODY || (tag == 0x06 && payload.contains(&0)) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid BYOND Topic response payload",
        ));
    }
    let mut frame = Vec::with_capacity(4 + body_len);
    frame.extend_from_slice(&TOPIC_SIGNATURE);
    frame.extend_from_slice(&(body_len as u16).to_be_bytes());
    frame.push(tag);
    frame.extend_from_slice(payload);
    if tag == 0x06 {
        frame.push(0);
    }
    Ok(frame)
}

/// Decode the body bytes (after the 4-byte `00 83 len` header) of a BYOND `0x0083` response.
pub fn decode_topic_response(body: &[u8]) -> io::Result<ByondTopicResult> {
    let Some((&tag, payload)) = body.split_first() else {
        return Err(invalid("empty BYOND Topic response"));
    };
    match tag {
        0x00 if payload.is_empty() => Ok(ByondTopicResult::Null),
        0x2a if payload.len() == 4 => Ok(ByondTopicResult::Number(f32::from_le_bytes([
            payload[0], payload[1], payload[2], payload[3],
        ]))),
        0x06 if payload.last() == Some(&0) && !payload[..payload.len() - 1].contains(&0) => {
            Ok(ByondTopicResult::Text(payload[..payload.len() - 1].to_vec()))
        }
        _ => Err(invalid("unsupported BYOND Topic response type or length")),
    }
}

/// Read one `0x0083` framed Topic body from a stream.
pub fn read_topic_frame(reader: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut header = [0u8; 4];
    reader.read_exact(&mut header)?;
    if header[..2] != TOPIC_SIGNATURE {
        return Err(invalid("not a BYOND 0x0083 Topic frame"));
    }
    let len = u16::from_be_bytes([header[2], header[3]]) as usize;
    if len == 0 {
        return Err(invalid("empty BYOND 0x0083 Topic frame"));
    }
    read_exact_bounded(reader, len)
}

/// Parsed live server probe returned by `probe_byond_status`.
#[derive(Debug, Clone)]
pub struct ByondStatusProbe {
    pub host: String,
    pub port: u16,
    pub rtt_ms: f32,
    pub version: Option<String>,
    pub mode: Option<String>,
    pub players: Option<u32>,
    pub admins: Option<u32>,
    pub round_duration: Option<String>,
    pub raw_kv: HashMap<String, String>,
    pub raw_text: String,
}

/// Perform a live TCP `0x0083` `?status` probe against a `byond://host:port` server.
pub fn probe_byond_status(
    host: &str,
    port: u16,
    timeout: Duration,
) -> Result<ByondStatusProbe, String> {
    let target = format!("{host}:{port}");
    let start = Instant::now();
    let reply = send_topic_query(&target, "?status", timeout)
        .or_else(|_| send_topic_query(&target, "?ping", timeout))
        .map_err(|e| format!("BYOND 516 probe failed for {target}: {e}"))?;
    let rtt_ms = start.elapsed().as_secs_f32() * 1000.0;

    let raw_kv = reply.parse_status_kv();
    let raw_text = reply.as_lossy_string();
    let players = raw_kv
        .get("players")
        .and_then(|s| s.parse::<u32>().ok())
        .or_else(|| match reply {
            ByondTopicResult::Number(n) if n >= 0.0 => Some(n.round() as u32),
            _ => None,
        });
    let admins = raw_kv.get("admins").and_then(|s| s.parse::<u32>().ok());
    let version = raw_kv
        .get("version")
        .or_else(|| raw_kv.get("host"))
        .cloned();
    let mode = raw_kv.get("mode").cloned();
    let round_duration = raw_kv
        .get("round_duration")
        .or_else(|| raw_kv.get("roundtime"))
        .cloned();

    Ok(ByondStatusProbe {
        host: host.to_string(),
        port,
        rtt_ms,
        version,
        mode,
        players,
        admins,
        round_duration,
        raw_kv,
        raw_text,
    })
}

/// Send one plaintext `0x0083` query over TCP and decode its response.
pub fn send_topic_query(
    server: &str,
    query: &str,
    timeout: Duration,
) -> io::Result<ByondTopicResult> {
    let frame = encode_topic_request(query)?;
    let mut stream = connect_tcp(server, timeout)?;
    stream.write_all(&frame)?;
    stream.flush()?;
    let body = read_topic_frame(&mut stream)?;
    decode_topic_response(&body)
}

fn connect_tcp(server: &str, timeout: Duration) -> io::Result<TcpStream> {
    let addrs: Vec<SocketAddr> = server.to_socket_addrs()?.collect();
    let mut last_err = None;
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, timeout) {
            Ok(stream) => {
                stream.set_nodelay(true)?;
                stream.set_read_timeout(Some(timeout))?;
                stream.set_write_timeout(Some(timeout))?;
                return Ok(stream);
            }
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| {
        io::Error::new(io::ErrorKind::NotFound, "BYOND server address did not resolve")
    }))
}

// ── Native BYOND 516 Session Framing & Handshake State Machine ───────────────

/// One decoded BYOND 516 native session frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ByondFrame {
    pub kind: u16,
    pub body: Vec<u8>,
}

/// Stock 22-byte BYOND 516.1689 type-1 version handshake payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByondHandshakeRequest {
    pub version: u32,
    pub minor: u32,
    pub seed: u32,
    pub build: u16,
    pub first_sequence: u16,
    pub capabilities_tail: u16,
}

impl ByondHandshakeRequest {
    pub fn stock(seed: u32, first_sequence: u16) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            minor: CLIENT_MINOR,
            seed,
            build: CLIENT_BUILD,
            first_sequence: if first_sequence == 0 { 1 } else { first_sequence },
            capabilities_tail: HANDSHAKE_TAIL,
        }
    }

    /// Base RUNSUB key used to decrypt the server's type-1 handshake reply.
    pub fn base_key(&self) -> u32 {
        self.seed
            .wrapping_add(self.minor.wrapping_shl(16))
            .wrapping_add(self.version)
    }

    /// Encode the 22-byte extended DreamSeeker 516 version body.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(22);
        out.extend_from_slice(&self.version.to_le_bytes());
        out.extend_from_slice(&self.minor.to_le_bytes());
        out.extend_from_slice(&self.seed.to_le_bytes());
        let build_seq = (u32::from(self.build) << 16) | u32::from(self.first_sequence);
        out.extend_from_slice(&build_seq.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&self.capabilities_tail.to_le_bytes());
        debug_assert_eq!(out.len(), 22);
        out
    }
}

/// Decrypted server type-1 handshake reply (`[version u32][build u32][flags; 3][nonce...]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ByondHandshakeReply {
    pub version: u32,
    pub build: u32,
    pub flags: [u8; 3],
    pub nonce: Vec<u8>,
}

impl ByondHandshakeReply {
    pub fn parse(plain: &[u8]) -> io::Result<Self> {
        if plain.len() < 11 {
            return Err(invalid("BYOND 516 handshake reply shorter than 11 bytes"));
        }
        let version = u32::from_le_bytes([plain[0], plain[1], plain[2], plain[3]]);
        let build = u32::from_le_bytes([plain[4], plain[5], plain[6], plain[7]]);
        let flags = [plain[8], plain[9], plain[10]];
        Ok(Self {
            version,
            build,
            flags,
            nonce: plain[11..].to_vec(),
        })
    }
}

/// Fold the server's handshake nonce into the base key to obtain `K_login`.
/// Matches `crates/dmrun-protocol/src/byond_client.rs::login_key`.
pub fn derive_login_key(base_key: u32, nonce: &[u8]) -> Option<u32> {
    let words = nonce.len() / 4;
    let mut i = 0usize;
    while i < words {
        let off = i * 4;
        let word = u32::from_le_bytes([nonce[off], nonce[off + 1], nonce[off + 2], nonce[off + 3]]);
        if ((word.wrapping_add(0x71bd_632f) >> 1) & 0x0200_4000) == 0 {
            break;
        }
        i += 1;
    }
    let fold_idx = i + 1;
    if fold_idx >= words {
        return None;
    }
    let off = fold_idx * 4;
    let fold = u32::from_le_bytes([nonce[off], nonce[off + 1], nonce[off + 2], nonce[off + 3]]);
    Some(base_key.wrapping_add(fold))
}

/// Advance the BYOND 516 client-to-server frame sequence number:
/// `(seq * 0x43d4) % 0xfff1` (with 0 mapped to 1).
pub fn next_sequence(sequence: u16) -> u16 {
    let next = (u32::from(sequence) * 0x43d4) % 0xfff1;
    if next == 0 { 1 } else { next as u16 }
}

/// Encode an unsequenced BYOND 516 frame (used for server frames and the client type-1 handshake).
pub fn encode_unsequenced_frame(kind: u16, payload: &[u8]) -> io::Result<Vec<u8>> {
    encode_wire_frame(None, kind, payload)
}

/// Encode a sequenced, optionally RUNSUB-encrypted BYOND 516 client-to-server frame.
pub fn encode_client_frame(
    sequence: u16,
    kind: u16,
    body: &[u8],
    key: Option<u32>,
) -> io::Result<Vec<u8>> {
    if body.len() > MAX_FRAME_BODY {
        return Err(invalid("BYOND 516 client frame body exceeds 16 MiB cap"));
    }
    let encrypted;
    let payload = if let Some(k) = key {
        encrypted = runsub_encrypt(body, k);
        encrypted.as_slice()
    } else {
        body
    };
    encode_wire_frame(Some(sequence), kind, payload)
}

fn encode_wire_frame(sequence: Option<u16>, kind: u16, payload: &[u8]) -> io::Result<Vec<u8>> {
    if payload.len() > MAX_EXT_FRAME {
        return Err(invalid("BYOND 516 frame exceeds extended length limit"));
    }
    let mut out = Vec::with_capacity(12 + payload.len());
    if let Some(seq) = sequence {
        out.extend_from_slice(&seq.to_be_bytes());
    }
    if payload.len() > u16::MAX as usize {
        out.extend_from_slice(&KIND_EXTENDED.to_be_bytes());
        out.extend_from_slice(&6u16.to_be_bytes());
        out.extend_from_slice(&kind.to_be_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    } else {
        out.extend_from_slice(&kind.to_be_bytes());
        out.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    }
    out.extend_from_slice(payload);
    Ok(out)
}

/// Read a BYOND 516 header supporting both compact 4-byte and extended `0x00a0` headers.
pub fn read_frame_header(reader: &mut impl Read) -> io::Result<(u16, usize)> {
    let mut hdr = [0u8; 4];
    reader.read_exact(&mut hdr)?;
    let kind = u16::from_be_bytes([hdr[0], hdr[1]]);
    let len = usize::from(u16::from_be_bytes([hdr[2], hdr[3]]));
    if kind != KIND_EXTENDED {
        return Ok((kind, len));
    }
    if len != 6 {
        return Err(invalid("invalid BYOND 516 extended frame header length"));
    }
    let mut ext = [0u8; 6];
    reader.read_exact(&mut ext)?;
    let real_kind = u16::from_be_bytes([ext[0], ext[1]]);
    let real_len = u32::from_be_bytes([ext[2], ext[3], ext[4], ext[5]]) as usize;
    Ok((real_kind, real_len))
}

/// Read and optionally RUNSUB-decrypt one server-to-client BYOND 516 frame.
pub fn read_server_frame(reader: &mut impl Read, key: Option<u32>) -> io::Result<ByondFrame> {
    let (kind, len) = read_frame_header(reader)?;
    if len > MAX_FRAME_BODY {
        return Err(invalid("BYOND 516 server frame exceeds 16 MiB cap"));
    }
    let mut body = read_exact_bounded(reader, len)?;
    if let Some(k) = key {
        if !body.is_empty() {
            body = runsub_decrypt(&body, k)?;
        }
    }
    Ok(ByondFrame { kind, body })
}

/// Decode a sequenced client-to-server BYOND 516 frame (useful for loopback/scaffold testing).
pub fn decode_client_frame(
    mut reader: impl Read,
    key: Option<u32>,
) -> io::Result<(u16, ByondFrame)> {
    let mut seq_buf = [0u8; 2];
    reader.read_exact(&mut seq_buf)?;
    let seq = u16::from_be_bytes(seq_buf);
    let frame = read_server_frame(&mut reader, key)?;
    Ok((seq, frame))
}

fn read_exact_bounded(reader: &mut impl Read, len: usize) -> io::Result<Vec<u8>> {
    let mut body = Vec::new();
    reader.take(len as u64).read_to_end(&mut body)?;
    if body.len() != len {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(body)
}

/// Explicit handshake & session lifecycle state for a direct BYOND 516 connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ByondSessionState {
    Idle,
    AwaitingVersionReply {
        base_key: u32,
        first_sequence: u16,
    },
    ReadyForAuth {
        login_key: u32,
        next_sequence: u16,
        server_version: u32,
        server_build: u32,
    },
    Active {
        login_key: u32,
        next_sequence: u16,
        server_version: u32,
        server_build: u32,
    },
    Failed(String),
}

/// Stateful BYOND 516 native direct-connect protocol state machine.
///
/// Manages version handshake negotiation (`0x0001`), RUNSUB session key derivation,
/// sequence progression (`(seq * 0x43d4) % 0xfff1`), and packet building for guest auth
/// (`0x001a`), client commands (`0x0002`), client topics (`0x0081`), and quit (`0x0000`).
#[derive(Debug, Clone)]
pub struct ByondNativeSession {
    pub host: String,
    pub port: u16,
    state: ByondSessionState,
}

impl ByondNativeSession {
    pub fn new(host: impl Into<String>, port: u16) -> Self {
        Self {
            host: host.into(),
            port,
            state: ByondSessionState::Idle,
        }
    }

    pub fn state(&self) -> &ByondSessionState {
        &self.state
    }

    /// Return the active RUNSUB key expected on incoming server frames in the current state.
    pub fn inbound_key(&self) -> Option<u32> {
        match self.state {
            ByondSessionState::AwaitingVersionReply { base_key, .. } => Some(base_key),
            ByondSessionState::ReadyForAuth { login_key, .. }
            | ByondSessionState::Active { login_key, .. } => Some(login_key),
            ByondSessionState::Idle | ByondSessionState::Failed(_) => None,
        }
    }

    /// Build the initial unencrypted `0x0001` version handshake packet and enter `AwaitingVersionReply`.
    pub fn begin_handshake(&mut self, seed: u32, first_sequence: u16) -> io::Result<Vec<u8>> {
        let req = ByondHandshakeRequest::stock(seed, first_sequence);
        let wire = encode_unsequenced_frame(KIND_HANDSHAKE, &req.encode())?;
        self.state = ByondSessionState::AwaitingVersionReply {
            base_key: req.base_key(),
            first_sequence: req.first_sequence,
        };
        Ok(wire)
    }

    /// Decrypt and process a raw server wire frame slice according to the current handshake state.
    pub fn handle_server_wire_frame(&mut self, wire: &[u8]) -> Result<ByondFrame, String> {
        let mut cursor = wire;
        let frame = read_server_frame(&mut cursor, self.inbound_key())
            .map_err(|e| format!("failed to read BYOND 516 server frame: {e}"))?;
        self.process_decrypted_server_frame(&frame)?;
        Ok(frame)
    }

    /// Advance the handshake state machine with an already-decrypted `ByondFrame`.
    pub fn process_decrypted_server_frame(&mut self, frame: &ByondFrame) -> Result<(), String> {
        match self.state.clone() {
            ByondSessionState::AwaitingVersionReply {
                base_key,
                first_sequence,
            } => {
                if frame.kind != KIND_HANDSHAKE {
                    let msg = format!(
                        "expected BYOND handshake reply (0x0001), got 0x{:04x}",
                        frame.kind
                    );
                    self.state = ByondSessionState::Failed(msg.clone());
                    return Err(msg);
                }
                let reply = ByondHandshakeReply::parse(&frame.body).map_err(|e| {
                    let msg = format!("malformed handshake reply: {e}");
                    self.state = ByondSessionState::Failed(msg.clone());
                    msg
                })?;
                let Some(login_key) = derive_login_key(base_key, &reply.nonce) else {
                    let msg = "handshake reply nonce missing valid fold terminator".to_string();
                    self.state = ByondSessionState::Failed(msg.clone());
                    return Err(msg);
                };
                self.state = ByondSessionState::ReadyForAuth {
                    login_key,
                    next_sequence: first_sequence,
                    server_version: reply.version,
                    server_build: reply.build,
                };
                Ok(())
            }
            ByondSessionState::ReadyForAuth { .. } | ByondSessionState::Active { .. } => Ok(()),
            ByondSessionState::Idle => {
                Err("received server frame before handshake started".to_string())
            }
            ByondSessionState::Failed(ref err) => Err(err.clone()),
        }
    }

    /// Build a sequenced, RUNSUB-encrypted `0x001a` guest credential frame and transition to `Active`.
    pub fn build_guest_auth_frame(&mut self, player_key: &str, cid: &str) -> Result<Vec<u8>, String> {
        let (login_key, seq, sv, sb) = match self.state {
            ByondSessionState::ReadyForAuth {
                login_key,
                next_sequence,
                server_version,
                server_build,
            } => (login_key, next_sequence, server_version, server_build),
            _ => {
                return Err("BYOND session must complete handshake before sending 0x001a auth".into());
            }
        };
        let mut body = Vec::with_capacity(player_key.len() + cid.len() + 8);
        body.push(0x00); // guest / named record prefix
        body.extend_from_slice(player_key.as_bytes());
        body.push(0x00);
        body.extend_from_slice(cid.as_bytes());
        body.push(0x00);

        let frame = encode_client_frame(seq, KIND_AUTH, &body, Some(login_key))
            .map_err(|e| e.to_string())?;
        self.state = ByondSessionState::Active {
            login_key,
            next_sequence: next_sequence(seq),
            server_version: sv,
            server_build: sb,
        };
        Ok(frame)
    }

    /// Build an encrypted, sequenced `0x0002` client command packet (e.g. movement / verb).
    pub fn build_command_frame(&mut self, command: &str) -> Result<Vec<u8>, String> {
        let mut body = Vec::with_capacity(command.len() + 1);
        body.extend_from_slice(command.as_bytes());
        body.push(0);
        self.encode_active_client_frame(KIND_CLIENT_CMD, &body)
    }

    /// Build an encrypted, sequenced `0x0081` client Topic packet.
    pub fn build_topic_frame(&mut self, href: &str) -> Result<Vec<u8>, String> {
        let mut body = Vec::with_capacity(href.len() + 1);
        body.extend_from_slice(href.as_bytes());
        body.push(0);
        self.encode_active_client_frame(KIND_CLIENT_TOPIC, &body)
    }

    /// Build an encrypted, sequenced `0x0000` clean disconnect frame.
    pub fn build_quit_frame(&mut self) -> Result<Vec<u8>, String> {
        self.encode_active_client_frame(KIND_QUIT, &[])
    }

    fn encode_active_client_frame(&mut self, kind: u16, body: &[u8]) -> Result<Vec<u8>, String> {
        let (login_key, seq) = match &mut self.state {
            ByondSessionState::Active {
                login_key,
                next_sequence: seq_ref,
                ..
            } => {
                let s = *seq_ref;
                *seq_ref = next_sequence(s);
                (*login_key, s)
            }
            _ => return Err("BYOND native session is not active".into()),
        };
        encode_client_frame(seq, kind, body, Some(login_key)).map_err(|e| e.to_string())
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    out.push(byte);
                    i += 3;
                    continue;
                }
            }
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
