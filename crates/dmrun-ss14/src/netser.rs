//! Clean-room pure-Rust `SpaceWizards.NetSerializer` (`robust-net8`) codec
//! and `RobustMappedStringSerializer` string table dictionary.
//!
//! Wire conventions match `SpaceWizards.NetSerializer 1.1.1` / `1.2.0` +
//! `RobustToolbox 299.2.2`:
//! - `bool`, `u8`, `i8`: 1 raw byte (`0`/`1` for `bool`).
//! - `u16`, `u32`, `char`: unsigned LEB128 (`varuint32`).
//! - `i16`, `i32`: sign-extended to `i32`, 32-bit ZigZag -> `varuint32`.
//! - `u64`: unsigned LEB128 (`varuint64`).
//! - `i64`: 64-bit ZigZag -> `varuint64`.
//! - `f32`: **fixed 4-byte little-endian**; `f64`: **fixed 8-byte little-endian**.
//! - `Vector2`, `Vector3`, `Vector4`, `Matrix3x2`: raw consecutive `f32_le`s (`NetMathSerializer`).
//! - `Angle`: single `Theta: f64_le` field (`GenericSerializer`).
//! - `string` in RobustToolbox uses `RobustMappedStringSerializer`, which is an
//!   `IDynamicTypeSerializer` — so inside `GenericSerializer`/`ArraySerializer`/
//!   `ListSerializer` fields, `CanCallDirect` is `false` and non-null strings
//!   go through `ObjectSerializer` (`varuint32(string_type_id)` + mapped string
//!   body), while `null` is a single `0x00` byte! Direct `write_mapped_string`
//!   is also provided for `SerializeDirect<string>` and custom callers.

use std::collections::HashMap;
use std::io::Read as _;

use anyhow::{bail, Context, Result};
use blake2::digest::consts::U32;
use blake2::{Blake2b, Digest};
use uuid::Uuid;

type Blake2b256 = Blake2b<U32>;

/// Maximum UTF-8 byte length of a single string in a `RobustMappedStringSerializer` package.
pub const MAX_MAPPED_STRING_BYTES: usize = 420;

/// Sentinel for `null` in `RobustMappedStringSerializer`.
pub const MAPPED_STRING_NULL: u32 = 0;

/// Sentinel for an unmapped string in `RobustMappedStringSerializer`.
pub const MAPPED_STRING_UNMAPPED: u32 = 1;

/// First index offset for mapped strings (`index + 2`).
pub const MAPPED_STRING_FIRST_INDEX: u32 = 2;

/// Defensive allocation cap for incoming client arrays/strings/byte buffers (16 MiB / 1M items).
const MAX_DECODE_BYTES: usize = 16 * 1024 * 1024;
const MAX_DECODE_ITEMS: usize = 1_000_000;
/// Maximum allowed Zstd-decompressed byte size for `MappedStrings::from_package` (64 MiB).
const MAX_DECOMPRESSED_PACKAGE_BYTES: u64 = 64 * 1024 * 1024;

/// Pre-shared string compression dictionary matching RobustToolbox's
/// `RobustMappedStringSerializer.MappedStringDict`.
#[derive(Clone, Debug)]
pub struct MappedStrings {
    strings: Vec<String>,
    lookup: HashMap<String, u32>,
    hash: [u8; 32],
    package: Vec<u8>,
}

impl MappedStrings {
    /// Creates an empty mapped string dictionary (uncompressed payload `[0x00]`).
    pub fn new_empty() -> Self {
        Self::from_strings(std::iter::empty::<&str>())
    }

    /// Builds a deterministic mapped string dictionary from an iterator of strings.
    ///
    /// Strings are deduplicated, filtered to `1..=420` UTF-8 bytes, and sorted
    /// in `.NET StringComparer.Ordinal` (UTF-16 code unit) order so package bytes
    /// and BLAKE2b-256 hash are completely deterministic.
    pub fn from_strings<I, S>(iter: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut strings: Vec<String> = iter
            .into_iter()
            .map(|s| s.as_ref().to_string())
            .filter(|s| !s.is_empty() && s.len() <= MAX_MAPPED_STRING_BYTES)
            .collect();

        // Exact .NET StringComparer.Ordinal ordering (UTF-16 code units).
        strings.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
        strings.dedup();

        let mut lookup = HashMap::with_capacity(strings.len());
        for (idx, s) in strings.iter().enumerate() {
            lookup.insert(s.clone(), idx as u32);
        }

        // Build uncompressed package payload: [varuint32(count)][(varuint32(utf8_len), utf8)...]
        let mut raw = Vec::with_capacity(1 + strings.len() * 16);
        write_varuint32_vec(&mut raw, strings.len() as u32);
        for s in &strings {
            write_varuint32_vec(&mut raw, s.len() as u32);
            raw.extend_from_slice(s.as_bytes());
        }

        let digest = Blake2b256::digest(&raw);
        let mut hash = [0u8; 32];
        hash.copy_from_slice(&digest);

        let package =
            zstd::bulk::compress(&raw, 3).expect("zstd compression of mapped strings must succeed");

        Self {
            strings,
            lookup,
            hash,
            package,
        }
    }

