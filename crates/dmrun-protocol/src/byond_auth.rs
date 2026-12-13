//! BYOND 516 authentication (`0x001a` credential parsing/encoding) and
//! live Hub certificate verification/issuance (`hub.byond.com:6001`).
//!
//! Secret credential material (passwords, password hashes, and raw auth blobs)
//! must never be logged or included in error messages.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::byond::{runsub_decrypt, runsub_encrypt};

const BLOB_KEY: &[u8] = b"<|3^\nq\r[";
const DEFAULT_HUB_ADDR: &str = "hub.byond.com:6001";
const HUB_PROTOCOL_VERSION: u32 = 516;
const HUB_CLIENT_BUILD: u16 = 1689;

const HUB_MSG_VERSION: u16 = 0x007b;
const HUB_MSG_HELLO: u16 = 0x0042;
const HUB_MSG_ACK: u16 = 0x00db;
const HUB_MSG_CERT_REQUEST: u16 = 0x001c;
const HUB_MSG_CERT_VERIFY: u16 = 0x0048;
const HUB_MSG_RESULT: u16 = 0x0043;

/// Identity and hardware fingerprint claimed in a `C>S 0x001a` packet.
/// The native session records Hub approval separately after the certificate exchange.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedAuth {
    pub key: String,
    pub ckey: String,
    pub key_id: u32,
    pub hwid_hex: String,
    pub computer_id: String,
    pub is_guest: bool,
}

impl ParsedAuth {
    /// Fallback anonymous Guest identity for legacy loopback-only test fixtures
    /// that do not construct a stock BYOND 516 `0x001a` record.
    pub fn anonymous_guest() -> Self {
        Self {
            key: String::new(),
            ckey: String::new(),
            key_id: 0,
            hwid_hex: String::new(),
            computer_id: String::new(),
            is_guest: true,
        }
    }
}

/// Result of a live BYOND Hub certificate check (`0x0048` -> `0x0043`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubVerifyResult {
    /// Approved by BYOND Hub, carrying the session re-keying certificate hex string
    /// (prefix before `;` in the `0x0043` payload, empty if the Hub returned none).
    Approved(String),
    HubBanned(String),
    Rejected(String),
}

/// Compute BYOND 516's post-certificate (`0x0036`) RUNSUB re-keying offset
/// from the Hub-supplied certificate hex string (`<len_u8_hex><payload_hex>`).
///
/// Matches stock `libbyond.so`: reads 1-byte hex block count `n`, validates
/// `cert.len() >= 2 + n * 8`, then extracts 8 hex nibbles indexed by
/// `(((key >> shift) & 0xff) * (n * 8)) / 256` for `shift in 0, 4, ..., 28`.
pub fn cert_key_offset(cert: &str, key: u32) -> u32 {
    let bytes = cert.as_bytes();
    if bytes.len() <= 2 {
        return key;
    }
    let trimmed = cert.trim_start();
    let prefix: String = trimmed
        .chars()
        .take(2)
        .take_while(|c| c.is_ascii_hexdigit())
        .collect();
    let Ok(blocks) = u32::from_str_radix(&prefix, 16) else {
        return key;
    };
    let span = blocks << 3;
    if (span as usize) + 2 > bytes.len() {
        return key;
    }
    let scale = span as f32;
    let mut acc = 0u32;
    for i in 0..8u32 {
        let shift = i * 4;
        let byte = (key >> shift) & 0xff;
        let idx = ((byte as f32) * scale * 0.00390625f32) as usize;
        let nib = bytes
            .get(2 + idx)
            .and_then(|&b| (b as char).to_digit(16))
            .unwrap_or(0);
        acc |= nib << shift;
    }
    acc
}

