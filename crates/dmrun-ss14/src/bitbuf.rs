//! LSB-first bit-level buffer matching Lidgren's `NetBuffer` bit-packing rules.
//!
//! Crucially, Lidgren `Write(bool)` writes 1 bit without auto-aligning
//! subsequent bytes, ints, or strings unless `WritePadBits()` is called.

use anyhow::{bail, Result};
use uuid::Uuid;

/// Bit-packed writer compatible with Lidgren `NetOutgoingMessage` / `NetBuffer`.
#[derive(Clone, Debug, Default)]
pub struct BitWriter {
    buf: Vec<u8>,
    bit_len: usize,
}

impl BitWriter {
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn with_capacity_bytes(bytes: usize) -> Self {
        Self {
            buf: Vec::with_capacity(bytes),
            bit_len: 0,
        }
    }

    #[inline]
    pub fn bit_len(&self) -> usize {
        self.bit_len
    }

    #[inline]
    pub fn byte_len(&self) -> usize {
        self.bit_len.div_ceil(8)
    }

    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        &self.buf
    }

    #[inline]
    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }

    /// Resets the writer to empty while retaining allocated buffer capacity for reuse.
    #[inline]
    pub fn clear(&mut self) {
        self.buf.clear();
        self.bit_len = 0;
    }

    #[inline]
    pub fn write_bit(&mut self, value: bool) {
        let byte_idx = self.bit_len >> 3;
        let bit_off = self.bit_len & 7;
        if bit_off == 0 {
            self.buf.push(u8::from(value));
        } else if value {
            self.buf[byte_idx] |= 1u8 << bit_off;
        }
        self.bit_len += 1;
    }

    #[inline]
    pub fn write_bool(&mut self, value: bool) {
        self.write_bit(value);
    }

    /// Pad with zero bits up to the next byte boundary (`WritePadBits`).
    #[inline]
    pub fn write_pad_bits(&mut self) {
        let rem = self.bit_len & 7;
        if rem != 0 {
            self.bit_len += 8 - rem;
        }
    }

    #[inline]
    pub fn write_u8(&mut self, value: u8) {
        let bit_off = self.bit_len & 7;
        if bit_off == 0 {
            self.buf.push(value);
        } else {
            let byte_idx = self.bit_len >> 3;
            self.buf[byte_idx] |= value << bit_off;
            self.buf.push(value >> (8 - bit_off));
        }
        self.bit_len += 8;
    }

    #[inline]
    pub fn write_i8(&mut self, value: i8) {
        self.write_u8(value as u8);
    }

    #[inline]
    pub fn write_bytes(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if (self.bit_len & 7) == 0 {
            self.buf.extend_from_slice(bytes);
            self.bit_len += bytes.len() * 8;
        } else {
            self.buf.reserve(bytes.len() + 1);
            for &b in bytes {
                self.write_u8(b);
            }
        }
    }

    #[inline]
    pub fn write_u16(&mut self, v: u16) {
        self.write_bytes(&v.to_le_bytes());
    }

    #[inline]
    pub fn write_i16(&mut self, v: i16) {
        self.write_bytes(&v.to_le_bytes());
    }

    #[inline]
    pub fn write_u32(&mut self, v: u32) {
        self.write_bytes(&v.to_le_bytes());
    }

    #[inline]
    pub fn write_i32(&mut self, v: i32) {
        self.write_bytes(&v.to_le_bytes());
    }

    #[inline]
    pub fn write_u64(&mut self, v: u64) {
        self.write_bytes(&v.to_le_bytes());
    }

    #[inline]
    pub fn write_i64(&mut self, v: i64) {
        self.write_bytes(&v.to_le_bytes());
    }

    #[inline]
    pub fn write_f32(&mut self, v: f32) {
        self.write_bytes(&v.to_le_bytes());
    }

    #[inline]
    pub fn write_f64(&mut self, v: f64) {
        self.write_bytes(&v.to_le_bytes());
    }

    /// Unsigned 32-bit LEB128 (`WriteVariableUInt32`).
    #[inline]
    pub fn write_varuint32(&mut self, mut value: u32) {
        loop {
            let mut byte = (value & 0x7F) as u8;
            value >>= 7;
            if value != 0 {
                byte |= 0x80;
            }
            self.write_u8(byte);
            if value == 0 {
                break;
            }
        }
    }

    /// ZigZag-encoded signed 32-bit LEB128 (`WriteVariableInt32`).
    #[inline]
    pub fn write_varint32(&mut self, value: i32) {
        let zz = ((value << 1) ^ (value >> 31)) as u32;
        self.write_varuint32(zz);
    }

    /// Unsigned 64-bit LEB128 (`WriteVariableUInt64`).
    #[inline]
    pub fn write_varuint64(&mut self, mut value: u64) {
        loop {
            let mut byte = (value & 0x7F) as u8;
            value >>= 7;
            if value != 0 {
                byte |= 0x80;
            }
            self.write_u8(byte);
            if value == 0 {
                break;
            }
        }
    }

    /// ZigZag-encoded signed 64-bit LEB128 (`WriteVariableInt64`).
    #[inline]
    pub fn write_varint64(&mut self, value: i64) {
        let zz = ((value << 1) ^ (value >> 63)) as u64;
        self.write_varuint64(zz);
    }

    /// Lidgren UTF-8 string (`Write(string)`): LEB128 byte len + raw UTF-8.
    #[inline]
    pub fn write_string(&mut self, s: &str) {
        self.write_varuint32(s.len() as u32);
        self.write_bytes(s.as_bytes());
    }

    /// .NET `Guid.ToByteArray()` mixed-endian 16-byte layout (`uuid.to_bytes_le()`).
    #[inline]
    pub fn write_guid_dotnet(&mut self, id: Uuid) {
        self.write_bytes(&id.to_bytes_le());
    }

    /// Write raw bits (LSB-first) copied from another `BitWriter`.
    pub fn write_bits_from(&mut self, bytes: &[u8], bit_count: usize) {
        let full_bytes = bit_count >> 3;
        let rem_bits = bit_count & 7;
        self.write_bytes(&bytes[..full_bytes]);
        if rem_bits != 0 {
            let tail = bytes[full_bytes];
            for i in 0..rem_bits {
                self.write_bit(((tail >> i) & 1) != 0);
            }
        }
    }
}

