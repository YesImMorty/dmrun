use std::borrow::Cow;
use crate::interp::*;
use crate::text;
use crate::value::*;

const HEX_LUT: &[u8; 16] = b"0123456789abcdef";

const fn build_url_safe_table(full_url: bool) -> [bool; 256] {
    let mut table = [false; 256];
    let mut i = 0usize;
    while i < 256 {
        let b = i as u8;
        let basic = b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.';
        let extra = full_url
            && matches!(
                b,
                b'!' | b'&' | b'*' | b'+' | b',' | b'/' | b':' | b';' | b'=' | b'?' | b'@' | b'~'
            );
        table[i] = basic || extra;
        i += 1;
    }
    table
}

const URL_SAFE_NORMAL: [bool; 256] = build_url_safe_table(false);
const URL_SAFE_FULL: [bool; 256] = build_url_safe_table(true);

#[inline]
fn strip_markers_cow(s: &str) -> Cow<'_, str> {
    let bytes = s.as_bytes();
    // LEGACY_ESCAPE is '\0'; IMPROPER (U+E001) and PROPER (U+E002) both start with 0xEE in UTF-8.
    if !bytes.contains(&0) && !bytes.contains(&0xEE) {
        Cow::Borrowed(s)
    } else {
        Cow::Owned(text::strip_markers(s))
    }
}

#[inline]
fn hex(bytes: &[u8]) -> String {
    let mut out = Vec::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX_LUT[(b >> 4) as usize]);
        out.push(HEX_LUT[(b & 0x0f) as usize]);
    }
    // SAFETY: HEX_LUT contains only ASCII hex digits.
    unsafe { String::from_utf8_unchecked(out) }
}

pub fn hash(alg: &str, data: &[u8]) -> Option<String> {
    use md5::Digest;
    Some(match alg {
        "md5" => hex(&md5::Md5::digest(data)),
        "sha1" => hex(&sha1::Sha1::digest(data)),
        "sha256" => hex(&sha2::Sha256::digest(data)),
        "sha512" => hex(&sha2::Sha512::digest(data)),
        "xxh64" => format!("{:016x}", xxh64(data, 0)),
        "base64" => base64(data),
        "base32_rfc4648" => base32(data, false),
        "base32_rfc4648_pad" => base32(data, true),
        _ => return None,
    })
}

pub fn xxh64(data: &[u8], seed: u64) -> u64 {
    const P1: u64 = 0x9E3779B185EBCA87;
    const P2: u64 = 0xC2B2AE3D27D4EB4F;
    const P3: u64 = 0x165667B19E3779F9;
    const P4: u64 = 0x85EBCA77C2B2AE63;
    const P5: u64 = 0x27D4EB2F165667C5;
    let round = |acc: u64, lane: u64| acc.wrapping_add(lane.wrapping_mul(P2)).rotate_left(31).wrapping_mul(P1);
    let merge = |mut acc: u64, val: u64| {
        acc ^= round(0, val);
        acc.wrapping_mul(P1).wrapping_add(P4)
    };
    let mut i = 0;
    let mut h = if data.len() >= 32 {
        let mut v1 = seed.wrapping_add(P1).wrapping_add(P2);
        let mut v2 = seed.wrapping_add(P2);
        let mut v3 = seed;
        let mut v4 = seed.wrapping_sub(P1);
        while i + 32 <= data.len() {
            let rd = |o: usize| u64::from_le_bytes(data[o..o + 8].try_into().unwrap());
            v1 = round(v1, rd(i));
            v2 = round(v2, rd(i + 8));
            v3 = round(v3, rd(i + 16));
            v4 = round(v4, rd(i + 24));
            i += 32;
        }
        let mut h = v1.rotate_left(1).wrapping_add(v2.rotate_left(7)).wrapping_add(v3.rotate_left(12)).wrapping_add(v4.rotate_left(18));
        for v in [v1, v2, v3, v4] { h = merge(h, v); }
        h
    } else {
        seed.wrapping_add(P5)
    };
    h = h.wrapping_add(data.len() as u64);
    while i + 8 <= data.len() {
        let k = round(0, u64::from_le_bytes(data[i..i + 8].try_into().unwrap()));
        h = (h ^ k).rotate_left(27).wrapping_mul(P1).wrapping_add(P4);
        i += 8;
    }
    while i + 4 <= data.len() {
        let k = u32::from_le_bytes(data[i..i + 4].try_into().unwrap()) as u64;
        h = (h ^ k.wrapping_mul(P1)).rotate_left(23).wrapping_mul(P2).wrapping_add(P3);
        i += 4;
    }
    while i < data.len() {
        h = (h ^ (data[i] as u64).wrapping_mul(P5)).rotate_left(11).wrapping_mul(P1);
        i += 1;
    }
    h ^= h >> 33;
    h = h.wrapping_mul(P2);
    h ^= h >> 29;
    h = h.wrapping_mul(P3);
    h ^ (h >> 32)
}