/// Derive the new RUNSUB session key immediately after `S>C 0x0036` (`CERT_REPLY`).
///
/// When the Hub returns a non-empty certificate string, both stock DreamDaemon 516
/// and DreamSeeker 516 advance the session key via
/// `old_key.wrapping_add(cert_key_offset(cert, old_key))` (substituting
/// `0x72eb_a290` if the sum wraps to zero).
pub fn rekey_after_cert(old_key: u32, cert: &str) -> u32 {
    if cert.is_empty() {
        return old_key;
    }
    let next = old_key.wrapping_add(cert_key_offset(cert, old_key));
    if next == 0 {
        0x72eb_a290
    } else {
        next
    }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// BYOND's non-standard MSB-first CRC32 (init `0xffffffff`, poly `0x000000af`,
/// no final XOR), used for `client.computer_id` and Guest auth tail checks.
pub fn byond_crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= u32::from(b) << 24;
        for _ in 0..8 {
            if crc & 0x8000_0000 != 0 {
                crc = (crc << 1) ^ 0x0000_00af;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

fn blob_pass_encrypt(buf: &mut [u8], key: &[u8]) {
    if key.is_empty() {
        return;
    }
    let mut sum = 0u8;
    let mut k = 0usize;
    for i in (0..buf.len()).rev() {
        sum = sum.wrapping_add(buf[i]);
        buf[i] = sum.wrapping_add(key[k]);
        k += 1;
        if k == key.len() {
            k = 0;
        }
    }
}

fn blob_pass_decrypt(buf: &mut [u8], key: &[u8]) {
    if key.is_empty() {
        return;
    }
    let mut sum = 0u8;
    let mut k = 0usize;
    for i in (0..buf.len()).rev() {
        let b = buf[i].wrapping_sub(sum).wrapping_sub(key[k]);
        buf[i] = b;
        sum = sum.wrapping_add(b);
        k += 1;
        if k == key.len() {
            k = 0;
        }
    }
}

/// Encrypt an inner `0x001a` key record with `world.key` (when non-empty) and
/// BYOND's static primary key.
pub fn blob_encrypt(buf: &mut [u8], world_key: &str) {
    if !world_key.is_empty() {
        blob_pass_encrypt(buf, world_key.as_bytes());
    }
    blob_pass_encrypt(buf, BLOB_KEY);
}

/// Decrypt an inner `0x001a` key record using BYOND's static primary key and
/// `world.key` (when non-empty).
pub fn blob_decrypt(buf: &mut [u8], world_key: &str) {
    blob_pass_decrypt(buf, BLOB_KEY);
    if !world_key.is_empty() {
        blob_pass_decrypt(buf, world_key.as_bytes());
    }
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Decode a stock BYOND 516 `C>S 0x001a` authentication packet body.
pub fn parse_auth_packet(body: &[u8], world_key: &str) -> io::Result<ParsedAuth> {
    if !(16..=4096).contains(&body.len()) {
        return Err(invalid("invalid auth packet length"));
    }
    let origin_end = body
        .iter()
        .position(|&b| b == 0)
        .ok_or_else(|| invalid("missing auth origin terminator"))?;
    if origin_end + 1 >= body.len() || body[origin_end + 1] != 0 {
        return Err(invalid("missing auth blob separator"));
    }
    let blob_start = origin_end + 2;

    let tag = body[body.len() - 6];
    let tail_len = match tag {
        0 => 6usize,
        1..=5 => 12usize,
        t => usize::from(t) + 6,
    };
    if body.len() < blob_start + tail_len + 8 {
        return Err(invalid("truncated auth blob or tail"));
    }
    let blob_end = body.len() - tail_len;

    let mut blob = body[blob_start..blob_end].to_vec();
    blob_decrypt(&mut blob, world_key);
    let key_len = usize::from(blob[0]);
    if key_len < 2 || blob.len() != key_len + 7 || blob[key_len] != 0 {
        return Err(invalid("invalid decrypted auth record length"));
    }

    let xor_csum = blob[..blob.len() - 2].iter().fold(0u8, |a, &b| a ^ b);
    let sum_csum = blob[..blob.len() - 1]
        .iter()
        .fold(0u8, |a, &b| a.wrapping_add(b));
    if xor_csum != blob[blob.len() - 2] || sum_csum != blob[blob.len() - 1] {
        return Err(invalid("auth record checksum mismatch"));
    }

    let raw_slice = &blob[1..key_len];
    if raw_slice.contains(&0) {
        return Err(invalid("interior NUL in auth key"));
    }
    let raw_str = std::str::from_utf8(raw_slice).map_err(|_| invalid("non-UTF8 auth key"))?;
    let raw_key = raw_str.split('|').next().unwrap_or("");
    if raw_key.is_empty() {
        return Err(invalid("empty auth key"));
    }

    let tail = &body[blob_end..];
    if tail[0] != 0 {
        return Err(invalid("invalid auth tail marker"));
    }
    let key_id = u32::from_le_bytes(tail[1..5].try_into().unwrap());
    let (hwid_hex, computer_id) = if tail_len > 21 {
        let hex = hex_lower(&tail[6..22]);
        let cid = byond_crc32(hex.as_bytes()).to_string();
        (hex, cid)
    } else {
        (String::new(), String::new())
    };

    let is_guest = raw_key.eq_ignore_ascii_case("Guest")
        || raw_key
            .strip_prefix("Guest-")
            .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()));
    if is_guest {
        if tail_len < 32 || hwid_hex.is_empty() {
            return Err(invalid("guest auth missing hardware proof"));
        }
        let guest_crc = u32::from_le_bytes(tail[22..26].try_into().unwrap());
        let expected_crc = byond_crc32(format!("Guest{hwid_hex}").as_bytes());
        if guest_crc != expected_crc {
            return Err(invalid("guest hardware checksum mismatch"));
        }
        let key = format!("Guest-{computer_id}");
        let ckey = dmrun_core::keys::ckey(&key);
        Ok(ParsedAuth {
            key,
            ckey,
            key_id,
            hwid_hex,
            computer_id,
            is_guest: true,
        })
    } else {
        let key = raw_key.to_owned();
        let ckey = dmrun_core::keys::ckey(&key);
        if ckey.is_empty() {
            return Err(invalid("named auth produced empty ckey"));
        }
        Ok(ParsedAuth {
            key,
            ckey,
            key_id,
            hwid_hex,
            computer_id,
            is_guest: false,
        })
    }
}

fn build_auth_blob(key: &str, world_key: &str) -> io::Result<Vec<u8>> {
    let bytes = key.as_bytes();
    if bytes.is_empty() || bytes.len() > 240 || bytes.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid auth key length or NUL",
        ));
    }
    let key_len = (bytes.len() + 1) as u8;
    let mut blob = Vec::with_capacity(usize::from(key_len) + 7);
    blob.push(key_len);
    blob.extend_from_slice(bytes);
    blob.push(0);
    blob.extend_from_slice(&[0u8; 4]);
    let xor_csum = blob.iter().fold(0u8, |a, &b| a ^ b);
    blob.push(xor_csum);
    let sum_csum = blob.iter().fold(0u8, |a, &b| a.wrapping_add(b));
    blob.push(sum_csum);
    blob_encrypt(&mut blob, world_key);
    Ok(blob)
}

