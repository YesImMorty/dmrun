//! Native BYOND 516 client transport (the DreamDaemon game port).
//!
//! This is dmrun's own client, not BYOND's WebClient: it speaks the same wire
//! format as stock DreamSeeker 516. The transport is deliberately independent
//! of the VM so the browser bridge can own one session per browser tab.
//!
//! Layout notes (the transport header is big-endian; message bodies are
//! little-endian):
//! - client to server frame: `[seq u16 BE][type u16 BE][len u16 BE][payload]`
//! - server to client frame: `[type u16 BE][len u16 BE][payload]` (no seq)
//! - extended payload: `[0x00a0][0x0006][type u16 BE][len u32 BE][payload]`
//!
//! After the client sends its type-1 version message, the server's type-1
//! reply is encrypted with the base session key derived from the client's
//! version message. Both directions then use `K_login`, the base key folded
//! with one word from the reply's nonce. Every non-empty body carries a
//! trailing checksum byte equal to the running sum of the plaintext.
//!
//! A type-26 (0x1a) body is the caller's credential (a guest block or an
//! account record). It is a bearer token: this module never logs it and the
//! bridge only reads it from a caller-supplied file.

use std::io::{self, BufReader, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::time::Duration;

use anyhow::{bail, Context as _};

use crate::byond::{read_body, read_native_header, runsub_decrypt, runsub_encrypt};

/// Client protocol version advertised in the type-1 version message.
pub const PROTOCOL_VERSION: u32 = 516;
/// Client minor build (the stock 516 client sends 276).
pub const CLIENT_MINOR: u32 = 276;
/// DreamSeeker 516.1689, the stock client used by the protocol fixtures.
pub const CLIENT_BUILD: u16 = 1689;
pub const HANDSHAKE_TAIL: u16 = 0x4100;

/// Hard bound on one decoded frame body, in bytes. The protocol's extended
/// form permits up to 0xffffff; a 16 MiB cap keeps a hostile upstream from
/// forcing a large allocation before the checksum is even considered.
pub const MAX_FRAME: usize = 16 << 20;

const MAX_EXT_FRAME: usize = 0x00ff_ffff;
const EXTENDED: u16 = 0x00a0;

/// Handshake packet kind (both directions).
pub const HANDSHAKE: u16 = 0x0001;
/// Client credential packet kind (type 26).
pub const AUTH: u16 = 0x001a;
/// Client quit packet.
pub const QUIT: u16 = 0x0000;
/// Client topic send.
pub const TOPIC: u16 = 0x0081;
/// Client input command (move / verb).
pub const CLIENT_CMD: u16 = 0x0002;

/// One decoded message body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub kind: u16,
    pub body: Vec<u8>,
}

/// The client's type-1 version message.
///
/// The stock 516 client sends the 22-byte extended form:
/// `[version][minor][seed][(build << 16) | first_sequence][0][tail]`.
/// `seed` is random; the base session key is
/// `seed + (minor << 16) + version`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handshake {
    pub version: u32,
    pub build: u16,
    pub seed: u32,
    pub first_sequence: u16,
    pub minor: u32,
    /// The stock client's trailing capabilities word.
    pub timezone: u16,
}

impl Handshake {
    pub fn stock(seed: u32, first_sequence: u16) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            build: CLIENT_BUILD,
            seed,
            first_sequence: if first_sequence == 0 { 1 } else { first_sequence },
            minor: CLIENT_MINOR,
            timezone: HANDSHAKE_TAIL,
        }
    }

    /// The base key that encrypts the server's type-1 reply.
    pub fn base_key(&self) -> u32 {
        self.seed
            .wrapping_add(self.minor.wrapping_shl(16))
            .wrapping_add(self.version)
    }

    /// Encode the 22-byte extended version body.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(22);
        put_le32(&mut out, self.version);
        put_le32(&mut out, self.minor);
        put_le32(&mut out, self.seed);
        put_le32(
            &mut out,
            (u32::from(self.build) << 16) | u32::from(self.first_sequence),
        );
        put_le32(&mut out, 0);
        put_le16(&mut out, self.timezone);
        debug_assert_eq!(out.len(), 22);
        out
    }
}

