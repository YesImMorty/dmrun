//! Minimal zero-dependency RFC 4648 base64 encoder and decoder.

use anyhow::{bail, Result};

const ENCODE_TABLE: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Encode raw bytes using standard RFC 4648 base64 with `=` padding.
pub fn encode(input: &[u8]) -> String {
    if input.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let (chunks, remainder) = input.as_chunks::<3>();
    for chunk in chunks {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(chunk[1]) << 8) | u32::from(chunk[2]);
        out.push(ENCODE_TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(ENCODE_TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(ENCODE_TABLE[((n >> 6) & 0x3f) as usize] as char);
        out.push(ENCODE_TABLE[(n & 0x3f) as usize] as char);
    }
    match remainder {
        [a] => {
            let n = u32::from(*a) << 16;
            out.push(ENCODE_TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(ENCODE_TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push('=');
            out.push('=');
        }
        [a, b] => {
            let n = (u32::from(*a) << 16) | (u32::from(*b) << 8);
            out.push(ENCODE_TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(ENCODE_TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push(ENCODE_TABLE[((n >> 6) & 0x3f) as usize] as char);
            out.push('=');
        }
        _ => {}
    }
    out
}

#[inline]
fn decode_val(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Decode standard RFC 4648 base64 (ignoring ASCII whitespace).
/// Rejects malformed characters, invalid padding, and truncated inputs.
pub fn decode(input: &str) -> Result<Vec<u8>> {
    let bytes: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    if !bytes.len().is_multiple_of(4) {
        bail!("invalid base64 length: {}", bytes.len());
    }

    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    let total_quads = bytes.len() / 4;

    for (qi, quad) in bytes.as_chunks::<4>().0.iter().enumerate() {
        let is_last = qi + 1 == total_quads;
        let v0 = decode_val(quad[0])
            .ok_or_else(|| anyhow::anyhow!("invalid base64 byte: 0x{:02x}", quad[0]))?;
        let v1 = decode_val(quad[1])
            .ok_or_else(|| anyhow::anyhow!("invalid base64 byte: 0x{:02x}", quad[1]))?;

        if quad[2] == b'=' {
            if !is_last || quad[3] != b'=' {
                bail!("invalid base64 padding");
            }
            out.push((v0 << 2) | (v1 >> 4));
        } else if quad[3] == b'=' {
            if !is_last {
                bail!("invalid base64 padding");
            }
            let v2 = decode_val(quad[2])
                .ok_or_else(|| anyhow::anyhow!("invalid base64 byte: 0x{:02x}", quad[2]))?;
            out.push((v0 << 2) | (v1 >> 4));
            out.push((v1 << 4) | (v2 >> 2));
        } else {
            let v2 = decode_val(quad[2])
                .ok_or_else(|| anyhow::anyhow!("invalid base64 byte: 0x{:02x}", quad[2]))?;
            let v3 = decode_val(quad[3])
                .ok_or_else(|| anyhow::anyhow!("invalid base64 byte: 0x{:02x}", quad[3]))?;
            out.push((v0 << 2) | (v1 >> 4));
            out.push((v1 << 4) | (v2 >> 2));
            out.push((v2 << 6) | v3);
        }
    }

    Ok(out)
}

/// Decode either raw base64 or a `data:<mime>;base64,<payload>` data URL.
pub fn decode_maybe_data_url(input: &str) -> Result<Vec<u8>> {
    let trimmed = input.trim();
    if let Some(rest) = trimmed.strip_prefix("data:") {
        if let Some((meta, payload)) = rest.split_once(',') {
            if meta.ends_with(";base64") {
                return decode(payload);
            }
        }
    }
    decode(trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc4648_test_vectors() {
        let vectors = [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ];
        for (plain, encoded) in vectors {
            assert_eq!(encode(plain.as_bytes()), encoded);
            assert_eq!(decode(encoded).unwrap(), plain.as_bytes());
        }
    }

    #[test]
    fn handles_binary_data_and_data_urls() {
        let raw: Vec<u8> = (0u8..=255).collect();
        let b64 = encode(&raw);
        assert_eq!(decode(&b64).unwrap(), raw);
        let url = format!("data:image/png;base64,{b64}");
        assert_eq!(decode_maybe_data_url(&url).unwrap(), raw);
        assert!(decode("abc").is_err());
        assert!(decode("ab=c").is_err());
        assert!(decode("!!!!").is_err());
    }
}
