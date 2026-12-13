//! BYOND's server-to-server Topic protocol (`world.Export`/`world.Topic`).
//!
//! Plaintext Topic probes and encrypted world sessions are separate from the
//! DreamSeeker game protocol.

#[path = "byond_hub.rs"]
pub mod hub;

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::{Condvar, Mutex, Once, OnceLock};
use std::time::{Duration, Instant};

pub const SIGNATURE: [u8; 2] = [0x00, 0x83];
pub const WORLD_HANDSHAKE: [u8; 2] = [0x00, 0x15];
const REQUEST_PREFIX: [u8; 5] = [0; 5];
const MAX_BODY: usize = u16::MAX as usize;
const MAX_EXT_BODY: usize = 16 << 20;
const WORLD_SESSION_OFFSET: u32 = 0x2ed4_86ae;
const WORLD_BASE_XOR: u32 = 0x70d0_c0a0;
const WORLD_REPLY_XOR: u32 = 0x0108_0209;
#[doc(hidden)]
pub const RESOURCE_TRANSFER: u16 = 0x0082;
#[doc(hidden)]
pub const TOPIC: u16 = u16::from_be_bytes(SIGNATURE);
const HAS_FILE: u8 = 1;
const HAS_KEYS: u8 = 2;
pub const FILE_BLOCK_SIZE: usize = 0x7fe00;
const IDLE_SESSION_LIMIT: usize = 32;
// The default inbound encrypted listener waits five seconds between frames.
const IDLE_SESSION_TIMEOUT: Duration = Duration::from_secs(4);
pub const MAX_TOPIC_FILE: usize = MAX_EXT_BODY - 21;

#[derive(Clone, Debug, PartialEq)]
pub enum TopicResult {
    Null,
    Number(f32),
    Text(Vec<u8>),
}

pub struct ExportFile {
    pub name: String,
    pub bytes: Vec<u8>,
}

#[derive(Default)]
pub struct WorldExport {
    pub port: u16,
    pub persist: bool,
    pub file: Option<ExportFile>,
    pub keys: Vec<String>,
}

struct WorldConnection {
    stream: TcpStream,
    key: u32,
}

struct IdleSessions {
    sessions: Mutex<HashMap<String, (WorldConnection, Instant)>>,
    changed: Condvar,
    reaper: Once,
}

static IDLE_SESSIONS: OnceLock<IdleSessions> = OnceLock::new();

impl IdleSessions {
    fn new() -> Self {
        Self { sessions: Mutex::default(), changed: Condvar::new(), reaper: Once::new() }
    }

    fn expire(&self) {
        let mut sessions = self.sessions.lock().unwrap();
        loop {
            let now = Instant::now();
            sessions.retain(|_, (_, deadline)| *deadline > now);
            sessions = match sessions.values().map(|(_, deadline)| *deadline).min() {
                Some(deadline) => self.changed.wait_timeout(sessions, deadline - now).unwrap().0,
                None => self.changed.wait(sessions).unwrap(),
            };
        }
    }

    fn take(&self, server: &str) -> Option<WorldConnection> {
        let (connection, deadline) = self.sessions.lock().unwrap().remove(server)?;
        (deadline > Instant::now()).then_some(connection)
    }

    fn insert(&'static self, server: String, connection: WorldConnection) {
        self.reaper.call_once(|| {
            std::thread::spawn(move || self.expire());
        });
        let mut sessions = self.sessions.lock().unwrap();
        if sessions.len() == IDLE_SESSION_LIMIT {
            if let Some(host) = sessions.iter().min_by_key(|(_, (_, deadline))| deadline).map(|(host, _)| host.clone()) {
                sessions.remove(&host);
            }
        }
        sessions.insert(server, (connection, Instant::now() + IDLE_SESSION_TIMEOUT));
        self.changed.notify_one();
    }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// Encode the canonical request accepted by BYOND 516. The query includes its
/// leading `?`; the five prefix bytes and trailing NUL are part of the length.
pub fn encode_request(query: &str) -> io::Result<Vec<u8>> {
    let query = query.as_bytes();
    let body_len = REQUEST_PREFIX.len() + query.len() + 1;
    if body_len > MAX_BODY || query.contains(&0) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid Topic query length or NUL"));
    }
    let mut frame = Vec::with_capacity(body_len + 4);
    frame.extend_from_slice(&SIGNATURE);
    frame.extend_from_slice(&(body_len as u16).to_be_bytes());
    frame.extend_from_slice(&REQUEST_PREFIX);
    frame.extend_from_slice(query);
    frame.push(0);
    Ok(frame)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FileOffer {
    id: u32,
    size: usize,
}

#[derive(Default, Debug)]
pub struct IncomingTopic {
    pub master: bool,
    pub query: String,
    pub port: u16,
    pub keys: Option<Vec<String>>,
    pub file: Option<FileOffer>,
}

fn take<const N: usize>(body: &mut &[u8]) -> io::Result<[u8; N]> {
    let (value, tail) = body.split_first_chunk().ok_or_else(|| invalid("short world message"))?;
    *body = tail;
    Ok(*value)
}

fn take_string<'a>(body: &mut &'a [u8]) -> io::Result<&'a str> {
    let end = body.iter().position(|&b| b == 0).ok_or_else(|| invalid("unterminated world string"))?;
    let bytes = body.split_off(..=end).unwrap();
    std::str::from_utf8(&bytes[..end]).map_err(|_| invalid("invalid world string"))
}