    /// Decodes a Zstd-compressed `MsgMapStrStrings` package and returns both the
    /// reconstructed dictionary and its verified BLAKE2b-256 hash.
    pub fn from_package(compressed: &[u8]) -> Result<(Self, [u8; 32])> {
        let mut decoder = zstd::stream::Decoder::new(compressed)
            .context("failed to initialize Zstd decoder for mapped strings package")?;
        let mut raw = Vec::new();
        decoder
            .by_ref()
            .take(MAX_DECOMPRESSED_PACKAGE_BYTES + 1)
            .read_to_end(&mut raw)
            .context("failed to Zstd-decompress mapped strings package")?;
        if raw.len() as u64 > MAX_DECOMPRESSED_PACKAGE_BYTES {
            bail!(
                "mapped strings package decompressed size exceeds {MAX_DECOMPRESSED_PACKAGE_BYTES} byte limit"
            );
        }

        let digest = Blake2b256::digest(&raw);
        let mut hash = [0u8; 32];
        hash.copy_from_slice(&digest);

        let mut pos = 0usize;
        let count = read_varuint32_slice(&raw, &mut pos)? as usize;
        if count > MAX_DECODE_ITEMS {
            bail!("mapped strings package count {count} exceeds cap");
        }

        let prealloc = count.min(raw.len().saturating_sub(pos)).min(4096);
        let mut strings = Vec::with_capacity(prealloc);
        let mut lookup = HashMap::with_capacity(prealloc);
        for i in 0..count {
            let len = read_varuint32_slice(&raw, &mut pos)? as usize;
            if len > MAX_MAPPED_STRING_BYTES {
                bail!("mapped string entry length {len} exceeds {MAX_MAPPED_STRING_BYTES}");
            }
            if pos + len > raw.len() {
                bail!("mapped strings package truncated at entry {i}");
            }
            let s = std::str::from_utf8(&raw[pos..pos + len])
                .context("invalid UTF-8 in mapped strings package")?
                .to_string();
            pos += len;
            lookup.insert(s.clone(), i as u32);
            strings.push(s);
        }

        let dict = Self {
            strings,
            lookup,
            hash,
            package: compressed.to_vec(),
        };
        Ok((dict, hash))
    }

    /// 32-byte BLAKE2b-256 hash over the uncompressed string package (sent in `MsgMapStrServerHandshake`).
    #[inline]
    pub fn hash(&self) -> &[u8; 32] {
        &self.hash
    }

    /// Zstd-compressed string package bytes (sent in `MsgMapStrStrings`).
    #[inline]
    pub fn package(&self) -> &[u8] {
        &self.package
    }

    /// Number of mapped strings in the dictionary.
    #[inline]
    pub fn len(&self) -> usize {
        self.strings.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.strings.is_empty()
    }

    /// Looks up the zero-based dictionary index of a string.
    #[inline]
    pub fn lookup(&self, s: &str) -> Option<u32> {
        self.lookup.get(s).copied()
    }

    /// Retrieves a string by its zero-based dictionary index.
    #[inline]
    pub fn get(&self, index: usize) -> Option<&str> {
        self.strings.get(index).map(String::as_str)
    }
}

impl Default for MappedStrings {
    fn default() -> Self {
        Self::new_empty()
    }
}

/// Byte-level `SpaceWizards.NetSerializer` encoder.
#[derive(Debug)]
pub struct NetSerWriter<'a> {
    buf: Vec<u8>,
    mapped_strings: &'a MappedStrings,
}

impl<'a> NetSerWriter<'a> {
    #[inline]
    pub fn new(mapped_strings: &'a MappedStrings) -> Self {
        Self {
            buf: Vec::new(),
            mapped_strings,
        }
    }

    #[inline]
    pub fn with_capacity(mapped_strings: &'a MappedStrings, capacity: usize) -> Self {
        Self {
            buf: Vec::with_capacity(capacity),
            mapped_strings,
        }
    }

    /// Creates a writer reusing a caller-owned buffer (clears existing contents while keeping capacity).
    #[inline]
    pub fn from_vec(mapped_strings: &'a MappedStrings, mut buf: Vec<u8>) -> Self {
        buf.clear();
        Self {
            buf,
            mapped_strings,
        }
    }