/// Encode a 47-byte stock BYOND 516 Guest `0x001a` credential packet.
pub fn encode_guest_auth(hwid: [u8; 16]) -> Vec<u8> {
    let blob = build_auth_blob("Guest", "").expect("static Guest fits in auth blob");
    let hwid_hex = hex_lower(&hwid);
    let guest_crc = byond_crc32(format!("Guest{hwid_hex}").as_bytes());
    let mut out = Vec::with_capacity(47);
    out.extend_from_slice(&[0u8, 0u8]);
    out.extend_from_slice(&blob);
    out.push(0);
    out.extend_from_slice(&0u32.to_le_bytes());
    out.push(0);
    out.extend_from_slice(&hwid);
    out.extend_from_slice(&guest_crc.to_le_bytes());
    out.push(0x1a);
    out.extend_from_slice(&0u32.to_le_bytes());
    out.push(0);
    debug_assert_eq!(out.len(), 47);
    out
}

/// Encode a BYOND 516 named-account `0x001a` credential packet (`tag = 0x16`).
pub fn encode_named_auth(
    key: &str,
    key_id: u32,
    hwid: [u8; 16],
    world_key: &str,
) -> io::Result<Vec<u8>> {
    let blob = build_auth_blob(key, world_key)?;
    let mut out = Vec::with_capacity(2 + blob.len() + 28);
    out.extend_from_slice(&[0u8, 0u8]);
    out.extend_from_slice(&blob);
    out.push(0);
    out.extend_from_slice(&key_id.to_le_bytes());
    out.push(0);
    out.extend_from_slice(&hwid);
    out.push(0x16);
    out.extend_from_slice(&0u32.to_le_bytes());
    out.push(0);
    Ok(out)
}