/// The decrypted type-1 reply prefix plus its nonce.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandshakeReply {
    pub version: u32,
    pub build: u32,
    pub flags: [u8; 3],
    pub nonce: Vec<u8>,
}

impl HandshakeReply {
    /// Parse `[version u32][build u32][3 flag bytes][nonce...]`.
    pub fn parse(plain: &[u8]) -> io::Result<Self> {
        if plain.len() < 11 {
            return Err(invalid("native handshake reply is shorter than 11 bytes"));
        }
        let mut flags = [0u8; 3];
        flags.copy_from_slice(&plain[8..11]);
        Ok(Self {
            version: le_u32(&plain[0..4]).unwrap(),
            build: le_u32(&plain[4..8]).unwrap(),
            flags,
            nonce: plain[11..].to_vec(),
        })
    }
}

/// Fold the server's nonce into the base key.
///
/// The first nonce group is random padding ending at the first word for which
/// `((w + 0x71bd632f) >> 1) & 0x02004000 == 0`. The next word is the fold.
/// A missing terminator (or one in the last word) rejects the handshake.
pub fn login_key(base: u32, nonce: &[u8]) -> Option<u32> {
    let words = nonce.len() / 4;
    let mut i = 0;
    while i < words {
        let word = le_u32(&nonce[i * 4..i * 4 + 4]).unwrap();
        if ((word.wrapping_add(0x71bd_632f) >> 1) & 0x0200_4000) == 0 {
            break;
        }
        i += 1;
    }
    let fold_index = i + 1;
    if fold_index >= words {
        None
    } else {
        Some(base.wrapping_add(le_u32(&nonce[fold_index * 4..fold_index * 4 + 4]).unwrap()))
    }
}

/// Advance the client-to-server sequence number as stock 516 does:
/// `(seq * 0x43d4) % 0xfff1`, and 0 becomes 1.
pub fn next_sequence(sequence: u16) -> u16 {
    let next = (u32::from(sequence) * 0x43d4) % 0xfff1;
    if next == 0 {
        1
    } else {
        next as u16
    }
}

/// Encode an unencrypted, unsequenced frame (the version handshake).
pub fn encode_plain_frame(kind: u16, body: &[u8]) -> io::Result<Vec<u8>> {
    encode_frame(None, kind, body)
}

/// Encode one encrypted, sequenced client frame.
pub fn encode_client_frame(
    sequence: u16,
    kind: u16,
    body: &[u8],
    key: u32,
) -> io::Result<Vec<u8>> {
    if body.len() > MAX_FRAME {
        return Err(invalid("native client frame body is too large"));
    }
    let payload = runsub_encrypt(body, key);
    encode_frame(Some(sequence), kind, &payload)
}