    #[inline]
    pub fn mapped_strings(&self) -> &'a MappedStrings {
        self.mapped_strings
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        &self.buf
    }

    #[inline]
    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }

    #[inline]
    pub fn write_raw_bytes(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    #[inline]
    pub fn write_bool(&mut self, v: bool) {
        self.buf.push(u8::from(v));
    }

    #[inline]
    pub fn write_u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    #[inline]
    pub fn write_i8(&mut self, v: i8) {
        self.buf.push(v as u8);
    }

    /// Unsigned 32-bit LEB128 (`Primitives.WritePrimitive(Stream, uint)`).
    #[inline]
    pub fn write_varuint32(&mut self, v: u32) {
        write_varuint32_vec(&mut self.buf, v);
    }

    /// Unsigned 64-bit LEB128 (`Primitives.WritePrimitive(Stream, ulong)`).
    #[inline]
    pub fn write_varuint64(&mut self, v: u64) {
        write_varuint64_vec(&mut self.buf, v);
    }

    #[inline]
    pub fn write_u16(&mut self, v: u16) {
        self.write_varuint32(u32::from(v));
    }

    #[inline]
    pub fn write_u32(&mut self, v: u32) {
        self.write_varuint32(v);
    }

    /// C# `char` (UTF-16 code unit) encoded as `varuint32`.
    #[inline]
    pub fn write_char_u16(&mut self, v: u16) {
        self.write_varuint32(u32::from(v));
    }

    /// Rust `char` (must be BMP `<= 0xFFFF` to match C# `System.Char`).
    #[inline]
    pub fn write_char(&mut self, c: char) -> Result<()> {
        let code = c as u32;
        if code > u16::MAX as u32 {
            bail!("C# System.Char cannot represent non-BMP scalar U+{code:04X}");
        }
        self.write_varuint32(code);
        Ok(())
    }

    /// C# `short`: sign-extended to `i32`, ZigZag-encoded as `varuint32`.
    #[inline]
    pub fn write_i16(&mut self, v: i16) {
        self.write_i32(i32::from(v));
    }

    /// C# `int`: 32-bit ZigZag -> `varuint32`.
    #[inline]
    pub fn write_i32(&mut self, v: i32) {
        let zz = ((v << 1) ^ (v >> 31)) as u32;
        self.write_varuint32(zz);
    }

    #[inline]
    pub fn write_u64(&mut self, v: u64) {
        self.write_varuint64(v);
    }

    /// C# `long`: 64-bit ZigZag -> `varuint64`.
    #[inline]
    pub fn write_i64(&mut self, v: i64) {
        let zz = ((v << 1) ^ (v >> 63)) as u64;
        self.write_varuint64(zz);
    }

    /// Fixed 4-byte IEEE-754 little-endian `float` (`System.Single`).
    #[inline]
    pub fn write_f32(&mut self, v: f32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    /// Fixed 8-byte IEEE-754 little-endian `double` (`System.Double`).
    #[inline]
    pub fn write_f64(&mut self, v: f64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    /// `System.Numerics.Vector2` (`NetMathSerializer`: 2 consecutive `f32_le`s).
    #[inline]
    pub fn write_vec2(&mut self, x: f32, y: f32) {
        self.write_f32(x);
        self.write_f32(y);
    }

    /// `System.Numerics.Vector3` (`NetMathSerializer`: 3 consecutive `f32_le`s).
    #[inline]
    pub fn write_vec3(&mut self, x: f32, y: f32, z: f32) {
        self.write_f32(x);
        self.write_f32(y);
        self.write_f32(z);
    }

    /// `System.Numerics.Vector4` (`NetMathSerializer`: 4 consecutive `f32_le`s).
    #[inline]
    pub fn write_vec4(&mut self, x: f32, y: f32, z: f32, w: f32) {
        self.write_f32(x);
        self.write_f32(y);
        self.write_f32(z);
        self.write_f32(w);
    }

    /// `System.Numerics.Matrix3x2` (`NetMathSerializer`: 6 consecutive `f32_le`s).
    #[inline]
    pub fn write_matrix3x2(&mut self, m: [f32; 6]) {
        for f in m {
            self.write_f32(f);
        }
    }

    /// `Robust.Shared.Maths.Angle` (`GenericSerializer`: single `Theta: System.Double` field).
    #[inline]
    pub fn write_angle(&mut self, theta_radians: f64) {
        self.write_f64(theta_radians);
    }

    /// `Robust.Shared.Maths.Vector2i` (`GenericSerializer`: `X: i32`, `Y: i32`).
    #[inline]
    pub fn write_vec2i(&mut self, x: i32, y: i32) {
        self.write_i32(x);
        self.write_i32(y);
    }

    /// `Robust.Shared.Maths.Color` (`GenericSerializer`: `A, B, G, R` as `f32_le` — Ordinal order!).
    #[inline]
    pub fn write_color_rgba_f32(&mut self, r: f32, g: f32, b: f32, a: f32) {
        self.write_f32(a);
        self.write_f32(b);
        self.write_f32(g);
        self.write_f32(r);
    }

    /// Raw `NetSerializer.Primitives.WritePrimitive(Stream, string)`:
    /// - `None` -> `0`
    /// - `Some("")` -> `1`
    /// - `Some(s)` -> `varuint32(utf8_len + 1)`, `varuint32(utf16_code_units)`, raw UTF-8 bytes
    pub fn write_raw_netser_string(&mut self, value: Option<&str>) {
        match value {
            None => self.write_varuint32(0),
            Some("") => self.write_varuint32(1),
            Some(s) => {
                let utf8_len = s.len() as u32;
                let utf16_units = s.encode_utf16().count() as u32;
                self.write_varuint32(utf8_len + 1);
                self.write_varuint32(utf16_units);
                self.buf.extend_from_slice(s.as_bytes());
            }
        }
    }

    /// Direct `RobustMappedStringSerializer.WriteMappedString`:
    /// - `None` -> `0`
    /// - `Some(s)` in dictionary at `idx` -> `varuint32(idx + 2)`
    /// - `Some(s)` unmapped -> `varuint32(1)` + `write_raw_netser_string(Some(s))`
    pub fn write_mapped_string(&mut self, value: Option<&str>) {
        match value {
            None => self.write_varuint32(MAPPED_STRING_NULL),
            Some(s) => {
                if let Some(idx) = self.mapped_strings.lookup(s) {
                    self.write_varuint32(idx + MAPPED_STRING_FIRST_INDEX);
                } else {
                    self.write_varuint32(MAPPED_STRING_UNMAPPED);
                    self.write_raw_netser_string(Some(s));
                }
            }
        }
    }

    /// Serializes a `System.String` field or element inside a `GenericSerializer`,
    /// `ArraySerializer`, or `ListSerializer` container.
    ///
    /// Because `RobustMappedStringSerializer` implements `IDynamicTypeSerializer`
    /// (not `IStaticTypeSerializer`), `NetSerializer`'s `CanCallDirect` is `false`
    /// for `System.String`, so `ObjectSerializer` emits `0` for `null` and
    /// `varuint32(string_type_id)` followed by `WriteMappedString` for non-null strings.
    pub fn write_mapped_string_field(&mut self, value: Option<&str>, string_type_id: u32) {
        match value {
            None => self.write_varuint32(0),
            Some(s) => {
                self.write_varuint32(string_type_id);
                self.write_mapped_string(Some(s));
            }
        }
    }

    /// `System.Nullable<T>` (`NullableSerializer`: `bool has_value` + optional `T`).
    pub fn write_nullable<T, F>(&mut self, value: Option<T>, write_inner: F)
    where
        F: FnOnce(&mut Self, T),
    {
        match value {
            None => self.write_bool(false),
            Some(v) => {
                self.write_bool(true);
                write_inner(self, v);
            }
        }
    }

    /// Direct `T[]` (`ArraySerializer`): `0` = null, else `varuint32(len + 1)` + elements.
    pub fn write_array<T, F>(&mut self, items: Option<&[T]>, mut write_elem: F)
    where
        F: FnMut(&mut Self, &T),
    {
        match items {
            None => self.write_varuint32(0),
            Some(slice) => {
                self.write_varuint32(slice.len() as u32 + 1);
                for item in slice {
                    write_elem(self, item);
                }
            }
        }
    }

    /// Direct `List<T>` (`ListSerializer`): `0` = null, else `varuint32(len + 1)` + elements.
    #[inline]
    pub fn write_list<T, F>(&mut self, items: Option<&[T]>, write_elem: F)
    where
        F: FnMut(&mut Self, &T),
    {
        self.write_array(items, write_elem);
    }

    /// `List<T>` field inside a `GenericSerializer` (non-sealed -> `ObjectSerializer`
    /// writes `0` if null, else `varuint32(list_type_id)` + `varuint32(len + 1)` + elements).
    pub fn write_list_field<T, F>(
        &mut self,
        items: Option<&[T]>,
        list_type_id: u32,
        write_elem: F,
    ) where
        F: FnMut(&mut Self, &T),
    {
        match items {
            None => self.write_varuint32(0),
            Some(slice) => {
                self.write_varuint32(list_type_id);
                self.write_array(Some(slice), write_elem);
            }
        }
    }

    /// `HashSet<T>` field inside a `GenericSerializer`:
    /// `ObjectSerializer` writes `varuint32(hashset_type_id)`, then `HashSetSerializer`
    /// calls `serializer.Serialize(stream, T[])` which writes `varuint32(array_type_id)`
    /// + `varuint32(len + 1)` + elements.
    pub fn write_hashset_field<T, F>(
        &mut self,
        items: Option<&[T]>,
        hashset_type_id: u32,
        array_type_id: u32,
        write_elem: F,
    ) where
        F: FnMut(&mut Self, &T),
    {
        match items {
            None => self.write_varuint32(0),
            Some(slice) => {
                self.write_varuint32(hashset_type_id);
                self.write_varuint32(array_type_id);
                self.write_array(Some(slice), write_elem);
            }
        }
    }

    /// `Dictionary<K, V>` field inside a `GenericSerializer`:
    /// `ObjectSerializer` writes `varuint32(dict_type_id)`, then `DictionarySerializer`
    /// calls `serializer.Serialize(stream, KeyValuePair<K, V>[])` which writes
    /// `varuint32(kvp_array_type_id)` + `varuint32(len + 1)` + `(key, value)` pairs.
    pub fn write_dict_field<K, V, FK, FV>(
        &mut self,
        entries: Option<&[(K, V)]>,
        dict_type_id: u32,
        kvp_array_type_id: u32,
        mut write_key: FK,
        mut write_val: FV,
    ) where
        FK: FnMut(&mut Self, &K),
        FV: FnMut(&mut Self, &V),
    {
        match entries {
            None => self.write_varuint32(0),
            Some(slice) => {
                self.write_varuint32(dict_type_id);
                self.write_varuint32(kvp_array_type_id);
                self.write_varuint32(slice.len() as u32 + 1);
                for (k, v) in slice {
                    write_key(self, k);
                    write_val(self, v);
                }
            }
        }
    }

    /// Direct `byte[]` (`PrimitivesSerializer`): `0` = null, else `varuint32(len + 1)` + raw bytes.
    pub fn write_bytes(&mut self, bytes: Option<&[u8]>) {
        match bytes {
            None => self.write_varuint32(0),
            Some(b) => {
                self.write_varuint32(b.len() as u32 + 1);
                self.buf.extend_from_slice(b);
            }
        }
    }

    /// Polymorphic `ObjectSerializer` field/root (`0` = null, else `varuint32(type_id)` + body).
    pub fn write_polymorphic<F>(&mut self, type_id: Option<u32>, write_body: F)
    where
        F: FnOnce(&mut Self),
    {
        match type_id {
            None => self.write_varuint32(0),
            Some(tid) => {
                self.write_varuint32(tid);
                write_body(self);
            }
        }
    }

    /// `System.Guid` (`GenericSerializer`: fields sorted by `StringComparer.Ordinal`:
    /// `_a: i32(zigzag)`, `_b: i16(zigzag)`, `_c: i16(zigzag)`, `_d.._k: 8 × u8`).
    pub fn write_guid_netser(&mut self, id: Uuid) {
        let (d1, d2, d3, d4) = id.as_fields();
        self.write_i32(d1 as i32);
        self.write_i16(d2 as i16);
        self.write_i16(d3 as i16);
        self.buf.extend_from_slice(d4);
    }

    /// `System.TimeSpan` (`GenericSerializer`: single `_ticks: i64(zigzag)` field).
    #[inline]
    pub fn write_timespan(&mut self, ticks_100ns: i64) {
        self.write_i64(ticks_100ns);
    }
}

/// Byte-level `SpaceWizards.NetSerializer` decoder.
#[derive(Clone, Debug)]
pub struct NetSerReader<'a> {
    buf: &'a [u8],
    pos: usize,
    mapped_strings: &'a MappedStrings,
}

impl<'a> NetSerReader<'a> {
    #[inline]
    pub fn new(buf: &'a [u8], mapped_strings: &'a MappedStrings) -> Self {
        Self {
            buf,
            pos: 0,
            mapped_strings,
        }
    }

    #[inline]
    pub fn pos(&self) -> usize {
        self.pos
    }

    #[inline]
    pub fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    #[inline]
    pub fn read_raw_bytes(&mut self, len: usize) -> Result<&'a [u8]> {
        if len > MAX_DECODE_BYTES {
            bail!("NetSerReader requested {len} bytes exceeding cap {MAX_DECODE_BYTES}");
        }
        if self.remaining() < len {
            bail!(
                "NetSerReader EOF reading {len} bytes (remaining {})",
                self.remaining()
            );
        }
        let slice = &self.buf[self.pos..self.pos + len];
        self.pos += len;
        Ok(slice)
    }

    #[inline]
    pub fn read_u8(&mut self) -> Result<u8> {
        if self.pos >= self.buf.len() {
            bail!("NetSerReader EOF reading u8 at {}", self.pos);
        }
        let b = self.buf[self.pos];
        self.pos += 1;
        Ok(b)
    }

    #[inline]
    pub fn read_i8(&mut self) -> Result<i8> {
        Ok(self.read_u8()? as i8)
    }

    #[inline]
    pub fn read_bool(&mut self) -> Result<bool> {
        Ok(self.read_u8()? != 0)
    }

    #[inline]
    pub fn read_varuint32(&mut self) -> Result<u32> {
        read_varuint32_slice(self.buf, &mut self.pos)
    }

    #[inline]
    pub fn read_varuint64(&mut self) -> Result<u64> {
        read_varuint64_slice(self.buf, &mut self.pos)
    }

    #[inline]
    pub fn read_u16(&mut self) -> Result<u16> {
        let v = self.read_varuint32()?;
        u16::try_from(v).map_err(|_| anyhow::anyhow!("NetSerReader u16 overflow: {v}"))
    }

    #[inline]
    pub fn read_u32(&mut self) -> Result<u32> {
        self.read_varuint32()
    }

    #[inline]
    pub fn read_char_u16(&mut self) -> Result<u16> {
        self.read_u16()
    }

    #[inline]
    pub fn read_char(&mut self) -> Result<char> {
        let unit = self.read_char_u16()?;
        char::from_u32(u32::from(unit))
            .ok_or_else(|| anyhow::anyhow!("NetSerReader invalid UTF-16 char 0x{unit:04X}"))
    }

    #[inline]
    pub fn read_i32(&mut self) -> Result<i32> {
        let zz = self.read_varuint32()?;
        Ok(((zz >> 1) as i32) ^ -((zz & 1) as i32))
    }

    #[inline]
    pub fn read_i16(&mut self) -> Result<i16> {
        let v = self.read_i32()?;
        i16::try_from(v).map_err(|_| anyhow::anyhow!("NetSerReader i16 overflow: {v}"))
    }

    #[inline]
    pub fn read_u64(&mut self) -> Result<u64> {
        self.read_varuint64()
    }

    #[inline]
    pub fn read_i64(&mut self) -> Result<i64> {
        let zz = self.read_varuint64()?;
        Ok(((zz >> 1) as i64) ^ -((zz & 1) as i64))
    }

    #[inline]
    pub fn read_f32(&mut self) -> Result<f32> {
        let b = self.read_raw_bytes(4)?;
        Ok(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    #[inline]
    pub fn read_f64(&mut self) -> Result<f64> {
        let b = self.read_raw_bytes(8)?;
        Ok(f64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    #[inline]
    pub fn read_vec2(&mut self) -> Result<[f32; 2]> {
        Ok([self.read_f32()?, self.read_f32()?])
    }

    #[inline]
    pub fn read_vec3(&mut self) -> Result<[f32; 3]> {
        Ok([self.read_f32()?, self.read_f32()?, self.read_f32()?])
    }

    #[inline]
    pub fn read_vec4(&mut self) -> Result<[f32; 4]> {
        Ok([
            self.read_f32()?,
            self.read_f32()?,
            self.read_f32()?,
            self.read_f32()?,
        ])
    }

    #[inline]
    pub fn read_matrix3x2(&mut self) -> Result<[f32; 6]> {
        Ok([
            self.read_f32()?,
            self.read_f32()?,
            self.read_f32()?,
            self.read_f32()?,
            self.read_f32()?,
            self.read_f32()?,
        ])
    }

    #[inline]
    pub fn read_angle(&mut self) -> Result<f64> {
        self.read_f64()
    }

    #[inline]
    pub fn read_vec2i(&mut self) -> Result<(i32, i32)> {
        Ok((self.read_i32()?, self.read_i32()?))
    }

    #[inline]
    pub fn read_color_rgba_f32(&mut self) -> Result<[f32; 4]> {
        let a = self.read_f32()?;
        let b = self.read_f32()?;
        let g = self.read_f32()?;
        let r = self.read_f32()?;
        Ok([r, g, b, a])
    }

    /// Reads raw `NetSerializer.Primitives.ReadPrimitive(Stream, out string)`.
    pub fn read_raw_netser_string(&mut self) -> Result<Option<String>> {
        let total_bytes = self.read_varuint32()?;
        if total_bytes == 0 {
            return Ok(None);
        }
        if total_bytes == 1 {
            return Ok(Some(String::new()));
        }
        let byte_len = (total_bytes - 1) as usize;
        let expected_utf16_units = self.read_varuint32()? as usize;
        let bytes = self.read_raw_bytes(byte_len)?;
        let s = std::str::from_utf8(bytes)
            .context("NetSerReader invalid UTF-8 string")?
            .to_string();
        let actual_utf16_units = s.encode_utf16().count();
        if actual_utf16_units != expected_utf16_units {
            bail!(
                "NetSerReader UTF-16 unit count mismatch: header={expected_utf16_units}, actual={actual_utf16_units}"
            );
        }
        Ok(Some(s))
    }

    /// Reads direct `RobustMappedStringSerializer.ReadMappedString`.
    pub fn read_mapped_string(&mut self) -> Result<Option<String>> {
        let idx = self.read_varuint32()?;
        if idx == MAPPED_STRING_NULL {
            return Ok(None);
        }
        if idx == MAPPED_STRING_UNMAPPED {
            return self.read_raw_netser_string();
        }
        let dict_idx = (idx - MAPPED_STRING_FIRST_INDEX) as usize;
        let s = self.mapped_strings.get(dict_idx).ok_or_else(|| {
            anyhow::anyhow!("NetSerReader mapped string index {dict_idx} out of bounds")
        })?;
        Ok(Some(s.to_string()))
    }

    /// Reads a `System.String` field/element encoded via `ObjectSerializer`
    /// (`0` = null, else `varuint32(string_type_id)` + `ReadMappedString`).
    pub fn read_mapped_string_field(&mut self, expected_string_type_id: u32) -> Result<Option<String>> {
        let tid = self.read_varuint32()?;
        if tid == 0 {
            return Ok(None);
        }
        if tid != expected_string_type_id {
            bail!(
                "NetSerReader expected System.String TypeID {expected_string_type_id}, got {tid}"
            );
        }
        self.read_mapped_string()
    }

    pub fn read_nullable<T, F>(&mut self, read_inner: F) -> Result<Option<T>>
    where
        F: FnOnce(&mut Self) -> Result<T>,
    {
        if self.read_bool()? {
            Ok(Some(read_inner(self)?))
        } else {
            Ok(None)
        }
    }

    pub fn read_array<T, F>(&mut self, mut read_elem: F) -> Result<Option<Vec<T>>>
    where
        F: FnMut(&mut Self) -> Result<T>,
    {
        let raw_len = self.read_varuint32()?;
        if raw_len == 0 {
            return Ok(None);
        }
        let len = (raw_len - 1) as usize;
        if len > MAX_DECODE_ITEMS {
            bail!("NetSerReader array length {len} exceeds cap {MAX_DECODE_ITEMS}");
        }
        let mut out = Vec::with_capacity(len.min(self.remaining()).min(4096));
        for _ in 0..len {
            out.push(read_elem(self)?);
        }
        Ok(Some(out))
    }

    #[inline]
    pub fn read_list<T, F>(&mut self, read_elem: F) -> Result<Option<Vec<T>>>
    where
        F: FnMut(&mut Self) -> Result<T>,
    {
        self.read_array(read_elem)
    }

    pub fn read_list_field<T, F>(
        &mut self,
        expected_list_type_id: u32,
        read_elem: F,
    ) -> Result<Option<Vec<T>>>
    where
        F: FnMut(&mut Self) -> Result<T>,
    {
        let tid = self.read_varuint32()?;
        if tid == 0 {
            return Ok(None);
        }
        if tid != expected_list_type_id {
            bail!("NetSerReader expected List TypeID {expected_list_type_id}, got {tid}");
        }
        self.read_list(read_elem)
    }

    pub fn read_hashset_field<T, F>(
        &mut self,
        expected_hashset_type_id: u32,
        expected_array_type_id: u32,
        read_elem: F,
    ) -> Result<Option<Vec<T>>>
    where
        F: FnMut(&mut Self) -> Result<T>,
    {
        let tid = self.read_varuint32()?;
        if tid == 0 {
            return Ok(None);
        }
        if tid != expected_hashset_type_id {
            bail!(
                "NetSerReader expected HashSet TypeID {expected_hashset_type_id}, got {tid}"
            );
        }
        let arr_tid = self.read_varuint32()?;
        if arr_tid == 0 {
            return Ok(None);
        }
        if arr_tid != expected_array_type_id {
            bail!(
                "NetSerReader expected HashSet inner array TypeID {expected_array_type_id}, got {arr_tid}"
            );
        }
        self.read_array(read_elem)
    }

    pub fn read_dict_field<K, V, FK, FV>(
        &mut self,
        expected_dict_type_id: u32,
        expected_kvp_array_type_id: u32,
        mut read_key: FK,
        mut read_val: FV,
    ) -> Result<Option<Vec<(K, V)>>>
    where
        FK: FnMut(&mut Self) -> Result<K>,
        FV: FnMut(&mut Self) -> Result<V>,
    {
        let tid = self.read_varuint32()?;
        if tid == 0 {
            return Ok(None);
        }
        if tid != expected_dict_type_id {
            bail!("NetSerReader expected Dictionary TypeID {expected_dict_type_id}, got {tid}");
        }
        let arr_tid = self.read_varuint32()?;
        if arr_tid == 0 {
            return Ok(None);
        }
        if arr_tid != expected_kvp_array_type_id {
            bail!(
                "NetSerReader expected Dictionary KVP[] TypeID {expected_kvp_array_type_id}, got {arr_tid}"
            );
        }
        self.read_array(|r| {
            let k = read_key(r)?;
            let v = read_val(r)?;
            Ok((k, v))
        })
    }

    pub fn read_bytes(&mut self) -> Result<Option<Vec<u8>>> {
        let raw_len = self.read_varuint32()?;
        if raw_len == 0 {
            return Ok(None);
        }
        let len = (raw_len - 1) as usize;
        Ok(Some(self.read_raw_bytes(len)?.to_vec()))
    }

    /// Reads the leading polymorphic TypeID (`None` for `0` / null, `Some(tid)` otherwise).
    pub fn read_polymorphic_type_id(&mut self) -> Result<Option<u32>> {
        let tid = self.read_varuint32()?;
        if tid == 0 {
            Ok(None)
        } else {
            Ok(Some(tid))
        }
    }

    pub fn read_guid_netser(&mut self) -> Result<Uuid> {
        let a = self.read_i32()? as u32;
        let b = self.read_i16()? as u16;
        let c = self.read_i16()? as u16;
        let tail = self.read_raw_bytes(8)?;
        let d4 = [
            tail[0], tail[1], tail[2], tail[3], tail[4], tail[5], tail[6], tail[7],
        ];
        Ok(Uuid::from_fields(a, b, c, &d4))
    }

    #[inline]
    pub fn read_timespan(&mut self) -> Result<i64> {
        self.read_i64()
    }
}

#[inline]
fn write_varuint32_vec(buf: &mut Vec<u8>, mut value: u32) {
    while value >= 0x80 {
        buf.push((value as u8) | 0x80);
        value >>= 7;
    }
    buf.push(value as u8);
}

#[inline]
fn write_varuint64_vec(buf: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        buf.push((value as u8) | 0x80);
        value >>= 7;
    }
    buf.push(value as u8);
}

#[inline]
fn read_varuint32_slice(buf: &[u8], pos: &mut usize) -> Result<u32> {
    let mut result: u32 = 0;
    let mut shift: u32 = 0;
    while shift < 32 {
        if *pos >= buf.len() {
            bail!("NetSerReader EOF reading varuint32 at {}", *pos);
        }
        let b = buf[*pos];
        *pos += 1;
        result |= u32::from(b & 0x7F) << shift;
        if (b & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
    }
    bail!("NetSerReader varuint32 overflow")
}

#[inline]
fn read_varuint64_slice(buf: &[u8], pos: &mut usize) -> Result<u64> {
    let mut result: u64 = 0;
    let mut shift: u32 = 0;
    while shift < 64 {
        if *pos >= buf.len() {
            bail!("NetSerReader EOF reading varuint64 at {}", *pos);
        }
        let b = buf[*pos];
        *pos += 1;
        result |= u64::from(b & 0x7F) << shift;
        if (b & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
    }
    bail!("NetSerReader varuint64 overflow")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_all_primitives_and_math_types() {
        let dict = MappedStrings::new_empty();
        let mut w = NetSerWriter::new(&dict);

        w.write_bool(false);
        w.write_bool(true);
        w.write_u8(0xFE);
        w.write_i8(-42);
        w.write_char('Z').unwrap();
        w.write_u16(0xABCD);
        w.write_i16(-25924);
        w.write_i16(i16::MIN);
        w.write_i16(i16::MAX);
        w.write_u32(0x1234_5678);
        w.write_u32(u32::MAX);
        w.write_i32(-987_654_321);
        w.write_i32(i32::MIN);
        w.write_i32(i32::MAX);
        w.write_u64(0xDEAD_BEEF_CAFE_BABE);
        w.write_u64(u64::MAX);
        w.write_i64(-1_234_567_890_123_456);
        w.write_i64(i64::MIN);
        w.write_i64(i64::MAX);
        w.write_f32(3.25);
        w.write_f64(-12345.625);
        w.write_vec2(1.5, -2.5);
        w.write_vec3(1.0, 2.0, 3.0);
        w.write_vec4(4.0, 5.0, 6.0, 7.0);
        w.write_matrix3x2([1.0, 0.0, 0.0, 1.0, 10.0, -5.0]);
        w.write_angle(std::f64::consts::FRAC_PI_2);
        w.write_timespan(12345);

        let mut r = NetSerReader::new(w.as_bytes(), &dict);
        assert!(!r.read_bool().unwrap());
        assert!(r.read_bool().unwrap());
        assert_eq!(r.read_u8().unwrap(), 0xFE);
        assert_eq!(r.read_i8().unwrap(), -42);
        assert_eq!(r.read_char().unwrap(), 'Z');
        assert_eq!(r.read_u16().unwrap(), 0xABCD);
        assert_eq!(r.read_i16().unwrap(), -25924);
        assert_eq!(r.read_i16().unwrap(), i16::MIN);
        assert_eq!(r.read_i16().unwrap(), i16::MAX);
        assert_eq!(r.read_u32().unwrap(), 0x1234_5678);
        assert_eq!(r.read_u32().unwrap(), u32::MAX);
        assert_eq!(r.read_i32().unwrap(), -987_654_321);
        assert_eq!(r.read_i32().unwrap(), i32::MIN);
        assert_eq!(r.read_i32().unwrap(), i32::MAX);
        assert_eq!(r.read_u64().unwrap(), 0xDEAD_BEEF_CAFE_BABE);
        assert_eq!(r.read_u64().unwrap(), u64::MAX);
        assert_eq!(r.read_i64().unwrap(), -1_234_567_890_123_456);
        assert_eq!(r.read_i64().unwrap(), i64::MIN);
        assert_eq!(r.read_i64().unwrap(), i64::MAX);
        assert_eq!(r.read_f32().unwrap(), 3.25);
        assert_eq!(r.read_f64().unwrap(), -12345.625);
        assert_eq!(r.read_vec2().unwrap(), [1.5, -2.5]);
        assert_eq!(r.read_vec3().unwrap(), [1.0, 2.0, 3.0]);
        assert_eq!(r.read_vec4().unwrap(), [4.0, 5.0, 6.0, 7.0]);
        assert_eq!(
            r.read_matrix3x2().unwrap(),
            [1.0, 0.0, 0.0, 1.0, 10.0, -5.0]
        );
        assert_eq!(r.read_angle().unwrap(), std::f64::consts::FRAC_PI_2);
        assert_eq!(r.read_timespan().unwrap(), 12345);
        assert_eq!(r.remaining(), 0);
    }

    #[test]
    fn verifies_exact_utf16_surrogate_and_cjk_string_encoding() {
        let dict = MappedStrings::new_empty();
        // "A🚀中":
        //   'A'  -> 1 UTF-8 byte, 1 UTF-16 unit
        //   '🚀' -> 4 UTF-8 bytes, 2 UTF-16 units (surrogate pair!)
        //   '中' -> 3 UTF-8 bytes, 1 UTF-16 unit
        // Total: 8 UTF-8 bytes -> header utf8_len+1 = 9; utf16_units = 4!
        let sample = "A🚀中";
        assert_eq!(sample.len(), 8);
        assert_eq!(sample.encode_utf16().count(), 4);

        let mut w = NetSerWriter::new(&dict);
        w.write_raw_netser_string(None);
        w.write_raw_netser_string(Some(""));
        w.write_raw_netser_string(Some(sample));

        let bytes = w.as_bytes();
        assert_eq!(bytes[0], 0); // null
        assert_eq!(bytes[1], 1); // empty string
        assert_eq!(bytes[2], 9); // utf8_len(8) + 1
        assert_eq!(bytes[3], 4); // utf16 code units = 4
        assert_eq!(&bytes[4..], sample.as_bytes());

        let mut r = NetSerReader::new(bytes, &dict);
        assert_eq!(r.read_raw_netser_string().unwrap(), None);
        assert_eq!(r.read_raw_netser_string().unwrap().as_deref(), Some(""));
        assert_eq!(r.read_raw_netser_string().unwrap().as_deref(), Some(sample));
        assert_eq!(r.remaining(), 0);
    }

    #[test]
    fn verifies_guid_netser_matches_empirical_spacewizards_bytes() {
        // Empirical bytes from SpaceWizards.NetSerializer 1.1.1 for
        // Guid.Parse("12345678-9abc-def0-1234-56789abcdef0"):
        // F0 D9 A2 A3 02  87 95 03  9F 84 01  12 34 56 78 9A BC DE F0
        let id = Uuid::parse_str("12345678-9abc-def0-1234-56789abcdef0").unwrap();
        let dict = MappedStrings::new_empty();
        let mut w = NetSerWriter::new(&dict);
        w.write_guid_netser(id);

        let expected: &[u8] = &[
            0xF0, 0xD9, 0xA2, 0xA3, 0x02, // _a = 0x12345678
            0x87, 0x95, 0x03, // _b = -25924 (i16 sign-extended -> zigzag32)
            0x9F, 0x84, 0x01, // _c = -8464
            0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC, 0xDE, 0xF0, // _d.._k
        ];
        assert_eq!(w.as_bytes(), expected);

        let mut r = NetSerReader::new(w.as_bytes(), &dict);
        assert_eq!(r.read_guid_netser().unwrap(), id);
        assert_eq!(r.remaining(), 0);
    }

    #[test]
    fn roundtrips_mapped_strings_empty_and_seeded_packages() {
        // Empty dictionary: uncompressed [0x00]
        let empty = MappedStrings::new_empty();
        assert!(empty.is_empty());
        let expected_empty_hash = Blake2b256::digest([0x00u8]);
        assert_eq!(empty.hash().as_slice(), expected_empty_hash.as_slice());
        let (reloaded_empty, hash_empty) = MappedStrings::from_package(empty.package()).unwrap();
        assert_eq!(&hash_empty, empty.hash());
        assert!(reloaded_empty.is_empty());

        // Seeded dictionary with DM icon states & component names
        let seeded = MappedStrings::from_strings([
            "DMISprite",
            "floor",
            "wall",
            "floor", // duplicate deduplicated
            "airlock_open",
        ]);
        assert_eq!(seeded.len(), 4);
        assert_eq!(seeded.lookup("DMISprite"), Some(0)); // 'D' < 'a' in Ordinal!
        assert_eq!(seeded.lookup("airlock_open"), Some(1));
        assert_eq!(seeded.lookup("floor"), Some(2));
        assert_eq!(seeded.lookup("wall"), Some(3));

        let (reloaded, hash) = MappedStrings::from_package(seeded.package()).unwrap();
        assert_eq!(&hash, seeded.hash());
        assert_eq!(reloaded.len(), 4);
        assert_eq!(reloaded.get(2), Some("floor"));

        // Direct mapped strings & ObjectSerializer-wrapped string fields (TypeID 21)
        let mut w = NetSerWriter::new(&seeded);
        w.write_mapped_string(None);
        w.write_mapped_string(Some("floor")); // mapped -> 2 + 2 = 4
        w.write_mapped_string(Some("unmapped_state")); // unmapped -> 1 + raw
        w.write_mapped_string_field(None, 21); // null -> 0
        w.write_mapped_string_field(Some("wall"), 21); // 21, 5
        w.write_mapped_string_field(Some(""), 21); // 21, 1, 1

        let mut r = NetSerReader::new(w.as_bytes(), &reloaded);
        assert_eq!(r.read_mapped_string().unwrap(), None);
        assert_eq!(r.read_mapped_string().unwrap().as_deref(), Some("floor"));
        assert_eq!(
            r.read_mapped_string().unwrap().as_deref(),
            Some("unmapped_state")
        );
        assert_eq!(r.read_mapped_string_field(21).unwrap(), None);
        assert_eq!(
            r.read_mapped_string_field(21).unwrap().as_deref(),
            Some("wall")
        );
        assert_eq!(r.read_mapped_string_field(21).unwrap().as_deref(), Some(""));
        assert_eq!(r.remaining(), 0);
    }

    #[test]
    fn roundtrips_arrays_nullables_containers_and_polymorphic_fields() {
        let dict = MappedStrings::from_strings(["fixture_a"]);
        let mut w = NetSerWriter::new(&dict);

        w.write_nullable(None::<u32>, |w, v| w.write_u32(v));
        w.write_nullable(Some(42u32), |w, v| w.write_u32(v));
        w.write_bytes(None);
        w.write_bytes(Some(&[0xDE, 0xAD, 0xBE, 0xEF]));
        w.write_array(Some(&[10i32, -20, 30]), |w, &v| w.write_i32(v));
        w.write_hashset_field(Some(&[9u16, 29]), 171, 172, |w, &v| w.write_u16(v));
        w.write_dict_field(
            Some(&[((1i32, -2i32), 77u32)]),
            141,
            142,
            |w, &(x, y)| w.write_vec2i(x, y),
            |w, &v| w.write_u32(v),
        );
        w.write_polymorphic(None, |_| {});
        w.write_polymorphic(Some(263), |w| w.write_i32(99));

        let mut r = NetSerReader::new(w.as_bytes(), &dict);
        assert_eq!(r.read_nullable(|r| r.read_u32()).unwrap(), None);
        assert_eq!(r.read_nullable(|r| r.read_u32()).unwrap(), Some(42));
        assert_eq!(r.read_bytes().unwrap(), None);
        assert_eq!(r.read_bytes().unwrap().as_deref(), Some(&[0xDE, 0xAD, 0xBE, 0xEF][..]));
        assert_eq!(
            r.read_array(|r| r.read_i32()).unwrap(),
            Some(vec![10, -20, 30])
        );
        assert_eq!(
            r.read_hashset_field(171, 172, |r| r.read_u16()).unwrap(),
            Some(vec![9, 29])
        );
        assert_eq!(
            r.read_dict_field(141, 142, |r| r.read_vec2i(), |r| r.read_u32()).unwrap(),
            Some(vec![((1, -2), 77)])
        );
        assert_eq!(r.read_polymorphic_type_id().unwrap(), None);
        assert_eq!(r.read_polymorphic_type_id().unwrap(), Some(263));
        assert_eq!(r.read_i32().unwrap(), 99);
        assert_eq!(r.remaining(), 0);
    }
}