/// Bit-packed reader compatible with Lidgren `NetIncomingMessage` / `NetBuffer`.
#[derive(Clone, Debug)]
pub struct BitReader<'a> {
    buf: &'a [u8],
    bit_len: usize,
    pos: usize,
}

impl<'a> BitReader<'a> {
    #[inline]
    pub fn new(buf: &'a [u8]) -> Self {
        Self {
            buf,
            bit_len: buf.len() * 8,
            pos: 0,
        }
    }

    #[inline]
    pub fn with_bit_len(buf: &'a [u8], bit_len: usize) -> Result<Self> {
        if bit_len > buf.len() * 8 {
            bail!(
                "BitReader bit_len {} exceeds buffer capacity {} bits",
                bit_len,
                buf.len() * 8
            );
        }
        Ok(Self {
            buf,
            bit_len,
            pos: 0,
        })
    }

    #[inline]
    pub fn bit_pos(&self) -> usize {
        self.pos
    }

    #[inline]
    pub fn bit_len(&self) -> usize {
        self.bit_len
    }

    #[inline]
    pub fn remaining_bits(&self) -> usize {
        self.bit_len.saturating_sub(self.pos)
    }

    #[inline]
    pub fn read_bit(&mut self) -> Result<bool> {
        if self.pos >= self.bit_len {
            bail!("BitReader EOF reading 1 bit at {}", self.pos);
        }
        let byte_idx = self.pos >> 3;
        let bit_off = self.pos & 7;
        let bit = ((self.buf[byte_idx] >> bit_off) & 1) != 0;
        self.pos += 1;
        Ok(bit)
    }

    #[inline]
    pub fn read_bool(&mut self) -> Result<bool> {
        self.read_bit()
    }

    #[inline]
    pub fn skip_pad_bits(&mut self) {
        let rem = self.pos & 7;
        if rem != 0 {
            self.pos = (self.pos + (8 - rem)).min(self.bit_len);
        }
    }

    #[inline]
    pub fn read_u8(&mut self) -> Result<u8> {
        if self.remaining_bits() < 8 {
            bail!(
                "BitReader EOF reading u8 (remaining {} bits)",
                self.remaining_bits()
            );
        }
        let byte_idx = self.pos >> 3;
        let bit_off = self.pos & 7;
        let val = if bit_off == 0 {
            self.buf[byte_idx]
        } else {
            let lo = self.buf[byte_idx] >> bit_off;
            let hi = self.buf[byte_idx + 1] << (8 - bit_off);
            lo | hi
        };
        self.pos += 8;
        Ok(val)
    }

    #[inline]
    pub fn read_i8(&mut self) -> Result<i8> {
        Ok(self.read_u8()? as i8)
    }

    pub fn read_bytes_into(&mut self, dst: &mut [u8]) -> Result<()> {
        if self.remaining_bits() < dst.len() * 8 {
            bail!(
                "BitReader EOF reading {} bytes (remaining {} bits)",
                dst.len(),
                self.remaining_bits()
            );
        }
        if (self.pos & 7) == 0 {
            let start = self.pos >> 3;
            dst.copy_from_slice(&self.buf[start..start + dst.len()]);
            self.pos += dst.len() * 8;
        } else {
            for b in dst.iter_mut() {
                *b = self.read_u8()?;
            }
        }
        Ok(())
    }

    pub fn read_bytes(&mut self, len: usize) -> Result<Vec<u8>> {
        if self.remaining_bits() < len.saturating_mul(8) {
            bail!(
                "BitReader EOF reading {} bytes (remaining {} bits)",
                len,
                self.remaining_bits()
            );
        }
        let mut out = vec![0u8; len];
        self.read_bytes_into(&mut out)?;
        Ok(out)
    }

