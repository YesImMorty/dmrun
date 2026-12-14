//! Incremental binary delta patch engine (`dmrpatch-v1`) for DMRun Native Client.
//!
//! Uses a 100% pure-Rust linear-time SA-IS suffix array + Colin Percival `bsdiff`
//! additive-difference stream encoder (`ctrl`, `diff`, `extra`) compressed with
//! Brotli (default) or zlib/DEFLATE. Because x86_64 PE/ELF code changes shift
//! relative `call`/`jmp`/RIP-relative addresses by constant deltas across `.text`,
//! bytewise subtraction turns shifted addresses into sparse repeating residuals
//! surrounded by zeros — routinely shrinking a ~20 MB executable update down to
//! ~0.3–2 MB (85–97% bandwidth reduction) with zero C/FFI toolchain dependencies.
//!
//! Container layout (`DMRP0001`, 116-byte fixed little-endian header):
//!   [0..8]     magic = b"DMRP0001"
//!   [8]        codec (1 = deflate/zlib, 2 = brotli)
//!   [9]        flags (must be 0 in v1)
//!   [10..12]   reserved (must be 0 in v1)
//!   [12..20]   from_size (u64 LE)
//!   [20..28]   to_size (u64 LE)
//!   [28..60]   from_sha256 (32 raw bytes)
//!   [60..92]   to_sha256 (32 raw bytes)
//!   [92..100]  ctrl_compressed_len (u64 LE)
//!   [100..108] diff_compressed_len (u64 LE)
//!   [108..116] extra_compressed_len (u64 LE)
//!   [116..]    ctrl_payload || diff_payload || extra_payload

use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use ring::digest::{Context as Sha256Context, SHA256};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

/// 8-byte magic prefix for `dmrpatch-v1` delta patch files.
pub const PATCH_MAGIC: &[u8; 8] = b"DMRP0001";
/// Wire/manifest format identifier for `DMRP0001` patches.
pub const PATCH_FORMAT_ID: &str = "dmrpatch-v1";
/// Fixed binary header size in bytes.
pub const PATCH_HEADER_LEN: usize = 116;
/// Maximum supported target executable size (512 MiB).
pub const MAX_DELTA_TARGET_BYTES: u64 = 512 * 1024 * 1024;
/// Maximum supported patch file size (256 MiB).
pub const MAX_DELTA_PATCH_BYTES: u64 = 256 * 1024 * 1024;

/// Supported compression codecs inside a `DMRP0001` container.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum PatchCodec {
    /// Standard zlib/DEFLATE (`flate2`, level 9).
    Deflate = 1,
    /// Pure-Rust Brotli (quality 9, 4 MiB window) — best ratio on sparse bsdiff streams.
    #[default]
    Brotli = 2,
}

impl PatchCodec {
    pub fn from_u8(v: u8) -> Result<Self, String> {
        match v {
            1 => Ok(Self::Deflate),
            2 => Ok(Self::Brotli),
            other => Err(format!("Unsupported dmrpatch codec id: {other}")),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Deflate => "deflate",
            Self::Brotli => "brotli",
        }
    }

    pub fn parse_name(name: &str) -> Result<Self, String> {
        match name.trim().to_ascii_lowercase().as_str() {
            "brotli" | "br" => Ok(Self::Brotli),
            "deflate" | "zlib" => Ok(Self::Deflate),
            other => Err(format!(
                "Unsupported codec '{other}' (expected 'brotli' or 'deflate')"
            )),
        }
    }
}

/// Parsed 116-byte `DMRP0001` patch header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchHeader {
    pub codec: PatchCodec,
    pub from_size: u64,
    pub to_size: u64,
    pub from_sha256: [u8; 32],
    pub to_sha256: [u8; 32],
    pub ctrl_compressed_len: u64,
    pub diff_compressed_len: u64,
    pub extra_compressed_len: u64,
}

impl PatchHeader {
    pub fn from_sha256_hex(&self) -> String {
        bytes_to_hex_lower(&self.from_sha256)
    }

    pub fn to_sha256_hex(&self) -> String {
        bytes_to_hex_lower(&self.to_sha256)
    }

    pub fn expected_total_patch_len(&self) -> Result<u64, String> {
        let streams = self
            .ctrl_compressed_len
            .checked_add(self.diff_compressed_len)
            .and_then(|v| v.checked_add(self.extra_compressed_len))
            .ok_or_else(|| "Patch header stream length overflow".to_string())?;
        (PATCH_HEADER_LEN as u64)
            .checked_add(streams)
            .ok_or_else(|| "Patch header total size overflow".to_string())
    }

    pub fn encode(&self) -> [u8; PATCH_HEADER_LEN] {
        let mut out = [0u8; PATCH_HEADER_LEN];
        out[0..8].copy_from_slice(PATCH_MAGIC);
        out[8] = self.codec as u8;
        out[9] = 0; // flags
        out[10..12].copy_from_slice(&0u16.to_le_bytes());
        out[12..20].copy_from_slice(&self.from_size.to_le_bytes());
        out[20..28].copy_from_slice(&self.to_size.to_le_bytes());
        out[28..60].copy_from_slice(&self.from_sha256);
        out[60..92].copy_from_slice(&self.to_sha256);
        out[92..100].copy_from_slice(&self.ctrl_compressed_len.to_le_bytes());
        out[100..108].copy_from_slice(&self.diff_compressed_len.to_le_bytes());
        out[108..116].copy_from_slice(&self.extra_compressed_len.to_le_bytes());
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < PATCH_HEADER_LEN {
            return Err(format!(
                "Patch too small ({} bytes; expected at least {PATCH_HEADER_LEN})",
                bytes.len()
            ));
        }
        if &bytes[0..8] != PATCH_MAGIC {
            return Err("Invalid patch magic (expected DMRP0001)".to_string());
        }
        let codec = PatchCodec::from_u8(bytes[8])?;
        if bytes[9] != 0 {
            return Err(format!("Unsupported dmrpatch flags: {}", bytes[9]));
        }
        let reserved = u16::from_le_bytes([bytes[10], bytes[11]]);
        if reserved != 0 {
            return Err(format!("Non-zero dmrpatch reserved field: {reserved}"));
        }
        let from_size = u64::from_le_bytes(bytes[12..20].try_into().unwrap());
        let to_size = u64::from_le_bytes(bytes[20..28].try_into().unwrap());
        if from_size > MAX_DELTA_TARGET_BYTES {
            return Err(format!(
                "Patch from_size ({from_size}) exceeds safety limit ({MAX_DELTA_TARGET_BYTES})"
            ));
        }
        if to_size > MAX_DELTA_TARGET_BYTES {
            return Err(format!(
                "Patch to_size ({to_size}) exceeds safety limit ({MAX_DELTA_TARGET_BYTES})"
            ));
        }
        let mut from_sha256 = [0u8; 32];
        from_sha256.copy_from_slice(&bytes[28..60]);
        let mut to_sha256 = [0u8; 32];
        to_sha256.copy_from_slice(&bytes[60..92]);
        let ctrl_compressed_len = u64::from_le_bytes(bytes[92..100].try_into().unwrap());
        let diff_compressed_len = u64::from_le_bytes(bytes[100..108].try_into().unwrap());
        let extra_compressed_len = u64::from_le_bytes(bytes[108..116].try_into().unwrap());

        let header = Self {
            codec,
            from_size,
            to_size,
            from_sha256,
            to_sha256,
            ctrl_compressed_len,
            diff_compressed_len,
            extra_compressed_len,
        };
        let total = header.expected_total_patch_len()?;
        if total > MAX_DELTA_PATCH_BYTES {
            return Err(format!(
                "Patch declared size ({total}) exceeds safety limit ({MAX_DELTA_PATCH_BYTES})"
            ));
        }
        Ok(header)
    }
}