fn encode_frame(sequence: Option<u16>, kind: u16, payload: &[u8]) -> io::Result<Vec<u8>> {
    if payload.len() > MAX_EXT_FRAME {
        return Err(invalid("native client frame exceeds the protocol length cap"));
    }
    let mut out = Vec::with_capacity(10 + payload.len());
    if let Some(sequence) = sequence {
        out.extend_from_slice(&sequence.to_be_bytes());
    }
    if payload.len() > u16::MAX as usize {
        out.extend_from_slice(&EXTENDED.to_be_bytes());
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

/// Read one server-to-client frame and decrypt its body when `key` is set.
///
/// Empty bodies are unencrypted control bodies and decrypt to empty.
pub fn read_server_frame<R: Read>(reader: &mut R, key: Option<u32>) -> io::Result<Frame> {
    let (kind, len) = read_native_header(reader)?;
    if len > MAX_FRAME {
        return Err(invalid("native server frame is too large"));
    }
    let mut body = read_body(reader, len)?;
    if let Some(key) = key {
        if !body.is_empty() {
            body = runsub_decrypt(&body, key)?;
        }
    }
    Ok(Frame { kind, body })
}

/// Parse a NUL-terminated byte string. Returns `None` when no terminator is
/// present, so a malformed body is rejected rather than truncated silently.
pub fn read_cstring(body: &[u8], pos: &mut usize) -> Option<Vec<u8>> {
    let start = *pos;
    if start >= body.len() {
        return None;
    }
    let end = match body[start..].iter().position(|&b| b == 0) {
        Some(offset) => start + offset,
        None => return None,
    };
    *pos = end + 1;
    Some(body[start..end].to_vec())
}

pub fn le_u16(bytes: &[u8]) -> Option<u16> {
    (bytes.len() >= 2).then(|| u16::from_le_bytes([bytes[0], bytes[1]]))
}

pub fn le_u32(bytes: &[u8]) -> Option<u32> {
    (bytes.len() >= 4).then(|| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn put_le16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_le32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// One argument of a native verb invocation (c2s type 2, sub 2).
#[derive(Clone, Debug, PartialEq)]
pub enum VerbArg {
    /// A reference: `[tag 0][kind][ref u32]`.
    #[cfg(test)]
    Ref { kind: u8, reference: u32 },
    /// A number: `[tag 1][f32 LE]`.
    Number(f32),
    /// Text: `[tag 2][cstring]`.
    Text(String),
}

/// One decoded `0x0011` verb advertisement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerbArgSpec {
    pub type_mask: u32,
    pub filter: u8,
    pub filter_kind: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerbInfo {
    pub id: u32,
    pub name: String,
    pub description: String,
    pub category: String,
    pub head: u8,
    /// Stock can leave this zero and advertise ownership on the source appearance.
    pub src_kind: u8,
    pub flags: u8,
    pub args: Vec<VerbArgSpec>,
}

/// Decode one server-to-client `0x0011` verb record.
///
/// Layout: `[id u16/u32][name cstr][desc cstr][category cstr][head u8][src u8]
/// [flags u8]([flags_ext u32][ext u8] iff flags & 0x80)[argc u8]` then each
/// argument as `[type_mask u32][filter u8][filter_kind u8]`.
pub fn parse_verb(body: &[u8], wide: bool) -> Option<VerbInfo> {
    let (id, mut pos) = if wide { (le_u32(body)?, 4) } else { (u32::from(le_u16(body)?), 2) };
    let name = String::from_utf8_lossy(&read_cstring(body, &mut pos)?).into_owned();
    let description = String::from_utf8_lossy(&read_cstring(body, &mut pos)?).into_owned();
    let category = String::from_utf8_lossy(&read_cstring(body, &mut pos)?).into_owned();
    let head = *body.get(pos)?;
    let src_kind = *body.get(pos + 1)?;
    let flags = *body.get(pos + 2)?;
    pos += 3;
    if flags & 0x80 != 0 {
        pos += 5;
    }
    let argc = *body.get(pos)? as usize;
    pos += 1;
    let mut args = Vec::with_capacity(argc);
    for _ in 0..argc {
        let type_mask = le_u32(body.get(pos..)?)?;
        let filter = *body.get(pos + 4)?;
        let filter_kind = *body.get(pos + 5)?;
        pos += 6;
        args.push(VerbArgSpec {
            type_mask,
            filter,
            filter_kind,
        });
    }
    Some(VerbInfo {
        id,
        name,
        description,
        category,
        head,
        src_kind,
        flags,
        args,
    })
}

/// Encode a c2s type-2 sub-2 verb invocation body.
pub fn encode_verb(
    id: u32,
    src_kind: u8,
    src_ref: u32,
    args: &[VerbArg],
    wide: bool,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(12);
    out.push(0x02);
    out.push(0x00);
    if wide {
        put_le32(&mut out, id);
    } else {
        put_le16(&mut out, id as u16);
    }
    out.push(src_kind);
    put_le32(&mut out, src_ref);
    out.push(args.len().min(u8::MAX as usize) as u8);
    for arg in args.iter().take(u8::MAX as usize) {
        match arg {
            #[cfg(test)]
            VerbArg::Ref { kind, reference } => {
                out.push(0x00);
                out.push(*kind);
                put_le32(&mut out, *reference);
            }
            VerbArg::Number(value) => {
                out.push(0x01);
                out.extend_from_slice(&value.to_le_bytes());
            }
            VerbArg::Text(text) => {
                out.push(0x02);
                out.extend(text.as_bytes().iter().copied().filter(|&b| b != 0));
                out.push(0);
            }
        }
    }
    out
}

pub fn encode_move(dir: u8, wide: bool) -> Option<Vec<u8>> {
    if !matches!(dir, 1 | 2 | 4 | 8 | 5 | 6 | 9 | 10) { return None; }
    let mut body = vec![0, 0, dir, 0, 0];
    if wide { body.extend([0; 2]); }
    body.extend([0xff, 0xff, 0, 0, 0]);
    Some(body)
}

/// Encode a c2s Topic body: strip `byond://`, ensure a leading `?`, and
/// NUL-terminate the href.
pub fn encode_topic(href: &str) -> Vec<u8> {
    let href = href.strip_prefix("byond://").unwrap_or(href);
    let mut out = Vec::with_capacity(href.len() + 2);
    if !href.starts_with('?') {
        out.push(b'?');
    }
    out.extend(href.as_bytes().iter().copied().filter(|&b| b != 0));
    out.push(0);
    out
}

/// A connected, authenticated native session.
pub struct NativeClient {
    reader: TcpStream,
    writer: NativeWriter,
    server_version: u32,
    server_build: u32,
}

impl NativeClient {
    /// Connect, perform the type-1 handshake, derive `K_login`, and send the
    /// caller's credential as a type-26 body.
    ///
    /// `auth` is the raw credential body (a 47-byte guest block or an account
    /// record). It is never logged.
    pub fn connect_and_login(
        address: &str,
        auth: &[u8],
        timeout: Duration,
    ) -> anyhow::Result<Self> {
        if auth.is_empty() {
            bail!("native auth payload is empty");
        }
        let (host, port) = parse_address(address)?;
        let stream = connect_any(&host, port, timeout)
            .with_context(|| format!("connect native upstream {host}:{port}"))?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;

        let mut reader = stream.try_clone().context("clone native socket")?;
        let mut writer = stream;

        let seed = rand::random::<u32>();
        let first_sequence = {
            let value = rand::random::<u16>();
            if value == 0 {
                1
            } else {
                value
            }
        };
        let handshake = Handshake::stock(seed, first_sequence);
        let body = handshake.encode();
        writer
            .write_all(&encode_plain_frame(HANDSHAKE, &body)?)
            .context("send native handshake")?;

        let reply = read_server_frame(&mut reader, None).context("read native handshake reply")?;
        if reply.kind != HANDSHAKE {
            bail!(
                "native handshake reply has type {}, expected 1",
                reply.kind
            );
        }
        let plain = runsub_decrypt(&reply.body, handshake.base_key())
            .map_err(|e| anyhow::anyhow!("native handshake reply did not decrypt: {e}"))?;
        let reply = HandshakeReply::parse(&plain)?;
        let key = login_key(handshake.base_key(), &reply.nonce)
            .context("native handshake reply has no key fold")?;

        let mut sequence = handshake.first_sequence;
        let auth_frame = encode_client_frame(sequence, AUTH, auth, key)?;
        writer
            .write_all(&auth_frame)
            .context("send native authentication")?;
        sequence = next_sequence(sequence);

        reader.set_read_timeout(None)?;
        Ok(Self {
            reader,
            writer: NativeWriter {
                stream: writer,
                key,
                sequence,
                wide: reply.flags[2] & 2 != 0,
            },
            server_version: reply.version,
            server_build: reply.build,
        })
    }

    pub fn server_version(&self) -> (u32, u32) {
        (self.server_version, self.server_build)
    }

    pub fn peer_ip(&self) -> io::Result<std::net::IpAddr> {
        Ok(self.reader.peer_addr()?.ip())
    }

    pub fn wide(&self) -> bool {
        self.writer.wide
    }

    /// Split into a read half and a write half for a session with concurrent
    /// input dispatch.
    pub fn split(self) -> (NativeReader, NativeWriter) {
        let NativeClient { reader, writer, .. } = self;
        let key = writer.key;
        (NativeReader { stream: BufReader::with_capacity(32 * 1024, reader), key }, writer)
    }
}

/// The read half of a live session. `recv` blocks until a whole frame arrives.
pub struct NativeReader {
    stream: BufReader<TcpStream>,
    key: u32,
}

impl NativeReader {
    pub fn recv(&mut self) -> io::Result<Frame> {
        read_server_frame(&mut self.stream, Some(self.key))
    }

    /// Only coalesce a subsequent update when this socket read already
    /// contains the whole next frame. A partial frame must never delay UI.
    pub fn buffered_kind(&self) -> Option<u16> {
        buffered_kind(self.stream.buffer())
    }
}

fn buffered_kind(bytes: &[u8]) -> Option<u16> {
    let word = |start| Some(u16::from_be_bytes(bytes.get(start..start + 2)?.try_into().ok()?));
    let (kind, len) = (word(0)?, word(2)?);
    let (header, kind, len) = if kind == EXTENDED {
        if len != 6 { return None; }
        (10, word(4)?, u32::from_be_bytes(bytes.get(6..10)?.try_into().ok()?) as usize)
    } else {
        (4, kind, usize::from(len))
    };
    (len <= MAX_FRAME && len <= bytes.len().checked_sub(header)?).then_some(kind)
}

/// The write half of a live session. Every frame advances the c2s sequence.
pub struct NativeWriter {
    stream: TcpStream,
    key: u32,
    sequence: u16,
    wide: bool,
}

impl NativeWriter {
    pub fn send(&mut self, kind: u16, body: &[u8]) -> io::Result<()> {
        let frame = encode_client_frame(self.sequence, kind, body, self.key)?;
        self.stream.write_all(&frame)?;
        self.sequence = next_sequence(self.sequence);
        Ok(())
    }

    pub fn send_topic(&mut self, href: &str) -> io::Result<()> {
        self.send(TOPIC, &encode_topic(href))
    }

    pub fn send_move(&mut self, dir: u8) -> io::Result<()> {
        let body = encode_move(dir, self.wide)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid movement direction"))?;
        self.send(CLIENT_CMD, &body)
    }

    /// Wake a blocked reader and end the session.
    pub fn shutdown(&self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

fn parse_address(address: &str) -> anyhow::Result<(String, u16)> {
    let address = address.trim();
    let address = address.strip_prefix("byond://").unwrap_or(address);
    let (host, port) = address
        .rsplit_once(':')
        .ok_or_else(|| anyhow::anyhow!("native upstream '{address}' is not host:port"))?;
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if host.is_empty() {
        bail!("native upstream '{address}' has an empty host");
    }
    let port: u16 = port
        .parse()
        .with_context(|| format!("native upstream '{address}' has an invalid port"))?;
    if port == 0 {
        bail!("native upstream '{address}' uses port 0");
    }
    Ok((host.to_string(), port))
}

fn connect_any(host: &str, port: u16, timeout: Duration) -> io::Result<TcpStream> {
    let addrs: Vec<_> = (host, port).to_socket_addrs()?.collect();
    if addrs.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "native upstream did not resolve",
        ));
    }
    let mut last = None;
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, timeout) {
            Ok(stream) => return Ok(stream),
            Err(error) => last = Some(error),
        }
    }
    Err(last.unwrap_or_else(|| {
        io::Error::new(io::ErrorKind::NotFound, "native upstream did not resolve")
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    fn terminator(word: u32) -> bool {
        ((word.wrapping_add(0x71bd_632f) >> 1) & 0x0200_4000) == 0
    }

    #[test]
    fn coalescing_requires_a_complete_following_frame() {
        let normal = [0, 17, 0, 2, 1, 2];
        for n in 0..normal.len() {
            assert_eq!(buffered_kind(&normal[..n]), None);
        }
        assert_eq!(buffered_kind(&normal), Some(17));
        let extended = [0,160,0,6,0,32,0,0,0,1,42];
        assert_eq!(buffered_kind(&extended[..10]), None);
        assert_eq!(buffered_kind(&extended), Some(32));
    }

    #[test]
    fn handshake_is_22_bytes_and_uses_the_stock_key() {
        let handshake = Handshake::stock(0x1122_3344, 0x1234);
        let body = handshake.encode();
        assert_eq!(body.len(), 22);
        assert_eq!(le_u32(&body[0..4]), Some(516));
        assert_eq!(le_u32(&body[4..8]), Some(276));
        assert_eq!(le_u32(&body[8..12]), Some(0x1122_3344));
        assert_eq!(le_u32(&body[12..16]), Some((1689 << 16) | 0x1234));
        assert_eq!(le_u32(&body[16..20]), Some(0));
        assert_eq!(le_u16(&body[20..22]), Some(0x4100));
        assert_eq!(
            handshake.base_key(),
            0x1122_3344u32
                .wrapping_add(276u32.wrapping_shl(16))
                .wrapping_add(516)
        );
    }

    #[test]
    fn handshake_reply_parses_and_folds_the_key() {
        let base = 0x0102_0304u32;
        let fold = 0x1122_3344u32;
        let mut plain = Vec::new();
        plain.extend_from_slice(&516u32.to_le_bytes());
        plain.extend_from_slice(&490u32.to_le_bytes());
        plain.extend_from_slice(&[1, 1, 1]);
        plain.extend_from_slice(&0x71bd_632fu32.wrapping_neg().to_le_bytes());
        plain.extend_from_slice(&fold.to_le_bytes());
        plain.extend_from_slice(&0u32.to_le_bytes());
        let reply = HandshakeReply::parse(&plain).unwrap();
        assert_eq!(reply.version, 516);
        assert_eq!(reply.build, 490);
        assert_eq!(reply.flags, [1, 1, 1]);
        assert_eq!(reply.nonce.len(), 12);
        assert_eq!(login_key(base, &reply.nonce), Some(base.wrapping_add(fold)));
        assert!(HandshakeReply::parse(&plain[..10]).is_err());
    }

    #[test]
    fn extended_server_frames_are_read_and_decrypted() {
        let key = 0x7654_3210u32;
        let body = vec![0x5a; 70_000];
        let payload = runsub_encrypt(&body, key);
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&EXTENDED.to_be_bytes());
        bytes.extend_from_slice(&6u16.to_be_bytes());
        bytes.extend_from_slice(&200u16.to_be_bytes());
        bytes.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        bytes.extend_from_slice(&payload);
        let frame = read_server_frame(&mut bytes.as_slice(), Some(key)).unwrap();
        assert_eq!(frame.kind, 200);
        assert_eq!(frame.body, body);
    }

    #[test]
    fn sequence_matches_byond_516() {
        assert_eq!(next_sequence(0xbc7c), 0x77ed);
        assert_eq!(next_sequence(0), 1);
        assert_eq!(next_sequence(1), 0x43d4);
        let mut sequence = 1u16;
        for _ in 0..1000 {
            sequence = next_sequence(sequence);
            assert_ne!(sequence, 0);
        }
    }

    #[test]
    fn fold_uses_the_word_after_the_first_terminator() {
        let base = 0x1234_5678u32;
        let not_a_terminator = 0x4000u32;
        assert!(!terminator(not_a_terminator));
        let pad_terminator = 0x71bd_632fu32.wrapping_neg();
        assert!(terminator(pad_terminator));
        let fold = 0x0bad_f00du32;
        let mut nonce = Vec::new();
        for word in [not_a_terminator, pad_terminator, fold, 0xffff_ffff] {
            nonce.extend_from_slice(&word.to_le_bytes());
        }
        assert_eq!(login_key(base, &nonce), Some(base.wrapping_add(fold)));
    }

    #[test]
    fn fold_without_a_terminator_is_rejected() {
        let base = 0xdead_beefu32;
        let mut nonce = Vec::new();
        for word in [0x4000u32, 0x8000u32] {
            assert!(!terminator(word));
            nonce.extend_from_slice(&word.to_le_bytes());
        }
        assert_eq!(login_key(base, &nonce), None);
        // A terminator in the last word also rejects the handshake.
        let mut last = Vec::new();
        last.extend_from_slice(&0x71bd_632fu32.wrapping_neg().to_le_bytes());
        assert_eq!(login_key(base, &last), None);
    }

    #[test]
    fn frames_roundtrip_short_extended_and_high_bit_keys() {
        let key = 0x9234_5678u32;
        let bodies: Vec<Vec<u8>> = vec![
            Vec::new(),
            b"hello\0world".to_vec(),
            vec![0x5a; 70_000],
        ];
        for body in &bodies {
            let bytes = encode_client_frame(0x1234, 39, body, key).unwrap();
            assert_eq!(bytes[0], 0x12);
            assert_eq!(bytes[1], 0x34);
            let mut pos = 2;
            let kind = u16::from_be_bytes([bytes[pos], bytes[pos + 1]]);
            let mut len = u16::from_be_bytes([bytes[pos + 2], bytes[pos + 3]]) as usize;
            pos += 4;
            if kind == EXTENDED {
                assert!(len >= 6);
                let real_kind = u16::from_be_bytes([bytes[pos], bytes[pos + 1]]);
                len = u32::from_be_bytes([
                    bytes[pos + 2],
                    bytes[pos + 3],
                    bytes[pos + 4],
                    bytes[pos + 5],
                ]) as usize;
                pos += 6;
                assert_eq!(real_kind, 39);
            } else {
                assert_eq!(kind, 39);
            }
            let payload = &bytes[pos..pos + len];
            let plain = runsub_decrypt(payload, key).unwrap();
            assert_eq!(plain, body.as_slice());
        }
    }

    #[test]
    fn server_frames_validate_the_checksum() {
        let key = 0x8123_4567u32;
        for (kind, body) in [
            (39u16, b"READY\n".as_slice()),
            (205u16, b"".as_slice()),
            (14u16, b"\x02\x02\xbe\xa8\x03".as_slice()),
        ] {
            let mut bytes = Vec::new();
            let payload = if body.is_empty() {
                Vec::new()
            } else {
                runsub_encrypt(body, key)
            };
            bytes.extend_from_slice(&kind.to_be_bytes());
            bytes.extend_from_slice(&(payload.len() as u16).to_be_bytes());
            bytes.extend_from_slice(&payload);
            let frame = read_server_frame(&mut bytes.as_slice(), Some(key)).unwrap();
            assert_eq!(frame.kind, kind);
            assert_eq!(frame.body, body);
        }
        let mut damaged = encode_plain_frame(39, &runsub_encrypt(b"READY\n", key)).unwrap();
        let last = damaged.len() - 1;
        damaged[last] ^= 1;
        assert!(read_server_frame(&mut damaged.as_slice(), Some(key)).is_err());
    }


    #[test]
    fn short_and_malformed_extended_frames_are_rejected_by_both_readers() {
        let valid = b"\0\xa0\0\x06\0\x27\0\0\0\x02hi";
        for end in 0..valid.len() {
            assert!(read_server_frame(&mut &valid[..end], None).is_err());
            assert_eq!(buffered_kind(&valid[..end]), None);
        }
        let mut bad = *valid;
        bad[3] = 7;
        assert!(read_server_frame(&mut bad.as_slice(), None).is_err());
        assert_eq!(buffered_kind(&bad), None);
        assert_eq!(buffered_kind(valid), Some(39));
    }

    #[test]
    fn oversized_extended_frames_are_rejected_before_allocation() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&EXTENDED.to_be_bytes());
        bytes.extend_from_slice(&6u16.to_be_bytes());
        bytes.extend_from_slice(&39u16.to_be_bytes());
        bytes.extend_from_slice(&0x7fff_ffffu32.to_be_bytes());
        let error = read_server_frame(&mut bytes.as_slice(), Some(1)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn verbs_parse_and_encode_with_the_stock_layout() {
        let mut body = Vec::new();
        body.extend_from_slice(&7u16.to_le_bytes());
        for text in [
            b"say".as_slice(),
            b"Say something".as_slice(),
            b"IC".as_slice(),
        ] {
            body.extend_from_slice(text);
            body.push(0);
        }
        body.extend_from_slice(&[0, 0x02, 0x00, 1]);
        body.extend_from_slice(&0x0000_0004u32.to_le_bytes());
        body.extend_from_slice(&[0, 0]);
        let verb = parse_verb(&body, false).unwrap();
        assert_eq!(verb.id, 7);
        assert_eq!(verb.name, "say");
        assert_eq!(verb.src_kind, 0x02);
        assert_eq!(verb.args.len(), 1);
        let encoded = encode_verb(verb.id, verb.src_kind, 0, &[VerbArg::Text("hi".into())], false);
        assert_eq!(
            encoded,
            vec![0x02, 0x00, 7, 0, 0x02, 0, 0, 0, 0, 1, 0x02, b'h', b'i', 0]
        );
    }

    #[test]
    fn verb_reference_argument_matches_the_wire() {
        let arg = VerbArg::Ref { kind: 0x02, reference: 0x1234_5678 };
        let encoded = encode_verb(7, 2, 0, &[arg], false);
        assert_eq!(&encoded[10..], [0, 2, 0x78, 0x56, 0x34, 0x12]);
    }

    #[test]
    fn topic_and_move_bodies_match_the_wire() {
        assert_eq!(encode_topic("byond://?src=x"), b"?src=x\0".to_vec());
        assert_eq!(encode_topic("src=x"), b"?src=x\0".to_vec());
        assert_eq!(encode_topic("?a=b"), b"?a=b\0".to_vec());
        assert_eq!(
            encode_move(5, false).unwrap(),
            vec![0, 0, 5, 0, 0, 0xff, 0xff, 0, 0, 0]
        );
        assert_eq!(encode_move(4, true).unwrap(), [0, 0, 4, 0, 0, 0, 0, 255, 255, 0, 0, 0]);
        assert!(encode_move(3, false).is_none());
    }

    #[test]
    fn capture_b_type_17_verbs_decode_with_extended_flags() {
        let raw = include_str!("../../../tests/native/protocol-probe/captures/capture_b.jsonl");
        let mut parsed = Vec::new();
        for line in raw.lines() {
            let val: serde_json::Value = serde_json::from_str(line).unwrap();
            if val["kind"].as_u64() == Some(17) {
                let hx = val["hex"].as_str().unwrap();
                let bytes: Vec<u8> = (0..hx.len()).step_by(2).map(|i| u8::from_str_radix(&hx[i..i + 2], 16).unwrap()).collect();
                parsed.push(parse_verb(&bytes, false).unwrap_or_else(|| panic!("failed to parse {hx}")));
            }
        }
        assert_eq!(parsed.len(), 21);
        let vis_inst = parsed.iter().find(|v| v.name == "Vis Inst").unwrap();
        assert_eq!(vis_inst.flags, 0x80);
        assert!(vis_inst.args.is_empty());
        let key_up = parsed.iter().find(|v| v.name == "keyUp").unwrap();
        assert_eq!(key_up.flags, 0x80);
        assert_eq!(key_up.args.len(), 5);
        assert_eq!(key_up.args[0].type_mask, 0x04);
        assert_eq!(key_up.args[1].type_mask, 0x08);
        assert_eq!(parsed.iter().find(|v| v.name == "No Popup").unwrap().flags, 0x44);
        assert_eq!(parsed.iter().find(|v| v.name == "Hid NoPopup").unwrap().flags, 0x45);
        let ctx_atom = parsed.iter().find(|v| v.name == "Ctx Atom").unwrap();
        assert_eq!((ctx_atom.args[0].type_mask, ctx_atom.args[0].filter, ctx_atom.args[0].filter_kind), (0x0123, 0x7f, 0x10));
        let mob_act = parsed.iter().find(|v| v.name == "Mob Action").unwrap();
        assert_eq!((mob_act.description.as_str(), mob_act.category.as_str(), mob_act.args.len()), ("Mob test", "IC", 2));
    }
}