fn hub_addr() -> String {
    dmrun_core::settings::env_var("DMRUN_BYOND_HUB_ADDR")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_HUB_ADDR.to_owned())
}

fn write_hub_frame(stream: &mut impl Write, kind: u16, body: &[u8]) -> io::Result<()> {
    let len = u16::try_from(body.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "Hub frame too large"))?;
    let mut out = Vec::with_capacity(4 + body.len());
    out.extend_from_slice(&kind.to_be_bytes());
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(body);
    stream.write_all(&out)?;
    stream.flush()
}

fn read_hub_frame(stream: &mut impl Read) -> io::Result<(u16, Vec<u8>)> {
    let mut header = [0u8; 4];
    stream.read_exact(&mut header)?;
    let kind = u16::from_be_bytes([header[0], header[1]]);
    let len = u16::from_be_bytes([header[2], header[3]]) as usize;
    Ok((kind, crate::byond::read_body(stream, len)?))
}

fn push_cstring(out: &mut Vec<u8>, s: &str) {
    out.extend(s.as_bytes().iter().copied().filter(|&b| b != 0));
    out.push(0);
}

fn connect_hub(addr: &str, timeout: Duration) -> io::Result<(TcpStream, u32)> {
    let addrs: Vec<SocketAddr> = addr.to_socket_addrs()?.collect();
    let mut last = None;
    let mut stream = None;
    for candidate in addrs {
        match TcpStream::connect_timeout(&candidate, timeout) {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(e) => last = Some(e),
        }
    }
    let mut stream = stream.ok_or_else(|| {
        last.unwrap_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Hub address did not resolve"))
    })?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;

    let unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as u32)
        .unwrap_or(0);
    let mut hello = [0u8; 8];
    hello[0..4].copy_from_slice(&HUB_PROTOCOL_VERSION.to_le_bytes());
    hello[4..8].copy_from_slice(&unix_secs.to_le_bytes());
    write_hub_frame(&mut stream, HUB_MSG_VERSION, &hello)?;

    let (kind, body) = read_hub_frame(&mut stream)?;
    if kind != HUB_MSG_HELLO || body.len() < 20 {
        return Err(invalid("unexpected BYOND Hub hello reply"));
    }
    let hub_key = u32::from_le_bytes(body[12..16].try_into().unwrap());

    let mut ack = [0u8; 9];
    ack[0..2].copy_from_slice(&2u16.to_le_bytes());
    ack[2..4].copy_from_slice(&1u16.to_le_bytes());
    ack[4..6].copy_from_slice(&(HUB_PROTOCOL_VERSION as u16).to_le_bytes());
    ack[6..8].copy_from_slice(&HUB_CLIENT_BUILD.to_le_bytes());
    ack[8] = 0;
    write_hub_frame(&mut stream, HUB_MSG_ACK, &ack)?;

    Ok((stream, hub_key))
}