/// JSON-serializable metadata describing a `.dmrpatch` artifact (emitted by `dmrun-delta`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatchMetadata {
    pub format: String,
    pub codec: String,
    pub from_size: u64,
    pub to_size: u64,
    pub from_sha256: String,
    pub to_sha256: String,
    pub patch_sha256: String,
    pub size: u64,
    pub ctrl_bytes: u64,
    pub diff_bytes: u64,
    pub extra_bytes: u64,
    pub savings_pct: f64,
}

impl PatchMetadata {
    fn from_header_and_patch_hash(
        header: &PatchHeader,
        patch_size: u64,
        patch_sha256: [u8; 32],
    ) -> Self {
        let savings_pct = if header.to_size > 0 {
            let saved = 1.0 - (patch_size as f64 / header.to_size as f64);
            (saved * 10000.0).round() / 100.0
        } else {
            0.0
        };
        Self {
            format: PATCH_FORMAT_ID.to_string(),
            codec: header.codec.as_str().to_string(),
            from_size: header.from_size,
            to_size: header.to_size,
            from_sha256: header.from_sha256_hex(),
            to_sha256: header.to_sha256_hex(),
            patch_sha256: bytes_to_hex_lower(&patch_sha256),
            size: patch_size,
            ctrl_bytes: header.ctrl_compressed_len,
            diff_bytes: header.diff_compressed_len,
            extra_bytes: header.extra_compressed_len,
            savings_pct,
        }
    }
}

fn sha256_raw(bytes: &[u8]) -> [u8; 32] {
    let mut ctx = Sha256Context::new(&SHA256);
    ctx.update(bytes);
    let digest = ctx.finish();
    let mut out = [0u8; 32];
    out.copy_from_slice(digest.as_ref());
    out
}

pub fn bytes_to_hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

// ============================================================================
// Pure-Rust O(n) SA-IS Suffix Array Construction (Nong, Zhang, Chan 2009)
// ============================================================================

const SA_EMPTY: u32 = u32::MAX;

trait SaisText {
    fn len(&self) -> usize;
    fn at(&self, idx: usize) -> usize;
}

/// Top-level adapter over `&[u8]` adding a virtual unique sentinel `0` at index `bytes.len()`
/// and shifting all real bytes to `1..=256` without allocating an extra `Vec<u32>`.
struct ByteTextWithSentinel<'a>(&'a [u8]);

impl SaisText for ByteTextWithSentinel<'_> {
    #[inline]
    fn len(&self) -> usize {
        self.0.len() + 1
    }

    #[inline]
    fn at(&self, idx: usize) -> usize {
        if idx < self.0.len() {
            self.0[idx] as usize + 1
        } else {
            0
        }
    }
}

/// Recursive-level adapter over reduced string `s1: &[u32]` (already terminated by unique `0`).
struct ReducedText<'a>(&'a [u32]);

impl SaisText for ReducedText<'_> {
    #[inline]
    fn len(&self) -> usize {
        self.0.len()
    }

    #[inline]
    fn at(&self, idx: usize) -> usize {
        self.0[idx] as usize
    }
}

/// Compact packed bitset storing S-type (`1`) / L-type (`0`) flags (1 bit per byte).
struct TypeBits {
    words: Vec<u64>,
}

impl TypeBits {
    fn new(len: usize) -> Self {
        Self {
            words: vec![0u64; len.div_ceil(64)],
        }
    }

    #[inline]
    fn set_s(&mut self, idx: usize) {
        self.words[idx >> 6] |= 1u64 << (idx & 63);
    }

    #[inline]
    fn is_s(&self, idx: usize) -> bool {
        (self.words[idx >> 6] >> (idx & 63)) & 1 != 0
    }

    #[inline]
    fn is_lms(&self, idx: usize) -> bool {
        idx > 0 && self.is_s(idx) && !self.is_s(idx - 1)
    }
}

/// Build the exact suffix array of `old` (including the trailing empty sentinel suffix at `old.len()`).
///
/// The returned `Vec<u32>` has length `old.len() + 1` with `sa[0] == old.len() as u32`
/// and every suffix `old[sa[k] as usize..]` strictly sorted in ascending lexicographical order.
pub fn build_suffix_array(old: &[u8]) -> Vec<u32> {
    let n = old.len();
    if n == 0 {
        return vec![0];
    }
    if n == 1 {
        return vec![1, 0];
    }
    sais_core(&ByteTextWithSentinel(old), 257)
}

