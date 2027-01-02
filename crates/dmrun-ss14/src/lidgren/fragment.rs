//! Lidgren fragmentation splitter and bounded TTL fragment reassembler.
//!
//! When `LidgrenFrame::is_fragment` is true, the frame payload begins with four
//! unsigned LEB128 varints (`BitWriter::write_varuint32`):
//! 1. `group_id` (`1..=65534`)
//! 2. `total_bits` (capped at `16 MiB * 8`)
//! 3. `chunk_byte_size` (full chunk byte size, `> 0`)
//! 4. `chunk_number` (0-based chunk index)
//!
//! Immediately followed by the chunk bytes, with
//! `payload_bit_len = frag_header_bytes * 8 + chunk_bits`.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use anyhow::{bail, Result};

use crate::bitbuf::{BitReader, BitWriter};

use super::packet::FRAME_HEADER_BYTES;

/// Default IPv4 UDP MTU (RFC 9000 QUIC safe IPv4 minimum; safely below 1280/1408/1492).
pub const DEFAULT_IPV4_MTU: usize = 1200;

/// Default IPv6 MTU used by RobustToolbox's Lidgren configuration.
pub const DEFAULT_IPV6_MTU: usize = 1408;

/// Maximum outbound fragmented message size in bytes (16 MiB), matching official
/// RobustToolbox (`Lidgren.Network`) client fragment reassembly limits.
/// Inbound client fragments remain strictly capped at [`MAX_INCOMING_FRAGMENTED_BYTES`].
pub const MAX_FRAGMENTED_BYTES: usize = 16 * 1024 * 1024;

/// Maximum outbound fragmented message size in bits (`16 * 1024 * 1024 * 8`).
pub const MAX_FRAGMENTED_BITS: usize = MAX_FRAGMENTED_BYTES * 8;

/// Maximum inbound fragmented message size accepted by [`FragmentReassembler`] (512 KiB).
pub const MAX_INCOMING_FRAGMENTED_BYTES: usize = 512 * 1024;

/// Maximum inbound fragmented message size in bits (`512 KiB * 8`).
pub const MAX_INCOMING_FRAGMENTED_BITS: usize = MAX_INCOMING_FRAGMENTED_BYTES * 8;

/// Minimum `chunk_byte_size` required whenever a fragmented message spans multiple chunks.
pub const MIN_MULTI_CHUNK_BYTE_SIZE: usize = 128;

/// Maximum `chunk_byte_size` that can fit within a 16-bit Lidgren frame bit length (`u16::MAX / 8`).
pub const MAX_FRAGMENT_CHUNK_BYTES: usize = (u16::MAX as usize) / 8;

/// Maximum valid Lidgren fragmentation group ID (`1..=65534`).
pub const MAX_FRAGMENT_GROUP_ID: u16 = 65534;

/// Maximum simultaneous in-progress fragment groups allowed per peer.
pub const DEFAULT_MAX_PENDING_GROUPS: usize = 8;

/// Maximum total reassembly bytes buffered concurrently per peer (1 MiB).
pub const DEFAULT_MAX_PENDING_BYTES: usize = 1024 * 1024;

/// Default server-wide total pending fragment reassembly cap across all peers (32 MiB).
pub const DEFAULT_MAX_SERVER_PENDING_FRAGMENT_BYTES: usize = 32 * 1024 * 1024;

/// Default expiry TTL for incomplete fragment groups.
pub const DEFAULT_FRAGMENT_TTL: Duration = Duration::from_secs(30);

/// Single encoded fragment payload ready to be wrapped in a `LidgrenFrame` with `is_fragment = true`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedFragment {
    pub payload_bit_len: u16,
    pub payload: Vec<u8>,
}

/// Completed message produced by `FragmentReassembler`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReassembledMessage {
    pub bit_len: usize,
    pub payload: Vec<u8>,
}

#[inline]
fn varuint32_len(mut value: u32) -> usize {
    let mut len = 1;
    while value >= 0x80 {
        value >>= 7;
        len += 1;
    }
    len
}