pub fn decode_request(mut body: &[u8]) -> io::Result<IncomingTopic> {
    if body.len() > MAX_EXT_BODY { return Err(invalid("Topic body too large")); }
    let [flags] = take(&mut body)?;
    if flags & !(HAS_FILE | HAS_KEYS) != 0 {
        return Err(invalid("unknown Topic flags"));
    }
    let file = if flags & HAS_FILE != 0 {
        let id = u32::from_le_bytes(take(&mut body)?);
        let size = u32::from_le_bytes(take(&mut body)?) as usize;
        if size > MAX_TOPIC_FILE { return Err(invalid("Topic file too large")); }
        Some(FileOffer { id, size })
    } else { None };
    let port = u16::from_le_bytes(take(&mut body)?);
    if take::<2>(&mut body)? != [0, 0] { return Err(invalid("unknown Topic header")); }
    let query = take_string(&mut body)?;
    let query = query.strip_prefix('?').unwrap_or(query).to_owned();
    let keys = if flags & HAS_KEYS != 0 {
        let count = u16::from_le_bytes(take(&mut body)?) as usize;
        if count > body.len() / 2 { return Err(invalid("short Topic key list")); }
        let mut keys = Vec::with_capacity(count);
        for _ in 0..count {
            let key = take_string(&mut body)?;
            if key.is_empty() { return Err(invalid("empty Topic key")); }
            keys.push(key.to_owned());
        }
        Some(keys)
    } else { None };
    if !body.is_empty() { return Err(invalid("trailing Topic data")); }
    Ok(IncomingTopic { query, port, keys, file, master: false })
}

pub fn encode_response(result: &TopicResult) -> io::Result<Vec<u8>> {
    let (tag, payload): (u8, &[u8]) = match result {
        TopicResult::Null => (0x00, &[]),
        TopicResult::Number(n) => (0x2a, &n.to_le_bytes()),
        TopicResult::Text(text) => (0x06, text),
    };
    let trailing = usize::from(tag == 0x06);
    let body_len = 1 + payload.len() + trailing;
    if body_len > MAX_BODY || (tag == 0x06 && payload.contains(&0)) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid Topic response"));
    }
    let mut frame = Vec::with_capacity(body_len + 4);
    frame.extend_from_slice(&SIGNATURE);
    frame.extend_from_slice(&(body_len as u16).to_be_bytes());
    frame.push(tag);
    frame.extend_from_slice(payload);
    if tag == 0x06 {
        frame.push(0);
    }
    Ok(frame)
}

pub fn decode_response(body: &[u8]) -> io::Result<TopicResult> {
    let Some((&tag, payload)) = body.split_first() else {
        return Err(invalid("empty Topic response"));
    };
    match tag {
        0x00 if payload.is_empty() => Ok(TopicResult::Null),
        0x2a if payload.len() == 4 => Ok(TopicResult::Number(f32::from_le_bytes(payload.try_into().unwrap()))),
        0x06 if payload.last() == Some(&0) && !payload[..payload.len() - 1].contains(&0) => {
            Ok(TopicResult::Text(payload[..payload.len() - 1].to_vec()))
        }
        _ => Err(invalid("unsupported Topic response type or length")),
    }
}

pub fn read_frame(stream: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut header = [0u8; 4];
    stream.read_exact(&mut header)?;
    if header[..2] != SIGNATURE {
        return Err(invalid("not a BYOND Topic frame"));
    }
    let len = u16::from_be_bytes([header[2], header[3]]) as usize;
    if len == 0 {
        return Err(invalid("empty Topic frame"));
    }
    read_body(stream, len)
}

fn parse_address(address: &str) -> io::Result<(String, String)> {
    let rest = address.strip_prefix("byond://").ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "only byond:// Topic addresses are supported")
    })?;
    let (server, topic) = rest.split_once('?').map_or((rest, ""), |(s, q)| (s, q));
    if server.is_empty() || server.contains('/') || !server.contains(':') {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Topic address must include host:port"));
    }
    let query = format!("?{topic}");
    if query.as_bytes().contains(&0) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "NUL in Topic address"));
    }
    Ok((server.to_string(), query))
}

pub fn request_plain(server: &str, query: &str, timeout: Duration) -> io::Result<TopicResult> {
    let frame = encode_request(query)?;
    let mut stream = connect_stream(server, timeout)?;
    stream.write_all(&frame)?;
    let body = read_frame(&mut stream)?;
    decode_response(&body)
}