pub use dmrun_core::encoding::{url_decode, url_encode};


fn hex_pair(pair: &[u8]) -> Option<u8> {
    let &[first, second] = pair else { return None };
    let last = char::from(second).to_digit(16)? as u8;
    match first {
        b'+' | b' ' | b'\t'..=b'\r' => Some(last),
        b'-' => Some(last.wrapping_neg()),
        high => char::from(high).to_digit(16).map(|high| high as u8 * 16 + last),
    }
}

pub(super) fn byond_url_encode(input: &str, full_url: bool) -> String {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let safe = if full_url { &URL_SAFE_FULL } else { &URL_SAFE_NORMAL };
    // JSON payloads expand heavily due to quotes/braces/backslashes; pre-sizing to 1.5x avoids realloc churn.
    let cap = if full_url { len } else { len.saturating_add(len >> 1) };
    let mut out = Vec::with_capacity(cap);
    let mut i = 0;
    let mut run_start = 0;
    while i < len {
        let byte = bytes[i];
        if safe[byte as usize] {
            i += 1;
            continue;
        }
        if full_url
            && byte == b'%'
            && i + 2 < len
            && bytes[i + 1].is_ascii_hexdigit()
            && bytes[i + 2].is_ascii_hexdigit()
        {
            i += 3;
            continue;
        }
        if run_start < i {
            out.extend_from_slice(&bytes[run_start..i]);
        }
        if !full_url && byte == b' ' {
            out.push(b'+');
        } else {
            if !full_url && byte == b'\n' {
                out.extend_from_slice(b"%0d");
            }
            out.extend_from_slice(&[
                b'%',
                HEX_LUT[(byte >> 4) as usize],
                HEX_LUT[(byte & 0x0f) as usize],
            ]);
        }
        i += 1;
        run_start = i;
    }
    if run_start < len {
        out.extend_from_slice(&bytes[run_start..]);
    }
    // SAFETY: `safe` only passes ASCII bytes, and percent-escapes / '+' are pure ASCII.
    unsafe { String::from_utf8_unchecked(out) }
}

pub(super) fn byond_url_decode(input: &str) -> text::Text {
    let bytes = input.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if let Some(byte) = bytes.get(i + 1..i + 3).and_then(hex_pair).filter(|&b| b != 0) {
                decoded.push(byte);
                i += 3;
                if byte == b'\r' && bytes.get(i..i + 3).is_some_and(|next| next.eq_ignore_ascii_case(b"%0a")) {
                    i += 3;
                }
                continue;
            }
        }
        decoded.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }

    text::Text::from_encoded_bytes(&decoded)
}

fn html_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut previous_alphanumeric = false;
    let mut in_url = false;
    for (i, c) in input.char_indices() {
        if matches!(c, '\t'..='\r' | ' ' | '"' | '\'' | '<' | '>' | '(' | ')' | '[' | ']' | '\\') {
            in_url = false;
        } else if c == ':' && previous_alphanumeric && input[i..].starts_with("://") {
            in_url = true;
        }
        previous_alphanumeric = c.is_ascii_alphanumeric();
        match c {
            '&' if !in_url => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&#34;"),
            '\'' => out.push_str("&#39;"),
            text::IMPROPER | text::PROPER => {}
            _ => out.push(c),
        }
    }
    out
}