fn hub_read_result(stream: &mut TcpStream, hub_key: u32) -> io::Result<(u8, String)> {
    for _ in 0..4 {
        let (kind, body) = read_hub_frame(stream)?;
        if kind == HUB_MSG_ACK {
            continue;
        }
        if kind != HUB_MSG_RESULT {
            return Err(invalid("unexpected BYOND Hub response frame"));
        }
        let plain = runsub_decrypt(&body, hub_key)?;
        if plain.is_empty() {
            return Err(invalid("empty BYOND Hub result"));
        }
        let status = plain[0];
        let msg_bytes = plain[1..].split(|&b| b == 0).next().unwrap_or(&[]);
        let msg = String::from_utf8_lossy(msg_bytes).into_owned();
        return Ok((status, msg));
    }
    Err(invalid("BYOND Hub sent too many control ACKs"))
}

/// Verify a client's Hub certificate against the configured BYOND Hub.
pub fn verify_certificate(
    key_id: u32,
    cert_id: u32,
    ckey: &str,
    client_ip: &str,
    hwid_hex: &str,
    world_hub: &str,
    world_hub_password: &str,
    timeout: Duration,
) -> io::Result<HubVerifyResult> {
    verify_certificate_at(
        &hub_addr(),
        key_id,
        cert_id,
        ckey,
        client_ip,
        hwid_hex,
        world_hub,
        world_hub_password,
        timeout,
    )
}

pub fn verify_certificate_at(
    addr: &str,
    key_id: u32,
    cert_id: u32,
    ckey: &str,
    client_ip: &str,
    hwid_hex: &str,
    world_hub: &str,
    world_hub_password: &str,
    timeout: Duration,
) -> io::Result<HubVerifyResult> {
    let (mut stream, hub_key) = connect_hub(addr, timeout)?;
    let mut plain = Vec::with_capacity(
        16 + ckey.len() + client_ip.len() + hwid_hex.len() + world_hub.len() + world_hub_password.len(),
    );
    plain.extend_from_slice(&key_id.to_le_bytes());
    plain.extend_from_slice(&cert_id.to_le_bytes());
    push_cstring(&mut plain, ckey);
    push_cstring(&mut plain, client_ip);
    push_cstring(&mut plain, hwid_hex);
    push_cstring(&mut plain, world_hub);
    push_cstring(&mut plain, world_hub_password);
    plain.push(0);
    let encrypted = runsub_encrypt(&plain, hub_key);
    write_hub_frame(&mut stream, HUB_MSG_CERT_VERIFY, &encrypted)?;

    let (status, msg) = hub_read_result(&mut stream, hub_key)?;
    if status > 0 {
        // Hub 0x0043 approval payload is `<cert_hex>[;meta...]`.
        let cert = msg.split(';').next().unwrap_or("").trim().to_owned();
        Ok(HubVerifyResult::Approved(cert))
    } else if let Some(reason) = msg.strip_prefix("Banned by hub;") {
        Ok(HubVerifyResult::HubBanned(reason.trim().to_owned()))
    } else {
        Ok(HubVerifyResult::Rejected(msg))
    }
}

/// Request a short-lived certificate from the BYOND Hub for a client session.
pub fn request_certificate(
    key_id: u32,
    password_hash: &str,
    timeout: Duration,
) -> io::Result<u32> {
    request_certificate_at(&hub_addr(), key_id, password_hash, timeout)
}