fn connect_stream(server: &str, timeout: Duration) -> io::Result<TcpStream> {
    let addrs: Vec<SocketAddr> = server.to_socket_addrs()?.collect();
    let mut last = None;
    let mut connected = None;
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, timeout) {
            Ok(stream) => {
                connected = Some(stream);
                break;
            }
            Err(e) => last = Some(e),
        }
    }
    let stream = connected.ok_or_else(|| {
        last.unwrap_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Topic address did not resolve"))
    })?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    Ok(stream)
}

fn world_reply_key(rand_words: &[u32]) -> u32 {
    let base = if rand_words.len() >= 2 {
        rand_words[rand_words.len() - 2] ^ WORLD_BASE_XOR
    } else if let Some(&w) = rand_words.first() {
        w ^ WORLD_BASE_XOR
    } else {
        WORLD_BASE_XOR
    };
    base ^ WORLD_REPLY_XOR
}

/// Accept a `C>S 0x0015` world-to-world handshake (with its 2-byte signature
/// already consumed), reply with `S>C 0x0015`, and return the RUNSUB session key.
pub fn accept_world_handshake(stream: &mut TcpStream, first_two: [u8; 2]) -> io::Result<u32> {
    if first_two != WORLD_HANDSHAKE {
        return Err(invalid("expected BYOND world handshake"));
    }
    let mut len_bytes = [0u8; 2];
    stream.read_exact(&mut len_bytes)?;
    let len = u16::from_be_bytes(len_bytes) as usize;
    if len < 8 || len % 4 != 0 || len > 1024 {
        return Err(invalid("invalid BYOND world handshake length"));
    }
    let mut body = vec![0u8; len];
    stream.read_exact(&mut body)?;

    let ver = u32::from_le_bytes(body[0..4].try_into().unwrap());
    let minor = u32::from_le_bytes(body[4..8].try_into().unwrap());
    let rand_words: Vec<u32> = body[8..]
        .chunks_exact(4)
        .map(|chunk| u32::from_le_bytes(chunk.try_into().unwrap()))
        .collect();
    let reply_key = world_reply_key(&rand_words);
    let flags: u8 = if ver > 516 {
        9
    } else if minor <= 275 {
        8
    } else {
        0
    };

    let session_key = loop {
        let candidate = rand::random::<u32>();
        if candidate != 0 {
            break candidate;
        }
    };
    let mut words = [
        rand::random::<u32>(),
        rand::random::<u32>(),
        rand::random::<u32>(),
        rand::random::<u32>(),
    ];
    words[(reply_key & 3) as usize] = session_key.wrapping_add(WORLD_SESSION_OFFSET);

    let mut plain = Vec::with_capacity(29);
    plain.push(flags);
    plain.extend_from_slice(&516u32.to_le_bytes());
    for word in words {
        plain.extend_from_slice(&word.to_le_bytes());
    }
    plain.extend_from_slice(&rand::random::<u32>().to_le_bytes());
    plain.extend_from_slice(&rand::random::<u32>().to_le_bytes());

    let encrypted = runsub_encrypt(&plain, reply_key);
    let mut frame = Vec::with_capacity(4 + encrypted.len());
    frame.extend_from_slice(&WORLD_HANDSHAKE);
    frame.extend_from_slice(&(encrypted.len() as u16).to_be_bytes());
    frame.extend_from_slice(&encrypted);
    stream.write_all(&frame)?;
    stream.flush()?;
    Ok(session_key)
}

/// Initiate a `C>S 0x0015` world-to-world handshake and recover the RUNSUB session key.
pub fn connect_world_handshake(stream: &mut TcpStream) -> io::Result<u32> {
    let rand_words: [u32; 5] = [
        rand::random(),
        rand::random(),
        rand::random(),
        rand::random(),
        rand::random(),
    ];
    let reply_key = world_reply_key(&rand_words);
    let mut frame = Vec::with_capacity(4 + 28);
    frame.extend_from_slice(&WORLD_HANDSHAKE);
    frame.extend_from_slice(&28u16.to_be_bytes());
    frame.extend_from_slice(&516u32.to_le_bytes());
    frame.extend_from_slice(&475u32.to_le_bytes());
    for word in rand_words {
        frame.extend_from_slice(&word.to_le_bytes());
    }
    stream.write_all(&frame)?;
    stream.flush()?;

    let mut header = [0u8; 4];
    stream.read_exact(&mut header)?;
    if header[..2] != WORLD_HANDSHAKE {
        return Err(invalid("expected BYOND world handshake reply"));
    }
    let len = u16::from_be_bytes([header[2], header[3]]) as usize;
    if len == 0 || len > 1024 {
        return Err(invalid("invalid BYOND world handshake reply length"));
    }
    let mut enc = vec![0u8; len];
    stream.read_exact(&mut enc)?;
    let plain = runsub_decrypt(&enc, reply_key)?;
    if plain.len() < 21 {
        return Err(invalid("truncated BYOND world handshake reply"));
    }
    let slot = (reply_key & 3) as usize;
    let offset = 5 + slot * 4;
    let word = u32::from_le_bytes(plain[offset..offset + 4].try_into().unwrap());
    Ok(word.wrapping_sub(WORLD_SESSION_OFFSET))
}