/// Advance a Lidgren fragment group counter in `1..=65534`.
#[inline]
pub fn next_fragment_group_id(current: &mut u16) -> u16 {
    if *current == 0 || *current >= MAX_FRAGMENT_GROUP_ID {
        *current = 1;
    } else {
        *current += 1;
    }
    *current
}

/// Returns true if a payload of `bit_len` bits requires fragmentation for the given `mtu`.
#[inline]
pub fn needs_fragmentation(bit_len: usize, mtu: usize) -> bool {
    let byte_len = bit_len.div_ceil(8);
    bit_len > u16::MAX as usize || FRAME_HEADER_BYTES + byte_len > mtu
}

/// Split an application payload into Lidgren fragment payloads sized to fit inside `mtu`.
///
/// Each returned `EncodedFragment` includes the 4-varint Lidgren fragment header followed
/// by its chunk slice, and guarantees `FRAME_HEADER_BYTES + payload.len() <= mtu` and
/// `payload_bit_len <= u16::MAX`.
pub fn fragment_payload(
    group_id: u16,
    payload: &[u8],
    bit_len: usize,
    mtu: usize,
) -> Result<Vec<EncodedFragment>> {
    if group_id == 0 || group_id > MAX_FRAGMENT_GROUP_ID {
        bail!("invalid fragment group_id {group_id}: must be in 1..={MAX_FRAGMENT_GROUP_ID}");
    }
    if bit_len == 0 {
        bail!("cannot fragment an empty (0-bit) message");
    }
    if bit_len > MAX_FRAGMENTED_BITS {
        bail!(
            "message bit_len {bit_len} exceeds MAX_FRAGMENTED_BITS ({MAX_FRAGMENTED_BITS})"
        );
    }
    let total_bytes = bit_len.div_ceil(8);
    if payload.len() < total_bytes {
        bail!(
            "payload length {} is smaller than required {} bytes for {} bits",
            payload.len(),
            total_bytes,
            bit_len
        );
    }

    // Cap per-frame payload bytes by both MTU and the 16-bit frame `payload_bit_len` field.
    let max_frame_payload_bytes = mtu
        .saturating_sub(FRAME_HEADER_BYTES)
        .min((u16::MAX as usize) / 8);
    if max_frame_payload_bytes <= 12 {
        bail!("MTU {mtu} is too small for Lidgren fragmentation");
    }

    let total_bits_u32 = bit_len as u32;
    let group_header_base = varuint32_len(u32::from(group_id)) + varuint32_len(total_bits_u32);

    // Iteratively find the largest chunk byte size such that even the last chunk's
    // header + chunk bytes fits inside `max_frame_payload_bytes`.
    let mut chunk_byte_size = max_frame_payload_bytes.saturating_sub(group_header_base + 4);
    loop {
        if chunk_byte_size == 0 {
            bail!("MTU {mtu} cannot fit Lidgren fragmentation header");
        }
        let total_chunks = total_bytes.div_ceil(chunk_byte_size);
        let max_header_bytes = group_header_base
            + varuint32_len(chunk_byte_size as u32)
            + varuint32_len((total_chunks - 1) as u32);
        if max_header_bytes + chunk_byte_size <= max_frame_payload_bytes {
            break;
        }
        let overshoot = (max_header_bytes + chunk_byte_size) - max_frame_payload_bytes;
        chunk_byte_size = chunk_byte_size.saturating_sub(overshoot.max(1));
    }

    let total_chunks = total_bytes.div_ceil(chunk_byte_size);
    let mut out = Vec::with_capacity(total_chunks);

    for chunk_idx in 0..total_chunks {
        let byte_offset = chunk_idx * chunk_byte_size;
        let bit_offset = byte_offset * 8;
        let chunk_bits = (bit_len - bit_offset).min(chunk_byte_size * 8);
        let chunk_bytes = chunk_bits.div_ceil(8);

        let mut writer = BitWriter::with_capacity_bytes(16 + chunk_bytes);
        writer.write_varuint32(u32::from(group_id));
        writer.write_varuint32(total_bits_u32);
        writer.write_varuint32(chunk_byte_size as u32);
        writer.write_varuint32(chunk_idx as u32);

        let header_bits = writer.bit_len();
        writer.write_bytes(&payload[byte_offset..byte_offset + chunk_bytes]);

        let payload_bit_len = u16::try_from(header_bits + chunk_bits)
            .map_err(|_| anyhow::anyhow!("fragment payload_bit_len overflowed u16"))?;
        out.push(EncodedFragment {
            payload_bit_len,
            payload: writer.into_bytes(),
        });
    }

    Ok(out)
}