pub fn request_certificate_at(
    addr: &str,
    key_id: u32,
    password_hash: &str,
    timeout: Duration,
) -> io::Result<u32> {
    let (mut stream, hub_key) = connect_hub(addr, timeout)?;
    let mut plain = Vec::with_capacity(5 + password_hash.len());
    plain.extend_from_slice(&key_id.to_le_bytes());
    push_cstring(&mut plain, password_hash);
    let encrypted = runsub_encrypt(&plain, hub_key);
    write_hub_frame(&mut stream, HUB_MSG_CERT_REQUEST, &encrypted)?;

    let (status, msg) = hub_read_result(&mut stream, hub_key)?;
    if status == 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            if msg.is_empty() {
                "BYOND Hub denied certificate request".to_owned()
            } else {
                msg
            },
        ));
    }
    u32::from_str_radix(msg.trim(), 16).map_err(|_| invalid("invalid Hub certificate id"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn guest_auth_round_trip_is_47_bytes_and_validates_crc() {
        let hwid = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
        let pkt = encode_guest_auth(hwid);
        assert_eq!(pkt.len(), 47);

        let parsed = parse_auth_packet(&pkt, "").unwrap();
        assert!(parsed.is_guest);
        assert_eq!(parsed.key_id, 0);
        assert_eq!(parsed.hwid_hex, "000102030405060708090a0b0c0d0e0f");
        assert_eq!(parsed.computer_id, byond_crc32(parsed.hwid_hex.as_bytes()).to_string());
        assert_eq!(parsed.key, format!("Guest-{}", parsed.computer_id));
        assert_eq!(parsed.ckey, dmrun_core::keys::ckey(&parsed.key));

        let mut tampered = pkt.clone();
        tampered[40] ^= 0x01; // guest CRC field
        assert!(parse_auth_packet(&tampered, "").is_err());
    }


    #[test]
    fn auth_rejects_empty_truncated_corrupt_and_oversized_packets() {
        let mut packet = encode_guest_auth([0x25; 16]);
        for end in [0, 1, 15, 16, 23, packet.len() - 1] {
            assert!(parse_auth_packet(&packet[..end], "").is_err());
        }
        packet[6] ^= 1;
        assert!(parse_auth_packet(&packet, "").is_err());
        assert!(parse_auth_packet(&[0; 4097], "").is_err());
        assert!(read_hub_frame(&mut b"\0\x1a\0\x02x".as_slice()).is_err());
    }

    #[test]
    fn named_auth_round_trip_supports_world_key_and_pipe_suffix() {
        let hwid = [0xaa; 16];
        for world_key in ["", "secret-world-key"] {
            let pkt = encode_named_auth("AliceTest|extra", 0x1234_5678, hwid, world_key).unwrap();
            let parsed = parse_auth_packet(&pkt, world_key).unwrap();
            assert!(!parsed.is_guest);
            assert_eq!(parsed.key, "AliceTest");
            assert_eq!(parsed.ckey, "alicetest");
            assert_eq!(parsed.key_id, 0x1234_5678);
            assert_eq!(parsed.hwid_hex, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
            assert_eq!(parsed.computer_id, byond_crc32(parsed.hwid_hex.as_bytes()).to_string());
            if !world_key.is_empty() {
                assert!(parse_auth_packet(&pkt, "").is_err());
            }
        }
        let mut bad_csum = encode_named_auth("AliceTest", 7, hwid, "").unwrap();
        bad_csum[4] ^= 0xff;
        assert!(parse_auth_packet(&bad_csum, "").is_err());
    }

    fn spawn_mock_hub(reply_status: u8, reply_msg: &'static str, send_ack: bool, expected_kind: u16) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let (kind, body) = read_hub_frame(&mut sock).unwrap();
            assert_eq!(kind, HUB_MSG_VERSION);
            assert_eq!(u32::from_le_bytes(body[0..4].try_into().unwrap()), HUB_PROTOCOL_VERSION);

            let hub_key = 0x9182_7364u32;
            let mut hello = [0u8; 20];
            hello[12..16].copy_from_slice(&hub_key.to_le_bytes());
            write_hub_frame(&mut sock, HUB_MSG_HELLO, &hello).unwrap();

            let (kind, body) = read_hub_frame(&mut sock).unwrap();
            assert_eq!(kind, HUB_MSG_ACK);
            assert_eq!(body.len(), 9);

            let (kind, body) = read_hub_frame(&mut sock).unwrap();
            assert_eq!(kind, expected_kind);
            let _plain = runsub_decrypt(&body, hub_key).unwrap();

            if send_ack {
                write_hub_frame(&mut sock, HUB_MSG_ACK, &[]).unwrap();
            }
            let mut resp = Vec::with_capacity(2 + reply_msg.len());
            resp.push(reply_status);
            resp.extend_from_slice(reply_msg.as_bytes());
            resp.push(0);
            write_hub_frame(&mut sock, HUB_MSG_RESULT, &runsub_encrypt(&resp, hub_key)).unwrap();
        });
        addr
    }

    #[test]
    fn mock_hub_verify_and_request_certificate_handle_all_outcomes() {
        let timeout = Duration::from_secs(2);

        let approved_addr = spawn_mock_hub(1, "", true, HUB_MSG_CERT_VERIFY);
        assert_eq!(
            verify_certificate_at(&approved_addr, 42, 0xbeef, "alicetest", "127.0.0.1", "00".repeat(16).as_str(), "", "", timeout).unwrap(),
            HubVerifyResult::Approved(String::new())
        );

        let approved_cert_addr = spawn_mock_hub(
            1,
            "0101234567;gender=neuter&pp=0",
            true,
            HUB_MSG_CERT_VERIFY,
        );
        assert_eq!(
            verify_certificate_at(&approved_cert_addr, 42, 0xbeef, "alicetest", "127.0.0.1", "00".repeat(16).as_str(), "", "", timeout).unwrap(),
            HubVerifyResult::Approved("0101234567".into())
        );

        // Verify post-0x0036 RUNSUB re-keying matches BYOND 516 (`0x46a280`).
        assert_eq!(rekey_after_cert(0x1234_5678, ""), 0x1234_5678);
        // blocks=1 -> span=8; cert payload "01234567":
        // idx(shift) = ((key >> shift) & 0xff) * 8 / 256 = ((key >> shift) & 0xff) >> 5.
        // For key = 0x0000_0000: every byte=0 -> idx=0 -> nibble '0' -> offset=0 -> key stays 0 -> fallback 0x72eb_a290.
        assert_eq!(cert_key_offset("0101234567", 0), 0);
        assert_eq!(rekey_after_cert(0, "0101234567"), 0x72eb_a290);
        // For key = 0xe000_0000:
        // shift=0..16: byte=0 -> idx=0 -> '0'; shift=20: byte=0x00 -> 0; shift=24: byte=0xe0 -> idx=7 -> '7'; shift=28: byte=0x0e -> idx=0 -> '0'.
        let key = 0xe000_0000u32;
        assert_eq!(cert_key_offset("0101234567", key), 0x0700_0000);
        assert_eq!(rekey_after_cert(key, "0101234567"), key.wrapping_add(0x0700_0000));
        // Zero-wrap fallback to 0x72eb_a290.
        assert_eq!(rekey_after_cert(0xffff_ffff, "0111111111"), 0x1111_1110);
        assert_eq!(rekey_after_cert(0xeeee_eeef, "0111111111"), 0x72eb_a290);

        let banned_addr = spawn_mock_hub(0, "Banned by hub; naughty", false, HUB_MSG_CERT_VERIFY);
        assert_eq!(
            verify_certificate_at(&banned_addr, 42, 0xbeef, "alicetest", "127.0.0.1", "00".repeat(16).as_str(), "", "", timeout).unwrap(),
            HubVerifyResult::HubBanned("naughty".into())
        );

        let rejected_addr = spawn_mock_hub(0, "No such certificate.", true, HUB_MSG_CERT_VERIFY);
        assert_eq!(
            verify_certificate_at(&rejected_addr, 42, 0xbeef, "alicetest", "127.0.0.1", "00".repeat(16).as_str(), "", "", timeout).unwrap(),
            HubVerifyResult::Rejected("No such certificate.".into())
        );

        let cert_addr = spawn_mock_hub(1, "00abcdef", true, HUB_MSG_CERT_REQUEST);
        assert_eq!(
            request_certificate_at(&cert_addr, 42, "hash-value", timeout).unwrap(),
            0x00ab_cdef
        );
    }
}