#[doc(hidden)]
pub fn encode_world_topic(query: &str, port: u16, file: Option<(u32, usize)>, keys: &[String]) -> io::Result<Vec<u8>> {
    let count = u16::try_from(keys.len()).map_err(|_| invalid("too many Topic keys"))?;
    if query.as_bytes().contains(&0) || query.len() >= MAX_EXT_BODY {
        return Err(invalid("invalid Topic query length or NUL"));
    }
    let flags = u8::from(file.is_some()) * HAS_FILE | u8::from(count != 0) * HAS_KEYS;
    let mut plain = vec![flags];
    if let Some((id, size)) = file {
        if size > MAX_TOPIC_FILE {
            return Err(invalid("Topic file is too large"));
        }
        plain.extend_from_slice(&id.to_le_bytes());
        plain.extend_from_slice(&(size as u32).to_le_bytes());
    }
    plain.extend_from_slice(&port.to_le_bytes());
    plain.extend_from_slice(&[0, 0]);
    plain.extend_from_slice(query.as_bytes());
    plain.push(0);
    if count != 0 {
        plain.extend_from_slice(&count.to_le_bytes());
        for key in keys {
            if key.is_empty() || key.as_bytes().contains(&0) || plain.len() + key.len() + 1 >= MAX_EXT_BODY {
                return Err(invalid("invalid Topic key"));
            }
            plain.extend_from_slice(key.as_bytes());
            plain.push(0);
        }
    }
    Ok(plain)
}

/// Encode and RUNSUB-encrypt one `0x0083` Topic response for an encrypted world session.
pub fn encode_encrypted_response(result: &TopicResult, session_key: u32) -> io::Result<Vec<u8>> {
    let (tag, payload): (u8, &[u8]) = match result {
        TopicResult::Null => (0x00, &[]),
        TopicResult::Number(n) => (0x2a, &n.to_le_bytes()),
        TopicResult::Text(text) => (0x06, text),
    };
    let trailing = usize::from(tag == 0x06);
    if (tag == 0x06 && payload.contains(&0)) || 1 + payload.len() + trailing > MAX_EXT_BODY {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid Topic response"));
    }
    let mut plain = Vec::with_capacity(1 + payload.len() + trailing);
    plain.push(tag);
    plain.extend_from_slice(payload);
    if tag == 0x06 {
        plain.push(0);
    }
    encode_encrypted_frame(TOPIC, &plain, session_key)
}

fn encode_encrypted_frame(kind: u16, plain: &[u8], session_key: u32) -> io::Result<Vec<u8>> {
    if plain.len() >= MAX_EXT_BODY {
        return Err(invalid("encrypted Topic frame is too large"));
    }
    encode_wire_frame(kind, &runsub_encrypt(plain, session_key))
}

#[doc(hidden)]
pub fn encode_wire_frame(kind: u16, payload: &[u8]) -> io::Result<Vec<u8>> {
    if payload.len() > MAX_EXT_BODY { return Err(invalid("world frame too large")); }
    let signature = kind.to_be_bytes();
    let mut frame = Vec::with_capacity(10 + payload.len());
    if let Ok(len) = u16::try_from(payload.len()) {
        frame.extend_from_slice(&signature);
        frame.extend_from_slice(&len.to_be_bytes());
    } else {
        frame.extend_from_slice(&[0x00, 0xa0, 0x00, 0x06]);
        frame.extend_from_slice(&signature);
        frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    }
    frame.extend_from_slice(payload);
    Ok(frame)
}

/// Check the common extended-length marker before reading its nested header.
pub fn read_native_header(reader: &mut impl Read) -> io::Result<(u16, usize)> {
    let mut header = [0; 4];
    reader.read_exact(&mut header)?;
    let kind = u16::from_be_bytes([header[0], header[1]]);
    let len = usize::from(u16::from_be_bytes([header[2], header[3]]));
    if kind != 0x00a0 {
        return Ok((kind, len));
    }
    if len != 6 {
        return Err(invalid("invalid extended frame header"));
    }
    let mut ext = [0; 6];
    reader.read_exact(&mut ext)?;
    let kind = u16::from_be_bytes([ext[0], ext[1]]);
    let len = u32::from_be_bytes(ext[2..6].try_into().unwrap()) as usize;
    Ok((kind, len))
}