fn html_entity(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let (radix, digits) = number.strip_prefix('x').map_or((10, number), |digits| (16, digits));
        let digits = digits.trim_start_matches(|c| matches!(c, ' ' | '\t'..='\r'));
        let digits = digits.strip_prefix('+').unwrap_or(digits);
        let digits = if radix == 16 {
            digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")).unwrap_or(digits)
        } else {
            digits
        };
        return match u32::from_str_radix(digits, radix).ok()? {
            code @ (32..=126 | 161..=254) => char::from_u32(code),
            160 => Some(' '),
            255 => Some(text::LEGACY_ESCAPE),
            _ => None,
        };
    }
    Some(match name {
        "AElig" => '\u{c6}',
        "Aacute" => '\u{c1}',
        "Acirc" => '\u{c2}',
        "Agrave" => '\u{c0}',
        "Aring" => '\u{c5}',
        "Atilde" => '\u{c3}',
        "Auml" => '\u{c4}',
        "Ccedil" => '\u{c7}',
        "Eacute" => '\u{c9}',
        "Ecirc" => '\u{ca}',
        "Egrave" => '\u{c8}',
        "Euml" => '\u{cb}',
        "Iacute" => '\u{cd}',
        "Icirc" => '\u{ce}',
        "Igrave" => '\u{cc}',
        "Iuml" => '\u{cf}',
        "Ntilde" => '\u{d1}',
        "Oacute" => '\u{d3}',
        "Ocirc" => '\u{d4}',
        "Ograve" => '\u{d2}',
        "Oslash" => '\u{d8}',
        "Otilde" => '\u{d5}',
        "Ouml" => '\u{d6}',
        "THORN" => '\u{de}',
        "Uacute" => '\u{da}',
        "Ucirc" => '\u{db}',
        "Ugrave" => '\u{d9}',
        "Uuml" => '\u{dc}',
        "Yacute" => '\u{dd}',
        "aacute" => '\u{e1}',
        "acirc" => '\u{e2}',
        "agrave" => '\u{e0}',
        "amp" => '\u{26}',
        "apos" => '\u{27}',
        "aring" => '\u{e5}',
        "atilde" => '\u{e3}',
        "auml" => '\u{e6}',
        "ccedil" => '\u{e7}',
        "cent" => '\u{a2}',
        "copy" => '\u{a9}',
        "curren" => '\u{a4}',
        "deg" => '\u{b0}',
        "divide" => '\u{f7}',
        "eacute" => '\u{e9}',
        "ecirc" => '\u{ea}',
        "egrave" => '\u{e8}',
        "eth" => '\u{f0}',
        "euml" => '\u{eb}',
        "gt" => '\u{3e}',
        "iacute" => '\u{ed}',
        "icirc" => '\u{ee}',
        "iexcl" => '\u{a1}',
        "igrave" => '\u{ec}',
        "iquest" => '\u{bf}',
        "iuml" => '\u{ef}',
        "laquo" => '\u{ab}',
        "lt" => '\u{3c}',
        "micro" => '\u{b5}',
        "middot" => '\u{b7}',
        "nbsp" => '\u{20}',
        "ntilde" => '\u{f1}',
        "oacute" => '\u{f3}',
        "ocirc" => '\u{f4}',
        "ograve" => '\u{f2}',
        "oslash" => '\u{f8}',
        "otilde" => '\u{f5}',
        "ouml" => '\u{f6}',
        "para" => '\u{b6}',
        "plusmn" => '\u{b1}',
        "pound" => '\u{a3}',
        "quot" => '\u{22}',
        "raquo" => '\u{bb}',
        "reg" => '\u{ae}',
        "sect" => '\u{a7}',
        "szlig" => '\u{df}',
        "thorn" => '\u{fe}',
        "times" => '\u{d7}',
        "uacute" => '\u{fa}',
        "ucirc" => '\u{fb}',
        "ugrave" => '\u{f9}',
        "uuml" => '\u{fc}',
        "yacute" => '\u{fd}',
        "yen" => '\u{a5}',
        "yuml" => text::LEGACY_ESCAPE,
        _ => return None,
    })
}

fn html_decode(mut input: &str) -> text::Text {
    let mut out = Vec::with_capacity(input.len());
    while let Some((before, rest)) = input.split_once('&') {
        out.extend_from_slice(before.as_bytes());
        input = rest;
        if let Some(end) = rest.find([';', '&']).filter(|&end| rest.as_bytes()[end] == b';') {
            if let Some(c) = html_entity(&rest[..end]) {
                if c == text::LEGACY_ESCAPE {
                    out.push(255);
                } else {
                    out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                }
                input = &rest[end + 1..];
                continue;
            }
        }
        out.push(b'&');
    }
    out.extend_from_slice(input.as_bytes());
    text::Text::from_encoded_bytes(&out)
}