#[derive(Debug)]
struct PendingGroup {
    total_bits: usize,
    chunk_byte_size: usize,
    total_chunks: usize,
    received_chunks: usize,
    received_bitmap: Vec<u64>,
    buffer: Vec<u8>,
    last_updated: Instant,
}

impl PendingGroup {
    fn new(total_bits: usize, chunk_byte_size: usize, total_chunks: usize, now: Instant) -> Self {
        let total_bytes = total_bits.div_ceil(8);
        let bitmap_words = total_chunks.div_ceil(64);
        Self {
            total_bits,
            chunk_byte_size,
            total_chunks,
            received_chunks: 0,
            received_bitmap: vec![0u64; bitmap_words],
            buffer: vec![0u8; total_bytes],
            last_updated: now,
        }
    }

    #[inline]
    fn accounted_bytes(&self) -> usize {
        self.buffer
            .len()
            .saturating_add(self.received_bitmap.len().saturating_mul(std::mem::size_of::<u64>()))
    }

    #[inline]
    fn has_chunk(&self, idx: usize) -> bool {
        (self.received_bitmap[idx >> 6] & (1u64 << (idx & 63))) != 0
    }

    #[inline]
    fn mark_chunk(&mut self, idx: usize) {
        self.received_bitmap[idx >> 6] |= 1u64 << (idx & 63);
        self.received_chunks += 1;
    }
}

/// Bounded per-peer Lidgren fragment reassembler with TTL expiration.
#[derive(Debug)]
pub struct FragmentReassembler {
    groups: HashMap<u16, PendingGroup>,
    buffered_bytes: usize,
    max_pending_groups: usize,
    max_pending_bytes: usize,
    ttl: Duration,
}

impl Default for FragmentReassembler {
    fn default() -> Self {
        Self::new(
            DEFAULT_MAX_PENDING_GROUPS,
            DEFAULT_MAX_PENDING_BYTES,
            DEFAULT_FRAGMENT_TTL,
        )
    }
}

impl FragmentReassembler {
    pub fn new(max_pending_groups: usize, max_pending_bytes: usize, ttl: Duration) -> Self {
        Self {
            groups: HashMap::new(),
            buffered_bytes: 0,
            max_pending_groups,
            max_pending_bytes,
            ttl,
        }
    }

    /// Number of currently incomplete fragment groups buffered.
    #[inline]
    pub fn pending_groups(&self) -> usize {
        self.groups.len()
    }

    /// Total reassembly buffer bytes currently held.
    #[inline]
    pub fn buffered_bytes(&self) -> usize {
        self.buffered_bytes
    }

    /// Drop any incomplete fragment groups older than `ttl`.
    pub fn evict_expired(&mut self, now: Instant) {
        if self.groups.is_empty() {
            return;
        }
        let ttl = self.ttl;
        let mut removed_bytes = 0usize;
        self.groups.retain(|_, g| {
            let keep = now.saturating_duration_since(g.last_updated) < ttl;
            if !keep {
                removed_bytes = removed_bytes.saturating_add(g.accounted_bytes());
            }
            keep
        });
        self.buffered_bytes = self.buffered_bytes.saturating_sub(removed_bytes);
    }

    /// Insert a single incoming Lidgren fragment frame payload (`is_fragment == true`).
    ///
    /// Returns `Ok(Some(ReassembledMessage))` once all chunks of the group have arrived.
    pub fn insert(
        &mut self,
        payload: &[u8],
        payload_bit_len: u16,
        now: Instant,
    ) -> Result<Option<ReassembledMessage>> {
        self.insert_with_budget(payload, payload_bit_len, now, usize::MAX)
    }