/// Grow the buffer with received bytes rather than trusting the declared size.
pub fn read_body(reader: &mut impl Read, len: usize) -> io::Result<Vec<u8>> {
    let mut body = Vec::new();
    reader.take(len as u64).read_to_end(&mut body)?;
    if body.len() != len {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(body)
}

/// Read and RUNSUB-decrypt one frame from an encrypted world-to-world stream.
pub fn read_encrypted_frame(stream: &mut impl Read, session_key: u32) -> io::Result<(u16, Vec<u8>)> {
    let (kind, body) = read_wire_frame(stream)?;
    Ok((kind, runsub_decrypt(&body, session_key)?))
}

pub fn read_wire_frame(stream: &mut impl Read) -> io::Result<(u16, Vec<u8>)> {
    let (kind, len) = read_native_header(stream)?;
    if len == 0 || len > MAX_EXT_BODY {
        return Err(invalid("invalid encrypted Topic frame length"));
    }
    Ok((kind, read_body(stream, len)?))
}

#[doc(hidden)]
pub fn transfer_prefix(id: u32, block: u32) -> Vec<u8> {
    let mut body = Vec::with_capacity(20);
    body.extend_from_slice(&id.to_le_bytes());
    body.extend_from_slice(&u32::MAX.to_le_bytes());
    body.extend_from_slice(&block.to_le_bytes());
    body
}

#[doc(hidden)]
pub fn transfer_request(id: u32, block: u32) -> [u8; 13] {
    let mut body = [0; 13];
    body[..4].copy_from_slice(&id.to_le_bytes());
    body[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    // The request has a mode byte before the block index.
    body[9..].copy_from_slice(&block.to_le_bytes());
    body
}

/// Pull a 516 resource only when DM calls Import. The sender's name is metadata,
/// never a filesystem path. Commit to the cache only after checking every block.
pub fn receive_file(stream: &mut TcpStream, key: Option<u32>, offer: FileOffer, query: &str, port: u16) -> io::Result<String> {
    use sha2::{Digest, Sha256};
    let directory = std::path::Path::new("data/dmrun-rsc");
    std::fs::create_dir_all(directory)?;
    let mut output = tempfile::NamedTempFile::new_in(directory)?;
    let blocks = 1 + offer.size.div_ceil(FILE_BLOCK_SIZE) as u32;
    let mut crc = u32::MAX;
    let mut digest = Sha256::new();
    let mut extension = String::new();
    for block in 0..blocks {
        let request = transfer_request(offer.id, block);
        let frame = match key {
            Some(key) => encode_encrypted_frame(RESOURCE_TRANSFER, &request, key)?,
            None => encode_wire_frame(RESOURCE_TRANSFER, &request)?,
        };
        stream.write_all(&frame)?;
        let mut read_block = || match key {
            Some(key) => read_encrypted_frame(stream, key),
            None => read_wire_frame(stream),
        };
        let (mut kind, mut bytes) = read_block()?;
        // 516.1689 repeats the outstanding offer (without Clients) when it
        // reuses a persistent socket. It expects only one file negotiation.
        if block == 0 && kind == TOPIC {
            let repeat = decode_request(&bytes)?;
            if repeat.file != Some(offer) || repeat.query != query || repeat.port != port || repeat.keys.is_some() {
                return Err(invalid("unrelated Topic during file transfer"));
            }
            (kind, bytes) = read_block()?;
        }
        let mut body = bytes.as_slice();
        if kind != RESOURCE_TRANSFER || u32::from_le_bytes(take(&mut body)?) != offer.id
            || u32::from_le_bytes(take(&mut body)?) != u32::MAX
            || u32::from_le_bytes(take(&mut body)?) != block
            || u32::from_le_bytes(take(&mut body)?) != blocks {
            return Err(invalid("unexpected Topic file block"));
        }
        if block == 0 {
            if take::<1>(&mut body)? != [1] || u32::from_le_bytes(take(&mut body)?) as usize != offer.size {
                return Err(invalid("invalid Topic file metadata"));
            }
            let [_resource_type] = take(&mut body)?;
            let name = take_string(&mut body)?;
            if body != [0, 0] { return Err(invalid("invalid Topic file metadata trailer")); }
            if let Some((_, ext)) = name.rsplit_once('.') {
                if ext.len() <= 12 && ext.bytes().all(|b| b.is_ascii_alphanumeric()) {
                    extension = format!(".{ext}");
                }
            }
        } else {
            let offset = (block - 1) as usize * FILE_BLOCK_SIZE;
            if u32::from_le_bytes(take(&mut body)?) as usize != offset
                || body.len() != FILE_BLOCK_SIZE.min(offer.size - offset) {
                return Err(invalid("invalid Topic file range"));
            }
            crc = crate::byond_resources::update_content_id(crc, body);
            digest.update(body);
            output.write_all(body)?;
        }
    }
    if crc != offer.id { return Err(invalid("Topic file checksum mismatch")); }
    let path = directory.join(format!("topic-{:x}{extension}", digest.finalize()));
    match output.persist_noclobber(&path) {
        Ok(_) => (),
        Err(err) if err.error.kind() == io::ErrorKind::AlreadyExists => (),
        Err(err) => return Err(err.error),
    }
    Ok(path.to_string_lossy().into_owned())
}

impl WorldConnection {
    fn connect(server: &str, timeout: Duration) -> io::Result<Self> {
        let mut stream = connect_stream(server, timeout)?;
        let key = connect_world_handshake(&mut stream)?;
        Ok(Self { stream, key })
    }

    fn send(&mut self, kind: u16, body: &[u8]) -> io::Result<()> {
        self.stream.write_all(&encode_encrypted_frame(kind, body, self.key)?)
    }

    fn export(&mut self, query: &str, request: &WorldExport) -> io::Result<TopicResult> {
        let file_offer = request.file.as_ref().map(|file| {
            (crate::byond_resources::update_content_id(u32::MAX, &file.bytes), file.bytes.len())
        });
        self.send(TOPIC, &encode_world_topic(query, request.port, file_offer, &request.keys)?)?;
        let mut next_block = 0;
        loop {
            let (kind, body) = read_encrypted_frame(&mut self.stream, self.key)?;
            if kind == TOPIC {
                return decode_response(&body);
            }
            let (Some((id, _)), Some(file)) = (file_offer, request.file.as_ref()) else {
                return Err(invalid("unexpected encrypted Topic response"));
            };
            let block_count = 1 + file.bytes.len().div_ceil(FILE_BLOCK_SIZE) as u32;
            if kind != RESOURCE_TRANSFER || next_block >= block_count {
                return Err(invalid("unexpected encrypted Topic response"));
            }
            if body != transfer_request(id, next_block) {
                return Err(invalid("unexpected Topic file request"));
            }
            let mut transfer = transfer_prefix(id, next_block);
            // Block 0 contains metadata. Each data block starts with its file offset.
            transfer.extend_from_slice(&block_count.to_le_bytes());
            if next_block == 0 {
                if file.name.as_bytes().contains(&0) || file.name.len() > 255 {
                    return Err(invalid("invalid Topic file name"));
                }
                transfer.push(1);
                transfer.extend_from_slice(&(file.bytes.len() as u32).to_le_bytes());
                transfer.push(0);
                transfer.extend_from_slice(file.name.as_bytes());
                transfer.extend_from_slice(&[0, 0, 0]);
            } else {
                let offset = (next_block - 1) as usize * FILE_BLOCK_SIZE;
                let end = (offset + FILE_BLOCK_SIZE).min(file.bytes.len());
                transfer.extend_from_slice(&(offset as u32).to_le_bytes());
                transfer.extend_from_slice(&file.bytes[offset..end]);
            }
            self.send(RESOURCE_TRANSFER, &transfer)?;
            next_block += 1;
        }
    }
}

/// Negotiate the 516 world protocol and reuse an idle session for the same
/// endpoint. A failed exchange is never replayed after the Topic was sent.
pub fn request_encrypted(address: &str, request: WorldExport, timeout: Duration) -> io::Result<TopicResult> {
    let (server, query) = parse_address(address)?;
    let pool = IDLE_SESSIONS.get_or_init(IdleSessions::new);
    let cached = pool.take(&server);
    let mut connection = match cached {
        Some(connection) => connection,
        None => match WorldConnection::connect(&server, timeout) {
            Ok(connection) => connection,
            Err(_) if request.file.is_none() && request.keys.is_empty() => return request_plain(&server, &query, timeout),
            Err(error) => return Err(error),
        },
    };
    let reply = connection.export(&query, &request)?;
    if request.persist {
        pool.insert(server, connection);
    }
    Ok(reply)
}

/// RUNSUB encrypts a plaintext body and appends its clear checksum byte.
/// The key is an unsigned u32: real 516 high-bit captures require a logical shift.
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

/// RUNSUB-decrypt one body, validate its checksum, and omit the checksum from
/// the returned plaintext. Empty unencrypted control bodies remain valid.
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
        return Err(invalid("RUNSUB checksum mismatch"));
    }
    out.truncate(data.len() - 1);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_ping_request_matches_byond_516() {
        assert_eq!(
            encode_request("?ping").unwrap(),
            b"\x00\x83\x00\x0b\x00\x00\x00\x00\x00?ping\x00"
        );
        assert_eq!(decode_request(b"\x00\x00\x00\x00\x00?ping\x00").unwrap().query, "ping");
        assert_eq!(decode_request(b"\x00\x00\x00\x00\x00status\x00").unwrap().query, "status");
    }

    #[test]
    fn response_vectors_preserve_null_empty_text_and_numbers() {
        for value in [
            TopicResult::Null,
            TopicResult::Text(Vec::new()),
            TopicResult::Text("café|€|Ж|漢|🙂".as_bytes().to_vec()),
            TopicResult::Number(0.0),
            TopicResult::Number(1.0),
            TopicResult::Number(-169.5),
        ] {
            let frame = encode_response(&value).unwrap();
            let len = u16::from_be_bytes([frame[2], frame[3]]) as usize;
            assert_eq!(frame.len(), len + 4);
            assert_eq!(decode_response(&frame[4..]).unwrap(), value);
        }
        assert_eq!(
            decode_response(b"\x2a\x00\x00\x80\x3f").unwrap(),
            TopicResult::Number(1.0)
        );
    }

    #[test]
    fn runsub_validates_high_bit_sessions() {
        for key in [0x12345678, 0x92345678, 0xffffffff] {
            let encrypted = runsub_encrypt(b"native\0BYOND", key);
            assert_eq!(runsub_decrypt(&encrypted, key).unwrap(), b"native\0BYOND");
            let mut damaged = encrypted;
            let last = damaged.len() - 1;
            damaged[last] ^= 1;
            assert!(runsub_decrypt(&damaged, key).is_err());
        }
    }

    #[test]
    fn malformed_and_extended_requests_are_not_misread_as_text() {
        assert!(decode_request(b"\x00\x00\x00\x00\x00\x00?ping\x00").is_err());
        assert!(decode_request(b"\x00\x00\x00\x00\x00?ping").is_err());
        assert!(decode_response(b"\x06unterminated").is_err());
        assert!(decode_response(b"\x2a\x00").is_err());
        assert!(parse_address("byond://127.0.0.1").is_err());
        assert_eq!(
            parse_address("byond://127.0.0.1:5000?status").unwrap(),
            ("127.0.0.1:5000".into(), "?status".into())
        );
    }


    #[test]
    fn rejects_truncated_topics_invalid_text_and_oversized_wire_lengths() {
        let request = encode_request("ping").unwrap();
        for end in 0..request.len() {
            assert!(read_frame(&mut &request[..end]).is_err());
        }
        for body in [b"".as_slice(), b"\0\0\0\0\0?\xff\0", b"\x04\0\0\0\0\0\xff\xff"] {
            assert!(decode_request(body).is_err());
        }
        assert!(read_wire_frame(&mut b"\0\xa0\0\x06\0\x01\xff\xff\xff\xff".as_slice()).is_err());
        assert!(read_wire_frame(&mut b"\0\x15\0\0".as_slice()).is_err());
    }

    #[test]
    fn encrypted_world_handshake_and_topic_loop_round_trip() {
        use std::net::TcpListener;
        use std::thread;

        // Probe 1 key derivation vector check: base = w3 ^ 0x70d0c0a0, reply_key = base ^ 0x01080209.
        let probe_words = [0x1111_1111, 0x2222_2222, 0x3333_3333, 0x4444_4444, 0x5555_5555];
        let rk = world_reply_key(&probe_words);
        assert_eq!(rk, (0x4444_4444 ^ WORLD_BASE_XOR) ^ WORLD_REPLY_XOR);

        assert_eq!(
            decode_request(b"\x00\x34\x12\x00\x00?ping\x00").unwrap().query,
            "ping"
        );
        assert!(decode_request(b"\x01\x34\x12\x00\x00?ping\x00").is_err());

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut sig = [0u8; 2];
            sock.read_exact(&mut sig).unwrap();
            let key = accept_world_handshake(&mut sock, sig).unwrap();

            for expected_reply in [TopicResult::Text(b"pong".to_vec()), TopicResult::Number(42.5)] {
                let (kind, body) = read_encrypted_frame(&mut sock, key).unwrap();
                assert_eq!(kind, 0x0083);
                let query = decode_request(&body).unwrap().query;
                assert_eq!(query, "ping");
                let resp = encode_encrypted_response(&expected_reply, key).unwrap();
                sock.write_all(&resp).unwrap();
                sock.flush().unwrap();
            }
        });

        let mut client = TcpStream::connect(addr).unwrap();
        let key = connect_world_handshake(&mut client).unwrap();
        for expected_reply in [TopicResult::Text(b"pong".to_vec()), TopicResult::Number(42.5)] {
            let req = encode_encrypted_frame(TOPIC, &encode_world_topic("?ping", 1234, None, &[]).unwrap(), key).unwrap();
            client.write_all(&req).unwrap();
            client.flush().unwrap();
            let (kind, plain) = read_encrypted_frame(&mut client, key).unwrap();
            assert_eq!(kind, 0x0083);
            assert_eq!(decode_response(&plain).unwrap(), expected_reply);
        }
        server.join().unwrap();
    }

    #[test]
    fn encrypted_export_sends_file_and_keys_and_releases_persistent_socket() {
        use std::net::TcpListener;
        use std::thread;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let target = format!("byond://{}", listener.local_addr().unwrap());
        let timeout = Duration::from_secs(2);
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket.set_read_timeout(Some(timeout)).unwrap();
            let mut signature = [0; 2];
            socket.read_exact(&mut signature).unwrap();
            let key = accept_world_handshake(&mut socket, signature).unwrap();
            let (kind, request) = read_encrypted_frame(&mut socket, key).unwrap();
            assert_eq!(kind, TOPIC);
            assert_eq!(request[0], HAS_FILE | HAS_KEYS);
            let id = u32::from_le_bytes(request[1..5].try_into().unwrap());
            assert_eq!(&request[5..], b"\x04\xfe\x07\0\x34\x12\0\0?offer\0\x02\0Alice\0Bob\0");
            let mut first_data = b"\x03\0\0\0\0\0\0\0".to_vec();
            first_data.resize(8 + FILE_BLOCK_SIZE, 0x5a);
            for (block, expected) in [
                (0, b"\x03\0\0\0\x01\x04\xfe\x07\0\0payload.bin\0\0\0".as_slice()),
                (1, first_data.as_slice()),
                (2, b"\x03\0\0\0\0\xfe\x07\0DM\0\xff"),
            ] {
                let mut request = [0; 13];
                request[..4].copy_from_slice(&id.to_le_bytes());
                request[4..8].fill(0xff);
                request[9] = block as u8;
                socket.write_all(&encode_encrypted_frame(RESOURCE_TRANSFER, &request, key).unwrap()).unwrap();
                let (kind, reply) = read_encrypted_frame(&mut socket, key).unwrap();
                assert_eq!(kind, RESOURCE_TRANSFER);
                let prefix = transfer_prefix(id, block);
                assert_eq!(reply.strip_prefix(prefix.as_slice()), Some(expected));
            }
            socket.write_all(&encode_encrypted_response(&TopicResult::Number(1.0), key).unwrap()).unwrap();

            let (kind, body) = read_encrypted_frame(&mut socket, key).unwrap();
            assert_eq!(kind, TOPIC);
            assert_eq!(decode_request(&body).unwrap().query, "done");
            socket.write_all(&encode_encrypted_response(&TopicResult::Text(b"ok".to_vec()), key).unwrap()).unwrap();
            assert_eq!(socket.read(&mut [0]).unwrap(), 0);
        });
        let mut bytes = vec![0x5a; FILE_BLOCK_SIZE];
        bytes.extend_from_slice(b"DM\0\xff");
        let export = WorldExport {
            port: 0x1234,
            persist: true,
            file: Some(ExportFile { name: "payload.bin".into(), bytes }),
            keys: vec!["Alice".into(), "Bob".into()],
        };
        assert_eq!(request_encrypted(&format!("{target}?offer"), export, timeout).unwrap(), TopicResult::Number(1.0));
        assert_eq!(request_encrypted(&format!("{target}?done"), WorldExport::default(), timeout).unwrap(), TopicResult::Text(b"ok".to_vec()));
        server.join().unwrap();
    }

    #[test]
    fn encrypted_export_handles_empty_file_and_single_client_key() {
        use std::net::TcpListener;
        use std::thread;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let target = format!("byond://{}", listener.local_addr().unwrap());
        let timeout = Duration::from_secs(2);
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket.set_read_timeout(Some(timeout)).unwrap();
            let mut signature = [0; 2];
            socket.read_exact(&mut signature).unwrap();
            let key = accept_world_handshake(&mut socket, signature).unwrap();
            let (kind, body) = read_encrypted_frame(&mut socket, key).unwrap();
            assert_eq!(kind, TOPIC);
            let parsed = decode_request(&body).unwrap();
            assert_eq!(parsed.query, "empty");
            assert_eq!(parsed.keys.as_deref(), Some(&["Solo".to_string()][..]));
            let offer = parsed.file.unwrap();
            assert_eq!(offer.size, 0);
            // Request metadata block 0 only (0 data blocks for 0-byte file).
            let req0 = transfer_request(offer.id, 0);
            socket.write_all(&encode_encrypted_frame(RESOURCE_TRANSFER, &req0, key).unwrap()).unwrap();
            let (rk, rbody) = read_encrypted_frame(&mut socket, key).unwrap();
            assert_eq!(rk, RESOURCE_TRANSFER);
            let prefix = transfer_prefix(offer.id, 0);
            assert_eq!(
                rbody.strip_prefix(prefix.as_slice()),
                Some(b"\x01\0\0\0\x01\0\0\0\0\0empty.txt\0\0\0".as_slice())
            );
            socket
                .write_all(&encode_encrypted_response(&TopicResult::Text(b"zero-ok".to_vec()), key).unwrap())
                .unwrap();
        });
        let export = WorldExport {
            port: 0,
            persist: false,
            file: Some(ExportFile { name: "empty.txt".into(), bytes: Vec::new() }),
            keys: vec!["Solo".into()],
        };
        assert_eq!(
            request_encrypted(&format!("{target}?empty"), export, timeout).unwrap(),
            TopicResult::Text(b"zero-ok".to_vec())
        );
        server.join().unwrap();
    }
}