fn sais_core<T: SaisText>(text: &T, alphabet_size: usize) -> Vec<u32> {
    let len = text.len();
    debug_assert!(len >= 2);

    // 1. Classify every position as S-type (true) or L-type (false).
    // The sentinel at `len - 1` is strictly smallest -> S-type.
    // Position `len - 2` precedes the sentinel and has value > 0 -> L-type.
    let mut types = TypeBits::new(len);
    types.set_s(len - 1);
    for i in (0..len - 2).rev() {
        let a = text.at(i);
        let b = text.at(i + 1);
        if a < b || (a == b && types.is_s(i + 1)) {
            types.set_s(i);
        }
    }

    // 2. Compute bucket counts and boundaries.
    let mut bucket_sizes = vec![0u32; alphabet_size];
    for i in 0..len {
        bucket_sizes[text.at(i)] += 1;
    }
    let mut bucket_heads = vec![0u32; alphabet_size];
    let mut bucket_tails = vec![0u32; alphabet_size];
    let mut sum: u32 = 0;
    for c in 0..alphabet_size {
        bucket_heads[c] = sum;
        sum += bucket_sizes[c];
        bucket_tails[c] = sum;
    }

    let induce = |sa: &mut [u32], heads: &mut [u32], tails: &mut [u32]| {
        heads.copy_from_slice(&bucket_heads);
        for idx in 0..len {
            let p = sa[idx];
            if p != SA_EMPTY && p > 0 {
                let prev = (p - 1) as usize;
                if !types.is_s(prev) {
                    let c = text.at(prev);
                    let dst = heads[c] as usize;
                    sa[dst] = prev as u32;
                    heads[c] += 1;
                }
            }
        }
        tails.copy_from_slice(&bucket_tails);
        for idx in (0..len).rev() {
            let p = sa[idx];
            if p != SA_EMPTY && p > 0 {
                let prev = (p - 1) as usize;
                if types.is_s(prev) {
                    let c = text.at(prev);
                    tails[c] -= 1;
                    let dst = tails[c] as usize;
                    sa[dst] = prev as u32;
                }
            }
        }
    };

    // 3. Stage 1: place all LMS positions at bucket tails and run induced sort.
    let mut sa = vec![SA_EMPTY; len];
    let mut heads = vec![0u32; alphabet_size];
    let mut tails = bucket_tails.clone();

    let mut lms_positions = Vec::new();
    for i in 1..len {
        if types.is_lms(i) {
            lms_positions.push(i as u32);
            let c = text.at(i);
            tails[c] -= 1;
            sa[tails[c] as usize] = i as u32;
        }
    }
    induce(&mut sa, &mut heads, &mut tails);

    // 4. Name LMS substrings in sorted order.
    let m = lms_positions.len();
    // Compact sorted LMS positions into the front of `sa` temporarily or keep a small map.
    // `lms_names` is indexed by `pos / 2`? No, LMS positions can be at distance >= 2,
    // so `pos >> 1` is UNIQUE across all LMS positions!
    // Proof: If `i` is LMS, `t[i]=S` and `t[i-1]=L`, so `i-1` cannot be LMS and `i+1`
    // has `t[i]=S` so `i+1` cannot be LMS either. Thus adjacent LMS indices differ by >= 2!
    let mut lms_names = vec![SA_EMPTY; (len + 1) / 2 + 1];
    let mut cur_name: u32 = 0;
    let mut prev_lms: Option<usize> = None;

    for &p_u32 in &sa {
        let p = p_u32 as usize;
        if !types.is_lms(p) {
            continue;
        }
        if let Some(prev) = prev_lms {
            if !lms_substrings_equal(text, &types, prev, p) {
                cur_name += 1;
            }
        }
        lms_names[p >> 1] = cur_name;
        prev_lms = Some(p);
    }

    let num_names = (cur_name + 1) as usize;
    let mut s1 = Vec::with_capacity(m);
    for &p in &lms_positions {
        s1.push(lms_names[(p as usize) >> 1]);
    }
    drop(lms_names);

    // 5. Solve reduced problem to obtain exact sorted order of LMS suffixes (`sa1`).
    let sa1: Vec<u32> = if num_names == m {
        let mut direct = vec![0u32; m];
        for (i, &name) in s1.iter().enumerate() {
            direct[name as usize] = i as u32;
        }
        direct
    } else {
        sais_core(&ReducedText(&s1), num_names)
    };
    drop(s1);

    // 6. Stage 2: place LMS suffixes in exact sorted order (backwards into tails) and induce.
    sa.fill(SA_EMPTY);
    tails.copy_from_slice(&bucket_tails);
    for &rank_idx in sa1.iter().rev() {
        let pos = lms_positions[rank_idx as usize] as usize;
        let c = text.at(pos);
        tails[c] -= 1;
        sa[tails[c] as usize] = pos as u32;
    }
    induce(&mut sa, &mut heads, &mut tails);
    sa
}

#[inline]
fn lms_substrings_equal<T: SaisText>(text: &T, types: &TypeBits, p1: usize, p2: usize) -> bool {
    let last = text.len() - 1;
    if p1 == last || p2 == last {
        return false;
    }
    let mut d = 0usize;
    loop {
        if text.at(p1 + d) != text.at(p2 + d) || types.is_s(p1 + d) != types.is_s(p2 + d) {
            return false;
        }
        if d > 0 && (types.is_lms(p1 + d) || types.is_lms(p2 + d)) {
            return true;
        }
        d += 1;
    }
}

// ============================================================================
// Fast Matching + Bsdiff Control/Diff/Extra Encoder
// ============================================================================

#[inline]
fn match_len(a: &[u8], b: &[u8]) -> usize {
    let limit = a.len().min(b.len());
    let mut i = 0usize;
    // Compare 8 bytes at a time for fast match extension on 64-bit CPUs.
    while i + 8 <= limit {
        let wa = u64::from_ne_bytes(a[i..i + 8].try_into().unwrap());
        let wb = u64::from_ne_bytes(b[i..i + 8].try_into().unwrap());
        if wa != wb {
            let diff = wa ^ wb;
            #[cfg(target_endian = "little")]
            let tz = (diff.trailing_zeros() / 8) as usize;
            #[cfg(target_endian = "big")]
            let tz = (diff.leading_zeros() / 8) as usize;
            return i + tz;
        }
        i += 8;
    }
    while i < limit && a[i] == b[i] {
        i += 1;
    }
    i
}