    /// Like [`Self::insert`], but also enforces an external remaining server-wide
    /// byte budget (`server_remaining_bytes`) before allocating any new fragment group.
    pub fn insert_with_budget(
        &mut self,
        payload: &[u8],
        payload_bit_len: u16,
        now: Instant,
        server_remaining_bytes: usize,
    ) -> Result<Option<ReassembledMessage>> {
        let buffered_before = self.buffered_bytes;
        self.evict_expired(now);
        let reclaimed = buffered_before.saturating_sub(self.buffered_bytes);
        let effective_server_budget = server_remaining_bytes.saturating_add(reclaimed);

        let mut reader = BitReader::with_bit_len(payload, payload_bit_len as usize)?;
        let group_id_u32 = reader.read_varuint32()?;
        let total_bits_u32 = reader.read_varuint32()?;
        let chunk_byte_size_u32 = reader.read_varuint32()?;
        let chunk_number_u32 = reader.read_varuint32()?;

        if group_id_u32 == 0 || group_id_u32 > u32::from(MAX_FRAGMENT_GROUP_ID) {
            bail!("invalid fragment group_id: {group_id_u32}");
        }
        let group_id = group_id_u32 as u16;

        let total_bits = total_bits_u32 as usize;
        if total_bits == 0 || total_bits > MAX_INCOMING_FRAGMENTED_BITS {
            bail!("invalid fragment total_bits: {total_bits}");
        }

        let chunk_byte_size = chunk_byte_size_u32 as usize;
        if chunk_byte_size == 0 || chunk_byte_size > MAX_FRAGMENT_CHUNK_BYTES {
            bail!("invalid fragment chunk_byte_size: {chunk_byte_size}");
        }

        let total_bytes = total_bits.div_ceil(8);
        let total_chunks = total_bytes.div_ceil(chunk_byte_size);
        if total_chunks > 1 && chunk_byte_size < MIN_MULTI_CHUNK_BYTE_SIZE {
            bail!(
                "invalid fragment chunk_byte_size {chunk_byte_size}: minimum {MIN_MULTI_CHUNK_BYTE_SIZE} for multi-chunk messages"
            );
        }
        let chunk_number = chunk_number_u32 as usize;
        if chunk_number >= total_chunks {
            bail!(
                "fragment chunk_number {chunk_number} out of bounds for {total_chunks} total chunks"
            );
        }

        let header_bits = reader.bit_pos();
        debug_assert_eq!(header_bits % 8, 0);
        let header_bytes = header_bits / 8;

        let bit_offset = chunk_number
            .checked_mul(chunk_byte_size)
            .and_then(|b| b.checked_mul(8))
            .ok_or_else(|| anyhow::anyhow!("fragment bit offset overflow"))?;
        if bit_offset >= total_bits {
            bail!("fragment chunk_number {chunk_number} past total_bits {total_bits}");
        }
        let expected_chunk_bits = (total_bits - bit_offset).min(chunk_byte_size * 8);
        let expected_chunk_bytes = expected_chunk_bits.div_ceil(8);
        let remaining_bits = reader.remaining_bits();
        if remaining_bits != expected_chunk_bits {
            bail!(
                "fragment chunk {chunk_number} bit length mismatch: got {remaining_bits}, expected {expected_chunk_bits}"
            );
        }
        if payload.len() < header_bytes + expected_chunk_bytes {
            bail!(
                "fragment payload truncated: {} bytes, need {}",
                payload.len(),
                header_bytes + expected_chunk_bytes
            );
        }

        if !self.groups.contains_key(&group_id) {
            if self.groups.len() >= self.max_pending_groups {
                bail!(
                    "too many concurrent pending fragment groups (limit {})",
                    self.max_pending_groups
                );
            }
            let bitmap_bytes = total_chunks
                .div_ceil(64)
                .saturating_mul(std::mem::size_of::<u64>());
            let group_accounted = total_bytes.saturating_add(bitmap_bytes);
            if self.buffered_bytes.saturating_add(group_accounted) > self.max_pending_bytes {
                bail!(
                    "fragment reassembly memory cap exceeded (limit {} bytes)",
                    self.max_pending_bytes
                );
            }
            if group_accounted > effective_server_budget {
                bail!(
                    "server-wide fragment reassembly memory cap exceeded (need {group_accounted} bytes, remaining {effective_server_budget})"
                );
            }
            let group = PendingGroup::new(total_bits, chunk_byte_size, total_chunks, now);
            self.buffered_bytes = self.buffered_bytes.saturating_add(group.accounted_bytes());
            self.groups.insert(group_id, group);
        }

        let group = self
            .groups
            .get_mut(&group_id)
            .expect("group inserted above");
        if group.total_bits != total_bits || group.chunk_byte_size != chunk_byte_size {
            bail!(
                "conflicting fragment metadata for group {group_id}: expected ({}, {}), got ({}, {})",
                group.total_bits,
                group.chunk_byte_size,
                total_bits,
                chunk_byte_size
            );
        }

        if !group.has_chunk(chunk_number) {
            group.last_updated = now;
            let byte_offset = chunk_number * chunk_byte_size;
            group.buffer[byte_offset..byte_offset + expected_chunk_bytes]
                .copy_from_slice(&payload[header_bytes..header_bytes + expected_chunk_bytes]);
            group.mark_chunk(chunk_number);
        }

        if group.received_chunks == group.total_chunks {
            let completed = self.groups.remove(&group_id).expect("group present");
            self.buffered_bytes = self.buffered_bytes.saturating_sub(completed.accounted_bytes());
            return Ok(Some(ReassembledMessage {
                bit_len: completed.total_bits,
                payload: completed.buffer,
            }));
        }

        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oversize_100kb_fragmentation_and_out_of_order_reassembly() {
        let mut original = vec![0u8; 100 * 1024 + 37];
        for (i, b) in original.iter_mut().enumerate() {
            *b = ((i * 31 + 17) & 0xFF) as u8;
        }
        let bit_len = original.len() * 8 - 3; // also verify non-byte-aligned trailing bit count!

        assert!(needs_fragmentation(bit_len, DEFAULT_IPV4_MTU));
        let frags = fragment_payload(42, &original, bit_len, DEFAULT_IPV4_MTU).unwrap();
        assert!(frags.len() > 80);
        for f in &frags {
            assert!(FRAME_HEADER_BYTES + f.payload.len() <= DEFAULT_IPV4_MTU);
        }

        // Feed in scrambled order + duplicates
        let mut reassembler = FragmentReassembler::default();
        let now = Instant::now();
        let mut indices: Vec<usize> = (0..frags.len()).collect();
        // Deterministic shuffle: reverse evens first, then odds
        let mut order = Vec::with_capacity(indices.len());
        order.extend(indices.iter().copied().filter(|i| i % 2 == 0).rev());
        order.extend(indices.iter().copied().filter(|i| i % 2 == 1));
        indices.clear();

        // Duplicate first chunk to verify idempotency
        let dup_idx = order[0];
        assert!(reassembler
            .insert(&frags[dup_idx].payload, frags[dup_idx].payload_bit_len, now)
            .unwrap()
            .is_none());

        let mut completed = None;
        for idx in order {
            let res = reassembler
                .insert(&frags[idx].payload, frags[idx].payload_bit_len, now)
                .unwrap();
            if let Some(msg) = res {
                assert!(completed.is_none());
                completed = Some(msg);
            }
        }

        let msg = completed.expect("reassembly completed");
        assert_eq!(msg.bit_len, bit_len);
        assert_eq!(msg.payload, original);
        assert_eq!(reassembler.pending_groups(), 0);
        assert_eq!(reassembler.buffered_bytes(), 0);
    }

    #[test]
    fn reassembler_enforces_group_cap_and_ttl_expiry() {
        let ttl = Duration::from_secs(5);
        let mut reassembler = FragmentReassembler::new(2, 1024 * 1024, ttl);
        let t0 = Instant::now();

        let data = vec![0x5Au8; 2000];
        let f1 = fragment_payload(1, &data, data.len() * 8, DEFAULT_IPV4_MTU).unwrap();
        let f2 = fragment_payload(2, &data, data.len() * 8, DEFAULT_IPV4_MTU).unwrap();
        let f3 = fragment_payload(3, &data, data.len() * 8, DEFAULT_IPV4_MTU).unwrap();

        assert!(reassembler
            .insert(&f1[0].payload, f1[0].payload_bit_len, t0)
            .unwrap()
            .is_none());
        assert!(reassembler
            .insert(&f2[0].payload, f2[0].payload_bit_len, t0)
            .unwrap()
            .is_none());
        // 3rd group rejected while 2 are active
        assert!(reassembler
            .insert(&f3[0].payload, f3[0].payload_bit_len, t0)
            .is_err());

        // After TTL expires, old groups are evicted and group 3 succeeds
        let t1 = t0 + Duration::from_secs(6);
        assert!(reassembler
            .insert(&f3[0].payload, f3[0].payload_bit_len, t1)
            .unwrap()
            .is_none());
        assert_eq!(reassembler.pending_groups(), 1);
    }

    #[test]
    fn reassembler_rejects_tiny_multi_chunk_size_and_does_not_refresh_ttl_on_duplicate() {
        let ttl = Duration::from_secs(5);
        let mut reassembler = FragmentReassembler::new(4, DEFAULT_MAX_PENDING_BYTES, ttl);
        let t0 = Instant::now();

        // 1. Forged multi-chunk fragment with chunk_byte_size = 1 (< 128) MUST be rejected!
        let mut bad = BitWriter::new();
        bad.write_varuint32(1); // group_id
        bad.write_varuint32((512 * 1024) * 8); // total_bits = 512 KiB
        bad.write_varuint32(1); // chunk_byte_size = 1 (memory amplification DoS attempt!)
        bad.write_varuint32(0); // chunk_number = 0
        bad.write_u8(0xAA);
        let bad_bits = bad.bit_len() as u16;
        assert!(
            reassembler.insert(&bad.into_bytes(), bad_bits, t0).is_err(),
            "chunk_byte_size < 128 on multi-chunk message must be rejected"
        );
        assert_eq!(reassembler.pending_groups(), 0);
        assert_eq!(reassembler.buffered_bytes(), 0);

        // 2. Oversized incoming message (> 512 KiB) MUST be rejected!
        let mut huge = BitWriter::new();
        huge.write_varuint32(2);
        huge.write_varuint32((MAX_INCOMING_FRAGMENTED_BYTES as u32 + 1) * 8);
        huge.write_varuint32(500);
        huge.write_varuint32(0);
        huge.write_bytes(&vec![0xBB; 500]);
        let huge_bits = huge.bit_len() as u16;
        assert!(reassembler.insert(&huge.into_bytes(), huge_bits, t0).is_err());

        // 3. Valid fragment inserts and accounts for buffer + bitmap bytes; duplicate chunk must NOT refresh TTL!
        let data = vec![0x33u8; 2000];
        let frags = fragment_payload(7, &data, data.len() * 8, DEFAULT_IPV4_MTU).unwrap();
        assert!(reassembler
            .insert(&frags[0].payload, frags[0].payload_bit_len, t0)
            .unwrap()
            .is_none());
        // Buffer (2000B) + bitmap (1 u64 word = 8B) = 2008B
        assert_eq!(reassembler.buffered_bytes(), 2000 + 8);

        // Re-sending duplicate chunk 0 at t0 + 4s must NOT refresh last_updated!
        assert!(reassembler
            .insert(
                &frags[0].payload,
                frags[0].payload_bit_len,
                t0 + Duration::from_secs(4)
            )
            .unwrap()
            .is_none());
        assert_eq!(reassembler.pending_groups(), 1);

        // At t0 + 6s (> ttl from t0, even though only 2s after duplicate), group MUST expire!
        reassembler.evict_expired(t0 + Duration::from_secs(6));
        assert_eq!(reassembler.pending_groups(), 0);
        assert_eq!(reassembler.buffered_bytes(), 0);
    }
}