    #[inline]
    pub fn read_u16(&mut self) -> Result<u16> {
        let mut b = [0u8; 2];
        self.read_bytes_into(&mut b)?;
        Ok(u16::from_le_bytes(b))
    }

    #[inline]
    pub fn read_i16(&mut self) -> Result<i16> {
        let mut b = [0u8; 2];
        self.read_bytes_into(&mut b)?;
        Ok(i16::from_le_bytes(b))
    }

    #[inline]
    pub fn read_u32(&mut self) -> Result<u32> {
        let mut b = [0u8; 4];
        self.read_bytes_into(&mut b)?;
        Ok(u32::from_le_bytes(b))
    }

    #[inline]
    pub fn read_i32(&mut self) -> Result<i32> {
        let mut b = [0u8; 4];
        self.read_bytes_into(&mut b)?;
        Ok(i32::from_le_bytes(b))
    }

    #[inline]
    pub fn read_u64(&mut self) -> Result<u64> {
        let mut b = [0u8; 8];
        self.read_bytes_into(&mut b)?;
        Ok(u64::from_le_bytes(b))
    }

    #[inline]
    pub fn read_i64(&mut self) -> Result<i64> {
        let mut b = [0u8; 8];
        self.read_bytes_into(&mut b)?;
        Ok(i64::from_le_bytes(b))
    }

    #[inline]
    pub fn read_f32(&mut self) -> Result<f32> {
        let mut b = [0u8; 4];
        self.read_bytes_into(&mut b)?;
        Ok(f32::from_le_bytes(b))
    }

    #[inline]
    pub fn read_f64(&mut self) -> Result<f64> {
        let mut b = [0u8; 8];
        self.read_bytes_into(&mut b)?;
        Ok(f64::from_le_bytes(b))
    }

    pub fn read_varuint32(&mut self) -> Result<u32> {
        let mut result: u32 = 0;
        let mut shift: u32 = 0;
        loop {
            if shift >= 35 {
                bail!("BitReader varuint32 overflow");
            }
            let b = self.read_u8()?;
            result |= u32::from(b & 0x7F) << shift;
            if (b & 0x80) == 0 {
                return Ok(result);
            }
            shift += 7;
        }
    }

    pub fn read_varint32(&mut self) -> Result<i32> {
        let zz = self.read_varuint32()?;
        Ok(((zz >> 1) as i32) ^ -((zz & 1) as i32))
    }

    pub fn read_varuint64(&mut self) -> Result<u64> {
        let mut result: u64 = 0;
        let mut shift: u32 = 0;
        loop {
            if shift >= 70 {
                bail!("BitReader varuint64 overflow");
            }
            let b = self.read_u8()?;
            result |= u64::from(b & 0x7F) << shift;
            if (b & 0x80) == 0 {
                return Ok(result);
            }
            shift += 7;
        }
    }

    pub fn read_varint64(&mut self) -> Result<i64> {
        let zz = self.read_varuint64()?;
        Ok(((zz >> 1) as i64) ^ -((zz & 1) as i64))
    }

    pub fn read_string(&mut self) -> Result<String> {
        const MAX_STRING_BYTES: usize = 16 * 1024 * 1024;
        let len = self.read_varuint32()? as usize;
        if len > MAX_STRING_BYTES {
            bail!("BitReader string len {} exceeds cap", len);
        }
        let bytes = self.read_bytes(len)?;
        Ok(String::from_utf8(bytes)?)
    }

    pub fn read_guid_dotnet(&mut self) -> Result<Uuid> {
        let mut b = [0u8; 16];
        self.read_bytes_into(&mut b)?;
        Ok(Uuid::from_bytes_le(b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bit_packed_bools_and_unaligned_primitives_roundtrip() {
        let mut w = BitWriter::new();
        w.write_bool(true);
        w.write_u8(0xA5);
        w.write_bool(false);
        w.write_bool(true);
        w.write_varint32(-123456);
        w.write_varuint32(300);
        w.write_string("OpenDream");
        let id = Uuid::parse_str("12345678-9abc-def0-1234-56789abcdef0").unwrap();
        w.write_guid_dotnet(id);
        w.write_pad_bits();
        w.write_f32(3.5);

        let mut r = BitReader::with_bit_len(w.as_bytes(), w.bit_len()).unwrap();
        assert!(r.read_bool().unwrap());
        assert_eq!(r.read_u8().unwrap(), 0xA5);
        assert!(!r.read_bool().unwrap());
        assert!(r.read_bool().unwrap());
        assert_eq!(r.read_varint32().unwrap(), -123456);
        assert_eq!(r.read_varuint32().unwrap(), 300);
        assert_eq!(r.read_string().unwrap(), "OpenDream");
        assert_eq!(r.read_guid_dotnet().unwrap(), id);
        r.skip_pad_bits();
        assert_eq!(r.read_f32().unwrap(), 3.5);
        assert_eq!(r.remaining_bits(), 0);
    }
}