impl Vm {
    pub fn json_encode(&self, v: &Value) -> serde_json::Value {
        use serde_json::Value as J;
        match v {
            Value::Null => J::Null,
            Value::Num(n) => {
                if n.fract() == 0.0 && n.abs() < 1e15 {
                    J::from(*n as i64)
                } else {
                    serde_json::Number::from_f64(*n as f64).map(J::Number).unwrap_or(J::Null)
                }
            }
            Value::Text(t) => J::String(text::strip_markers(&t.flat())),
            Value::List(l) => {
                if l.borrow().contents_of().is_some() {
                    J::Array(self.list_items_vec(l).iter().map(|x| self.json_encode(x)).collect())
                } else {
                    let backing = self.resolve_args_list(l);
                    let l = backing.as_ref().unwrap_or(l);
                    let l = l.borrow();
                    let is_assoc = l.alist || l.items.iter().any(|k| l.assoc.contains_key(&k.key()));
                    if is_assoc {
                        let mut m = serde_json::Map::new();
                        let ordered;
                        let items: &[Value] = if l.alist {
                            ordered = l.iter_order();
                            &ordered
                        } else {
                            &l.items
                        };
                        for k in items {
                            let v = l.assoc.get(&k.key()).cloned().unwrap_or(Value::Null);
                            m.insert(self.flat(k).to_string(), self.json_encode(&v));
                        }
                        J::Object(m)
                    } else {
                        J::Array(l.items.iter().map(|x| self.json_encode(x)).collect())
                    }
                }
            }
            other => J::String(self.flat(other).to_string()),
        }
    }

    #[inline]
    pub(crate) fn native_hash(&self, alg: &str, a: &[Value]) -> Value {
        let digest = match a.first() {
            None | Some(Value::Null) => return Value::Null,
            Some(Value::Text(t)) => hash(alg, t.as_str().as_bytes()),
            Some(Value::Resource(p)) => match self.read_resource(p) {
                Ok(b) => hash(alg, &b),
                Err(_) => return Value::Null,
            },
            Some(other) => {
                let flat = self.flat(other);
                hash(alg, flat.as_bytes())
            }
        };
        Value::str(&digest.unwrap())
    }

    pub(crate) fn ext_json(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "json_encode" => {
                let pretty = super::util::num(a, 1, 0.0) as i32 & 1 != 0;
                let val = a.first().unwrap_or(&Value::Null);
                Value::str(&super::json::encode(self, val, pretty))
            }
            "json_decode" => {
                let input = match a.first() {
                    Some(Value::Text(text)) => text.as_str(),
                    _ => "",
                };
                super::json::decode(input, super::util::num(a, 1, 2.0) as i32)?
            }
            "md5" | "sha1" => self.native_hash(name, a),
            _ => return Ok(None),
        }))
    }

    pub(crate) fn ext_url(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "url_encode" => {
                let full_url = super::util::num(a, 1, 0.0) != 0.0;
                let owned;
                let raw: &str = match a.first() {
                    Some(Value::Text(t)) => t.as_str(),
                    Some(Value::Null) | None => "",
                    Some(other) => {
                        owned = self.flat(other);
                        &owned
                    }
                };
                let stripped = strip_markers_cow(raw);
                Value::str(&byond_url_encode(&stripped, full_url))
            }
            "url_decode" => match a.first() {
                Some(Value::Text(text)) => Value::Text(byond_url_decode(text.as_str())),
                _ => Value::str(""),
            },
            "html_encode" => {
                let owned;
                let raw: &str = match a.first() {
                    Some(Value::Text(t)) => t.as_str(),
                    Some(Value::Null) | None => "",
                    Some(other) => {
                        owned = self.flat(other);
                        &owned
                    }
                };
                let stripped = strip_markers_cow(raw);
                Value::str(&html_encode(&stripped))
            }
            "html_decode" => {
                let owned;
                let raw: &str = match a.first() {
                    Some(Value::Text(t)) => t.as_str(),
                    Some(Value::Null) | None => "",
                    Some(other) => {
                        owned = self.flat(other);
                        &owned
                    }
                };
                Value::Text(html_decode(raw))
            }
            _ => return Ok(None),
        }))
    }

}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let b = input.as_bytes();
    if b.len() % 4 != 0 { return None; }
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => (c - b'A') as u32,
            b'a'..=b'z' => (c - b'a' + 26) as u32,
            b'0'..=b'9' => (c - b'0' + 52) as u32,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        })
    };
    let mut out = Vec::with_capacity((b.len() / 4) * 3);
    for (idx, chunk) in b.chunks_exact(4).enumerate() {
        let last = idx + 1 == b.len() / 4;
        let pad = chunk.iter().rev().take_while(|&&c| c == b'=').count();
        if pad > 2 || (pad > 0 && !last) || chunk[0] == b'=' || chunk[1] == b'=' { return None; }
        let v0 = val(chunk[0])?;
        let v1 = val(chunk[1])?;
        let v2 = if chunk[2] == b'=' { 0 } else { val(chunk[2])? };
        let v3 = if chunk[3] == b'=' { 0 } else { val(chunk[3])? };
        let n = (v0 << 18) | (v1 << 12) | (v2 << 6) | v3;
        out.push((n >> 16) as u8);
        if pad < 2 { out.push((n >> 8) as u8); }
        if pad < 1 { out.push(n as u8); }
    }
    Some(out)
}