/// Binary search the suffix array `sa` for the longest prefix match of `target` in `old`.
/// Returns `(matched_pos_in_old, matched_len)`.
#[inline]
fn search_sa(sa: &[u32], old: &[u8], target: &[u8]) -> (usize, usize) {
    let mut lo = 0usize;
    let mut hi = old.len();
    while hi - lo >= 2 {
        let mid = lo + (hi - lo) / 2;
        let suffix = &old[sa[mid] as usize..];
        let cmp_len = suffix.len().min(target.len());
        if suffix[..cmp_len] < target[..cmp_len] {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let pos_lo = sa[lo] as usize;
    let pos_hi = sa[hi] as usize;
    let len_lo = match_len(&old[pos_lo..], target);
    let len_hi = match_len(&old[pos_hi..], target);
    if len_lo >= len_hi {
        (pos_lo, len_lo)
    } else {
        (pos_hi, len_hi)
    }
}

#[inline]
fn encode_u64_varint(mut v: u64, out: &mut Vec<u8>) {
    while v >= 0x80 {
        out.push(((v as u8) & 0x7f) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

#[inline]
fn encode_i64_zigzag_varint(v: i64, out: &mut Vec<u8>) {
    let zz = ((v << 1) ^ (v >> 63)) as u64;
    encode_u64_varint(zz, out);
}

fn decode_u64_varint(buf: &[u8], cursor: &mut usize) -> Result<u64, String> {
    let mut out = 0u64;
    let mut shift = 0u32;
    loop {
        if *cursor >= buf.len() {
            return Err("Unexpected EOF decoding varint in control stream".to_string());
        }
        let byte = buf[*cursor];
        *cursor += 1;
        if shift >= 64 || (shift == 63 && byte > 1) {
            return Err("Varint overflow in control stream".to_string());
        }
        out |= ((byte & 0x7f) as u64) << shift;
        if byte & 0x80 == 0 {
            return Ok(out);
        }
        shift += 7;
    }
}

fn decode_i64_zigzag_varint(buf: &[u8], cursor: &mut usize) -> Result<i64, String> {
    let zz = decode_u64_varint(buf, cursor)?;
    Ok(((zz >> 1) as i64) ^ (-((zz & 1) as i64)))
}

fn compress_stream(data: &[u8], codec: PatchCodec) -> Result<Vec<u8>, String> {
    match codec {
        PatchCodec::Deflate => {
            let mut enc = ZlibEncoder::new(Vec::new(), Compression::best());
            enc.write_all(data)
                .map_err(|e| format!("zlib compression error: {e}"))?;
            enc.finish()
                .map_err(|e| format!("zlib finish error: {e}"))
        }
        PatchCodec::Brotli => {
            // Quality 9 + lgwin 22 (4 MiB window): strong binary-diff compression with fast encoding.
            let mut out = Vec::new();
            let mut params = brotli::enc::BrotliEncoderParams::default();
            params.quality = 9;
            params.lgwin = 22;
            {
                let mut writer = brotli::CompressorWriter::with_params(&mut out, 64 * 1024, &params);
                writer
                    .write_all(data)
                    .map_err(|e| format!("brotli compression error: {e}"))?;
                writer
                    .flush()
                    .map_err(|e| format!("brotli flush error: {e}"))?;
            }
            Ok(out)
        }
    }
}

fn decompress_stream(data: &[u8], codec: PatchCodec, max_output_bytes: u64) -> Result<Vec<u8>, String> {
    let limit = max_output_bytes
        .checked_add(1)
        .ok_or_else(|| "Decompression limit overflow".to_string())?;
    let mut out = Vec::new();
    match codec {
        PatchCodec::Deflate => {
            let dec = ZlibDecoder::new(data);
            dec.take(limit)
                .read_to_end(&mut out)
                .map_err(|e| format!("zlib decompression error: {e}"))?;
        }
        PatchCodec::Brotli => {
            let dec = brotli::Decompressor::new(data, 64 * 1024);
            dec.take(limit)
                .read_to_end(&mut out)
                .map_err(|e| format!("brotli decompression error: {e}"))?;
        }
    }
    if out.len() as u64 > max_output_bytes {
        return Err(format!(
            "Decompressed stream exceeded safety limit ({max_output_bytes} bytes)"
        ));
    }
    Ok(out)
}

/// Generate a `dmrpatch-v1` binary delta patch transforming `old` into `new` using the default codec (`Brotli`).
pub fn create_patch_bytes(old: &[u8], new: &[u8]) -> Result<Vec<u8>, String> {
    create_patch_bytes_with_codec(old, new, PatchCodec::default())
}

/// Generate a `dmrpatch-v1` binary delta patch transforming `old` into `new` with an explicit codec.
pub fn create_patch_bytes_with_codec(
    old: &[u8],
    new: &[u8],
    codec: PatchCodec,
) -> Result<Vec<u8>, String> {
    if old.len() as u64 > MAX_DELTA_TARGET_BYTES {
        return Err(format!(
            "Source binary ({} bytes) exceeds safety limit ({MAX_DELTA_TARGET_BYTES})",
            old.len()
        ));
    }
    if new.len() as u64 > MAX_DELTA_TARGET_BYTES {
        return Err(format!(
            "Target binary ({} bytes) exceeds safety limit ({MAX_DELTA_TARGET_BYTES})",
            new.len()
        ));
    }

    let from_sha256 = sha256_raw(old);
    let to_sha256 = sha256_raw(new);

    let mut ctrl_raw = Vec::new();
    let mut diff_raw = Vec::new();
    let mut extra_raw = Vec::new();

    if !new.is_empty() {
        let sa = build_suffix_array(old);
        let oldsize = old.len();
        let newsize = new.len();

        let mut scan: usize = 0;
        let mut len: usize = 0;
        let mut pos: usize = 0;
        let mut lastscan: usize = 0;
        let mut lastpos: usize = 0;
        let mut lastoffset: isize = 0;

        while scan < newsize {
            let mut oldscore: usize = 0;
            scan += len;
            let mut scsc = scan;

            while scan < newsize {
                // Fast-path: if the current offset already matches identically for >= 8 bytes,
                // extend directly without binary-searching the suffix array.
                let predicted = (scan as isize) + lastoffset;
                let direct_len = if predicted >= 0 && (predicted as usize) < oldsize {
                    match_len(&old[predicted as usize..], &new[scan..])
                } else {
                    0
                };
                if direct_len >= 8 {
                    pos = predicted as usize;
                    len = direct_len;
                } else {
                    let (found_pos, found_len) = search_sa(&sa, old, &new[scan..]);
                    pos = found_pos;
                    len = found_len;
                }

                while scsc < scan + len {
                    let idx = (scsc as isize) + lastoffset;
                    if idx >= 0 && (idx as usize) < oldsize && old[idx as usize] == new[scsc] {
                        oldscore += 1;
                    }
                    scsc += 1;
                }

                if (len == oldscore && len != 0) || len > oldscore + 8 {
                    break;
                }

                let cur_idx = (scan as isize) + lastoffset;
                if cur_idx >= 0 && (cur_idx as usize) < oldsize && old[cur_idx as usize] == new[scan]
                {
                    oldscore -= 1;
                }
                scan += 1;
            }

            if len != oldscore || scan == newsize {
                // Forward extension from `(lastscan, lastpos)`.
                let mut s: isize = 0;
                let mut sf: isize = 0;
                let mut lenf: usize = 0;
                let mut i: usize = 0;
                while lastscan + i < scan && lastpos + i < oldsize {
                    if old[lastpos + i] == new[lastscan + i] {
                        s += 1;
                    }
                    i += 1;
                    if s * 2 - (i as isize) > sf * 2 - (lenf as isize) {
                        sf = s;
                        lenf = i;
                    }
                }

                // Backward extension from `(scan, pos)`.
                let mut lenb: usize = 0;
                if scan < newsize {
                    let mut s: isize = 0;
                    let mut sb: isize = 0;
                    let mut i: usize = 1;
                    while scan >= lastscan + i && pos >= i {
                        if old[pos - i] == new[scan - i] {
                            s += 1;
                        }
                        if s * 2 - (i as isize) > sb * 2 - (lenb as isize) {
                            sb = s;
                            lenb = i;
                        }
                        i += 1;
                    }
                }

                // Resolve overlap between forward and backward extensions.
                if lastscan + lenf > scan - lenb {
                    let overlap = (lastscan + lenf) - (scan - lenb);
                    let mut s: isize = 0;
                    let mut ss: isize = 0;
                    let mut lens: usize = 0;
                    for i in 0..overlap {
                        if new[lastscan + lenf - overlap + i]
                            == old[lastpos + lenf - overlap + i]
                        {
                            s += 1;
                        }
                        if new[scan - lenb + i] == old[pos - lenb + i] {
                            s -= 1;
                        }
                        if s > ss {
                            ss = s;
                            lens = i + 1;
                        }
                    }
                    lenf = lenf + lens - overlap;
                    lenb -= lens;
                }

                // Emit additive diff stream for `lenf` bytes.
                diff_raw.reserve(lenf);
                for i in 0..lenf {
                    diff_raw.push(new[lastscan + i].wrapping_sub(old[lastpos + i]));
                }

                // Emit literal extra stream for gap between forward and backward regions.
                let copy_len = (scan - lenb) - (lastscan + lenf);
                extra_raw.extend_from_slice(&new[lastscan + lenf..lastscan + lenf + copy_len]);

                let seek_delta = ((pos as i64) - (lenb as i64)) - ((lastpos as i64) + (lenf as i64));
                encode_u64_varint(lenf as u64, &mut ctrl_raw);
                encode_u64_varint(copy_len as u64, &mut ctrl_raw);
                encode_i64_zigzag_varint(seek_delta, &mut ctrl_raw);

                lastscan = scan - lenb;
                lastpos = pos - lenb;
                lastoffset = (pos as isize) - (scan as isize);
            }
        }
    }

    let ctrl_comp = compress_stream(&ctrl_raw, codec)?;
    let diff_comp = compress_stream(&diff_raw, codec)?;
    let extra_comp = compress_stream(&extra_raw, codec)?;

    let header = PatchHeader {
        codec,
        from_size: old.len() as u64,
        to_size: new.len() as u64,
        from_sha256,
        to_sha256,
        ctrl_compressed_len: ctrl_comp.len() as u64,
        diff_compressed_len: diff_comp.len() as u64,
        extra_compressed_len: extra_comp.len() as u64,
    };

    let total_len = header.expected_total_patch_len()? as usize;
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(&header.encode());
    out.extend_from_slice(&ctrl_comp);
    out.extend_from_slice(&diff_comp);
    out.extend_from_slice(&extra_comp);
    Ok(out)
}

/// Inspect a `dmrpatch-v1` byte slice without applying it, validating framing and sizes.
pub fn inspect_patch_bytes(patch: &[u8]) -> Result<(PatchHeader, PatchMetadata), String> {
    if patch.len() as u64 > MAX_DELTA_PATCH_BYTES {
        return Err(format!(
            "Patch size ({} bytes) exceeds safety limit ({MAX_DELTA_PATCH_BYTES})",
            patch.len()
        ));
    }
    let header = PatchHeader::decode(patch)?;
    let expected_len = header.expected_total_patch_len()?;
    if patch.len() as u64 != expected_len {
        return Err(format!(
            "Patch file length mismatch (header declares {expected_len} bytes, actual {} bytes)",
            patch.len()
        ));
    }
    let patch_sha = sha256_raw(patch);
    let meta = PatchMetadata::from_header_and_patch_hash(&header, patch.len() as u64, patch_sha);
    Ok((header, meta))
}

/// Apply a `dmrpatch-v1` binary patch to `old`, enforcing cryptographic SHA-256 verification
/// on BOTH the source binary (`from_sha256`) and reconstructed target binary (`to_sha256`).
pub fn apply_patch_bytes(old: &[u8], patch: &[u8]) -> Result<Vec<u8>, String> {
    let (header, _) = inspect_patch_bytes(patch)?;

    if old.len() as u64 != header.from_size {
        return Err(format!(
            "Source binary size mismatch (patch expects {} bytes, got {} bytes)",
            header.from_size,
            old.len()
        ));
    }
    let actual_from = sha256_raw(old);
    if actual_from != header.from_sha256 {
        return Err(format!(
            "Source binary SHA-256 mismatch (patch expects {}..., got {}...)",
            &header.from_sha256_hex()[..12],
            &bytes_to_hex_lower(&actual_from)[..12],
        ));
    }

    let c0 = PATCH_HEADER_LEN;
    let c1 = c0
        .checked_add(header.ctrl_compressed_len as usize)
        .ok_or_else(|| "Control slice overflow".to_string())?;
    let c2 = c1
        .checked_add(header.diff_compressed_len as usize)
        .ok_or_else(|| "Diff slice overflow".to_string())?;
    let c3 = c2
        .checked_add(header.extra_compressed_len as usize)
        .ok_or_else(|| "Extra slice overflow".to_string())?;
    if c3 != patch.len() {
        return Err("Patch payload boundary mismatch".to_string());
    }

    let target_len = header.to_size as usize;
    // Upper bound on uncompressed control stream: generous cap relative to target_len (or 16 MiB min).
    let max_ctrl_uncompressed = header
        .to_size
        .saturating_mul(4)
        .max(16 * 1024 * 1024)
        .min(MAX_DELTA_TARGET_BYTES);

    let ctrl_raw = decompress_stream(&patch[c0..c1], header.codec, max_ctrl_uncompressed)?;
    let diff_raw = decompress_stream(&patch[c1..c2], header.codec, header.to_size)?;
    let extra_raw = decompress_stream(&patch[c2..c3], header.codec, header.to_size)?;

    let mut out = vec![0u8; target_len];
    let mut ctrl_cursor = 0usize;
    let mut diff_cursor = 0usize;
    let mut extra_cursor = 0usize;
    let mut old_pos: i64 = 0;
    let mut new_pos: usize = 0;

    while new_pos < target_len {
        let add_len = decode_u64_varint(&ctrl_raw, &mut ctrl_cursor)? as usize;
        let copy_len = decode_u64_varint(&ctrl_raw, &mut ctrl_cursor)? as usize;
        let seek_delta = decode_i64_zigzag_varint(&ctrl_raw, &mut ctrl_cursor)?;

        // Sanity-check add block bounds.
        let new_after_add = new_pos
            .checked_add(add_len)
            .ok_or_else(|| "Patch add_len overflow".to_string())?;
        if new_after_add > target_len {
            return Err("Corrupt patch: add_len exceeds target size".to_string());
        }
        let diff_end = diff_cursor
            .checked_add(add_len)
            .ok_or_else(|| "Patch diff stream overflow".to_string())?;
        if diff_end > diff_raw.len() {
            return Err("Corrupt patch: diff stream truncated".to_string());
        }

        if add_len > 0 {
            let old_start = old_pos;
            let old_end = old_start
                .checked_add(add_len as i64)
                .ok_or_else(|| "Corrupt patch: old_pos overflow during add".to_string())?;
            let old_len_i64 = old.len() as i64;
            let diff_slice = &diff_raw[diff_cursor..diff_end];
            let out_slice = &mut out[new_pos..new_after_add];

            if old_start >= 0 && old_end <= old_len_i64 {
                let old_slice = &old[old_start as usize..old_end as usize];
                for i in 0..add_len {
                    out_slice[i] = old_slice[i].wrapping_add(diff_slice[i]);
                }
            } else {
                for i in 0..add_len {
                    let op = old_start + i as i64;
                    let base = if op >= 0 && op < old_len_i64 {
                        old[op as usize]
                    } else {
                        0
                    };
                    out_slice[i] = base.wrapping_add(diff_slice[i]);
                }
            }
            diff_cursor = diff_end;
            new_pos = new_after_add;
            old_pos = old_end;
        }

        // Sanity-check copy (extra) block bounds.
        let new_after_copy = new_pos
            .checked_add(copy_len)
            .ok_or_else(|| "Patch copy_len overflow".to_string())?;
        if new_after_copy > target_len {
            return Err("Corrupt patch: copy_len exceeds target size".to_string());
        }
        let extra_end = extra_cursor
            .checked_add(copy_len)
            .ok_or_else(|| "Patch extra stream overflow".to_string())?;
        if extra_end > extra_raw.len() {
            return Err("Corrupt patch: extra stream truncated".to_string());
        }

        if copy_len > 0 {
            out[new_pos..new_after_copy].copy_from_slice(&extra_raw[extra_cursor..extra_end]);
            extra_cursor = extra_end;
            new_pos = new_after_copy;
        }

        old_pos = old_pos
            .checked_add(seek_delta)
            .ok_or_else(|| "Corrupt patch: seek_delta overflow".to_string())?;
    }

    if ctrl_cursor != ctrl_raw.len()
        || diff_cursor != diff_raw.len()
        || extra_cursor != extra_raw.len()
    {
        return Err(
            "Corrupt patch: unconsumed trailing bytes in compressed patch streams".to_string(),
        );
    }

    let actual_to = sha256_raw(&out);
    if actual_to != header.to_sha256 {
        return Err(format!(
            "Reconstructed target binary SHA-256 mismatch (expected {}..., got {}...)",
            &header.to_sha256_hex()[..12],
            &bytes_to_hex_lower(&actual_to)[..12],
        ));
    }

    Ok(out)
}

/// Create a `.dmrpatch` file on disk from `old_path` -> `new_path` using the default codec (`Brotli`).
pub fn create_patch_file(
    old_path: &Path,
    new_path: &Path,
    out_path: &Path,
) -> Result<PatchMetadata, String> {
    create_patch_file_with_codec(old_path, new_path, out_path, PatchCodec::default())
}

/// Create a `.dmrpatch` file on disk from `old_path` -> `new_path` with an explicit codec.
pub fn create_patch_file_with_codec(
    old_path: &Path,
    new_path: &Path,
    out_path: &Path,
    codec: PatchCodec,
) -> Result<PatchMetadata, String> {
    let old = read_bounded_file(old_path, MAX_DELTA_TARGET_BYTES, "old binary")?;
    let new = read_bounded_file(new_path, MAX_DELTA_TARGET_BYTES, "new binary")?;
    let patch_bytes = create_patch_bytes_with_codec(&old, &new, codec)?;
    let (_, meta) = inspect_patch_bytes(&patch_bytes)?;
    write_file_atomic(out_path, &patch_bytes)?;
    Ok(meta)
}

/// Inspect a `.dmrpatch` file on disk and return its validated header and metadata.
pub fn inspect_patch_file(patch_path: &Path) -> Result<(PatchHeader, PatchMetadata), String> {
    let patch_bytes = read_bounded_file(patch_path, MAX_DELTA_PATCH_BYTES, "patch file")?;
    inspect_patch_bytes(&patch_bytes)
}

/// Apply `patch_path` against `old_path` and atomically write the SHA-256 verified result to `out_path`.
pub fn apply_patch_file(
    old_path: &Path,
    patch_path: &Path,
    out_path: &Path,
) -> Result<PatchMetadata, String> {
    let patch_bytes = read_bounded_file(patch_path, MAX_DELTA_PATCH_BYTES, "patch file")?;
    let (_, meta) = inspect_patch_bytes(&patch_bytes)?;
    let old = read_bounded_file(old_path, MAX_DELTA_TARGET_BYTES, "source executable")?;
    let new_bytes = apply_patch_bytes(&old, &patch_bytes)?;
    write_file_atomic(out_path, &new_bytes)?;
    Ok(meta)
}

fn read_bounded_file(path: &Path, max_bytes: u64, label: &str) -> Result<Vec<u8>, String> {
    let meta = fs::metadata(path)
        .map_err(|e| format!("Failed reading metadata for {label} {}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("{label} is not a regular file: {}", path.display()));
    }
    if meta.len() > max_bytes {
        return Err(format!(
            "{label} {} ({} bytes) exceeds safety limit ({max_bytes})",
            path.display(),
            meta.len()
        ));
    }
    let f = File::open(path)
        .map_err(|e| format!("Failed opening {label} {}: {e}", path.display()))?;
    let mut buf = Vec::with_capacity(meta.len() as usize);
    f.take(max_bytes + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Failed reading {label} {}: {e}", path.display()))?;
    if buf.len() as u64 > max_bytes {
        return Err(format!(
            "{label} {} grew past safety limit ({max_bytes})",
            path.display()
        ));
    }
    Ok(buf)
}

fn write_file_atomic(dest: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| {
                format!("Failed creating directory {}: {e}", parent.display())
            })?;
        }
    }
    let tmp_name = format!(
        ".{}.tmp.{}",
        dest.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("dmrpatch"),
        std::process::id()
    );
    let tmp_path = dest.with_file_name(tmp_name);
    // Do not truncate another writer's staging file, or remove it on a
    // failed open. The OS replacement either succeeds or leaves dest alone.
    let mut f = File::create_new(&tmp_path)
        .map_err(|e| format!("Failed creating {}: {e}", tmp_path.display()))?;
    let write = f.write_all(bytes).and_then(|_| f.flush()).and_then(|_| f.sync_all());
    drop(f);
    if let Err(err) = write {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("Failed staging {}: {err}", dest.display()));
    }
    if let Err(err) = fs::rename(&tmp_path, dest) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("Failed committing {}: {err}", dest.display()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

    fn temp_dir(prefix: &str) -> PathBuf {
        let n = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!("{prefix}-{}-{n}", std::process::id()))
    }

    #[test]
    fn atomic_write_preserves_busy_outputs_and_failed_replacements() {
        let dir = temp_dir("dmrun-delta-busy");
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("result");
        let staged = dir.join(format!(".result.tmp.{}", std::process::id()));
        fs::write(&target, b"previous").unwrap();
        fs::write(&staged, b"busy").unwrap();
        assert!(write_file_atomic(&target, b"new").is_err());
        assert_eq!(fs::read(&target).unwrap(), b"previous");
        assert_eq!(fs::read(&staged).unwrap(), b"busy");
        fs::remove_file(&staged).unwrap();
        write_file_atomic(&target, b"new").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new");
        fs::remove_file(&target).unwrap();
        fs::create_dir(&target).unwrap();
        assert!(write_file_atomic(&target, b"bad").is_err());
        assert!(target.is_dir());
        assert!(!staged.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    fn assert_valid_suffix_array(data: &[u8]) {
        let sa = build_suffix_array(data);
        assert_eq!(sa.len(), data.len() + 1);
        assert_eq!(sa[0] as usize, data.len());
        let mut seen = vec![false; data.len() + 1];
        for &idx in &sa {
            let u = idx as usize;
            assert!(u <= data.len());
            assert!(!seen[u], "duplicate suffix index {u}");
            seen[u] = true;
        }
        for w in sa.windows(2) {
            let a = &data[w[0] as usize..];
            let b = &data[w[1] as usize..];
            assert!(a < b, "suffix array out of order at {:?} vs {:?}", w[0], w[1]);
        }
    }

    #[test]
    fn sais_suffix_array_matches_exact_lexicographic_order_on_edge_cases() {
        assert_valid_suffix_array(b"");
        assert_valid_suffix_array(b"a");
        assert_valid_suffix_array(b"aa");
        assert_valid_suffix_array(b"ab");
        assert_valid_suffix_array(b"ba");
        assert_valid_suffix_array(b"banana");
        assert_valid_suffix_array(b"mississippi");
        assert_valid_suffix_array(b"mmiissiissiippii");
        assert_valid_suffix_array(&vec![0u8; 257]);
        assert_valid_suffix_array(&vec![0xffu8; 131]);
        // Alternating & periodic strings
        let alt: Vec<u8> = (0..500).map(|i| if i % 2 == 0 { b'a' } else { b'b' }).collect();
        assert_valid_suffix_array(&alt);
        // Fibonacci word (classic worst-case stress test for suffix sorters)
        let mut f0 = b"a".to_vec();
        let mut f1 = b"ab".to_vec();
        while f1.len() < 2000 {
            let mut next = f1.clone();
            next.extend_from_slice(&f0);
            f0 = f1;
            f1 = next;
        }
        assert_valid_suffix_array(&f1);
        // Deterministic pseudo-random binary blob
        let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
        let rand_bytes: Vec<u8> = (0..4096)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x & 0xff) as u8
            })
            .collect();
        assert_valid_suffix_array(&rand_bytes);
    }

    #[test]
    fn varint_and_zigzag_roundtrip_extremes() {
        for &v in &[0u64, 1, 127, 128, 255, 16384, u32::MAX as u64, u64::MAX] {
            let mut buf = Vec::new();
            encode_u64_varint(v, &mut buf);
            let mut cur = 0;
            assert_eq!(decode_u64_varint(&buf, &mut cur).unwrap(), v);
            assert_eq!(cur, buf.len());
        }
        for &v in &[0i64, 1, -1, 63, -64, 64, -65, i32::MIN as i64, i32::MAX as i64, i64::MIN, i64::MAX] {
            let mut buf = Vec::new();
            encode_i64_zigzag_varint(v, &mut buf);
            let mut cur = 0;
            assert_eq!(decode_i64_zigzag_varint(&buf, &mut cur).unwrap(), v);
            assert_eq!(cur, buf.len());
        }
    }

    #[test]
    fn delta_roundtrip_handles_identical_empty_and_both_codecs() {
        let cases: &[(&[u8], &[u8])] = &[
            (b"", b""),
            (b"", b"hello new world"),
            (b"hello old world", b""),
            (b"identical payload bytes", b"identical payload bytes"),
            (
                b"The quick brown fox jumps over the lazy dog 0123456789",
                b"The quick amber fox leaps over the sleepy dog 0123456789!",
            ),
        ];

        for codec in [PatchCodec::Deflate, PatchCodec::Brotli] {
            for &(old, new) in cases {
                let patch = create_patch_bytes_with_codec(old, new, codec).unwrap();
                let (hdr, meta) = inspect_patch_bytes(&patch).unwrap();
                assert_eq!(hdr.codec, codec);
                assert_eq!(meta.format, PATCH_FORMAT_ID);
                assert_eq!(hdr.from_size, old.len() as u64);
                assert_eq!(hdr.to_size, new.len() as u64);
                let patched = apply_patch_bytes(old, &patch).unwrap();
                assert_eq!(patched, new);
            }
        }
    }

    #[test]
    fn shifted_x86_64_executable_achieves_high_delta_compression_ratio() {
        // Synthesize a realistic 512 KiB compiled x86_64 binary with CALL/JMP rel32 targets
        // and RIP-relative offsets, then insert a 256-byte function in the middle and shift
        // every subsequent relative call/pointer offset by +256 (just like a Rust patch build!).
        let mut x: u64 = 0x517c_c1b7_2722_0a95;
        let mut next_byte = || -> u8 {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (x >> 56) as u8
        };

        let size = 512 * 1024;
        let mut old = vec![0u8; size];
        let mut i = 0;
        while i + 16 <= size {
            // 11 pseudo-random machine code bytes + 1 CALL opcode (0xE8) + 4-byte rel32 target
            for j in 0..11 {
                old[i + j] = next_byte();
            }
            old[i + 11] = 0xE8;
            let rel: i32 = ((i as i32).wrapping_mul(17)) & 0x00ff_ffff;
            old[i + 12..i + 16].copy_from_slice(&rel.to_le_bytes());
            i += 16;
        }

        // Build v2: insert 256 new bytes at offset 64 KiB, modify a 64-byte string at 128 KiB,
        // and shift every rel32 target after 64 KiB by +256.
        let mut new = Vec::with_capacity(size + 256);
        new.extend_from_slice(&old[..65536]);
        for k in 0..256u32 {
            new.push(((k * 37) ^ 0xA5) as u8);
        }
        new.extend_from_slice(&old[65536..]);

        // Shift rel32 operands in the second half (simulating relocated functions/rodata).
        let mut p = 65536 + 256;
        while p + 16 <= new.len() {
            if new[p + 11] == 0xE8 {
                let rel = i32::from_le_bytes(new[p + 12..p + 16].try_into().unwrap());
                let shifted = rel.wrapping_add(256);
                new[p + 12..p + 16].copy_from_slice(&shifted.to_le_bytes());
            }
            p += 16;
        }
        // Edit version string bytes
        new[131072..131088].copy_from_slice(b"dmrun-client 0.2");

        for codec in [PatchCodec::Deflate, PatchCodec::Brotli] {
            let patch = create_patch_bytes_with_codec(&old, &new, codec).unwrap();
            let (_, meta) = inspect_patch_bytes(&patch).unwrap();
            let restored = apply_patch_bytes(&old, &patch).unwrap();
            assert_eq!(restored, new);
            assert_eq!(bytes_to_hex_lower(&sha256_raw(&restored)), meta.to_sha256);
            // Shifted rel32 targets must compress to < 5% of target size (> 95% bandwidth savings!).
            assert!(
                meta.savings_pct > 95.0,
                "expected >95% savings for {:?}, got {:.2}% ({} bytes / {} bytes)",
                codec,
                meta.savings_pct,
                patch.len(),
                new.len()
            );
        }
    }

    #[test]
    fn tampered_patch_wrong_source_and_corrupt_streams_are_rejected() {
        let old = b"DMRun native binary v0.1.2 payload with plenty of bytes for delta testing 1234567890";
        let new = b"DMRun native binary v0.1.3 payload with updated bytes for delta testing 0987654321!";
        let patch = create_patch_bytes(old, new).unwrap();

        // 1. Wrong source binary -> rejected before applying
        let mut wrong_old = old.to_vec();
        wrong_old[0] ^= 0xff;
        let err = apply_patch_bytes(&wrong_old, &patch).unwrap_err();
        assert!(err.contains("Source binary SHA-256 mismatch"), "got: {err}");

        // 2. Wrong source size -> rejected
        let err = apply_patch_bytes(&old[..10], &patch).unwrap_err();
        assert!(err.contains("Source binary size mismatch"), "got: {err}");

        // 3. Bad magic -> rejected
        let mut bad_magic = patch.clone();
        bad_magic[0] = b'X';
        assert!(apply_patch_bytes(old, &bad_magic).unwrap_err().contains("Invalid patch magic"));

        // 4. Tampered to_sha256 -> rejected
        let mut bad_to = patch.clone();
        bad_to[60] ^= 0x01;
        let err = apply_patch_bytes(old, &bad_to).unwrap_err();
        assert!(
            err.contains("Reconstructed target binary SHA-256 mismatch"),
            "got: {err}"
        );

        // 5. Tampered compressed payload -> rejected (decompression or SHA-256 error)
        let mut bad_body = patch.clone();
        let last = bad_body.len() - 1;
        bad_body[last] ^= 0x55;
        assert!(apply_patch_bytes(old, &bad_body).is_err());

        // 6. Trailing junk -> rejected
        let mut junk = patch.clone();
        junk.push(0x00);
        assert!(apply_patch_bytes(old, &junk).unwrap_err().contains("length mismatch"));

        // 7. File-level roundtrip create -> inspect -> apply
        let dir = temp_dir("dmrun-delta-file-test");
        fs::create_dir_all(&dir).unwrap();
        let old_p = dir.join("v1.bin");
        let new_p = dir.join("v2.bin");
        let patch_p = dir.join("v1-to-v2.dmrpatch");
        let out_p = dir.join("restored.bin");
        fs::write(&old_p, old).unwrap();
        fs::write(&new_p, new).unwrap();

        let created = create_patch_file(&old_p, &new_p, &patch_p).unwrap();
        let (_, inspected) = inspect_patch_file(&patch_p).unwrap();
        assert_eq!(created, inspected);
        apply_patch_file(&old_p, &patch_p, &out_p).unwrap();
        assert_eq!(fs::read(&out_p).unwrap(), new);

        let _ = fs::remove_dir_all(&dir);
    }
}