const B32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

pub fn base32(data: &[u8], pad: bool) -> String {
    let mut out = String::new();
    for chunk in data.chunks(5) {
        let mut bits = 0u64;
        for (i, &byte) in chunk.iter().enumerate() {
            bits |= (byte as u64) << (32 - 8 * i);
        }
        let chars = (chunk.len() * 8).div_ceil(5);
        for i in 0..8 {
            if i < chars {
                out.push(B32[((bits >> (35 - 5 * i)) & 31) as usize] as char);
            } else if pad {
                out.push('=');
            }
        }
    }
    out
}

pub fn decode_base32(input: &str, padded: bool) -> Option<Vec<u8>> {
    let b = input.as_bytes();
    if padded && b.len() % 8 != 0 { return None; }
    if !padded && b.contains(&b'=') { return None; }
    let trim = b.iter().rev().take_while(|&&c| c == b'=').count();
    let raw = &b[..b.len() - trim];
    let mut buf = 0u64;
    let mut bits = 0u32;
    let mut out = Vec::with_capacity((raw.len() * 5) / 8);
    for &c in raw {
        let v = match c {
            b'A'..=b'Z' => (c - b'A') as u64,
            b'2'..=b'7' => (c - b'2' + 26) as u64,
            _ => return None,
        };
        buf = (buf << 5) | v;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use md5::Digest;

    #[test]
    fn hex_lut_and_url_encode() {
        assert_eq!(hex(&[0x00, 0x0a, 0x5f, 0xde, 0xad, 0xff]), "000a5fdeadff");
        assert_eq!(hex(&md5::Md5::digest(b"")), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(hex(&sha1::Sha1::digest(b"abc")), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(url_encode("a b+c%"), "a+b%2bc%25");
        assert_eq!(byond_url_encode("a b+c%", false), "a+b%2bc%25");
        assert_eq!(byond_url_encode("a b+c%", true), "a%20b+c%25");

        // Zero-alloc Cow::Borrowed fast path when no DM markers exist.
        assert!(matches!(strip_markers_cow("hello 你好世界"), Cow::Borrowed(_)));
        let with_markers = format!("a{}b{}c\0\x05d", text::IMPROPER, text::PROPER);
        assert_eq!(strip_markers_cow(&with_markers).as_ref(), "abcd");

        // Full URL preserves %XX escapes and URL punctuation; normal mode escapes them + \n -> %0d%0a.
        assert_eq!(
            byond_url_encode(r#"{"type":"chat/message","text":"a\nb"}"#, false),
            "%7b%22type%22%3a%22chat%2fmessage%22%2c%22text%22%3a%22a%5cnb%22%7d"
        );
        assert_eq!(byond_url_encode("line1\nline2\r\n", false), "line1%0d%0aline2%0d%0d%0a");
        assert_eq!(byond_url_encode("https://example.com/a%20b?x=1&y=2", true), "https://example.com/a%20b?x=1&y=2");
        assert_eq!(byond_url_encode("你好", false), "%e4%bd%a0%e5%a5%bd");
    }
}
