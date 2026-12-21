//! Independently compressed copies of bounded, ordered rescue packets.
use flate2::{Compression, write::DeflateEncoder};
use std::io::Write;

const HEADER_BYTES: usize = 18;
const MAX_DATAGRAM: usize = 1150;
const MAX_PACKET: usize = 48 * 1024;
const MAX_SHARDS: usize = 4;

/// None means the packet should be sent on an independent reliable stream.
/// The packet is already the server's authorized rescue envelope or raw DMRB frame.
pub(super) fn encode(generation: u32, seq: u32, payload: &[u8], max_datagram: usize, parity: bool) -> Option<Vec<Vec<u8>>> {
    if generation == 0 || seq == 0 || payload.is_empty() || payload.len() > MAX_PACKET {
        return None;
    }
    let limit = max_datagram.min(MAX_DATAGRAM).checked_sub(HEADER_BYTES)?;
    if limit == 0 { return None; }

    thread_local! {
        static ENCODER: std::cell::RefCell<DeflateEncoder<Vec<u8>>> =
            std::cell::RefCell::new(DeflateEncoder::new(Vec::new(),Compression::fast()));
    }
    let packed=ENCODER.with_borrow_mut(|encoder|{
        encoder.write_all(payload).ok()?;
        encoder.reset(Vec::new()).ok()
    })?;
    let stride = limit.min(packed.len());
    let count = packed.len().div_ceil(stride);
    if count > MAX_SHARDS { return None; }

    let frame = |index: usize, payload_chunk: &[u8]| {
        let mut bytes = Vec::with_capacity(HEADER_BYTES + payload_chunk.len());
        bytes.extend([0xd7, 1]);
        bytes.extend(generation.to_be_bytes());
        bytes.extend(seq.to_be_bytes());
        bytes.extend([index as u8, count as u8]);
        bytes.extend((packed.len() as u16).to_be_bytes());
        bytes.extend((stride as u16).to_be_bytes());
        bytes.extend((payload.len() as u16).to_be_bytes());
        bytes.extend(payload_chunk);
        bytes
    };
    let mut shards = Vec::with_capacity(count + usize::from(parity));
    let mut recovery = parity.then(|| vec![0u8; stride]);
    for (index, chunk) in packed.chunks(stride).enumerate() {
        if let Some(xor) = &mut recovery {
            for (byte, &source) in xor.iter_mut().zip(chunk) { *byte ^= source; }
        }
        shards.push(frame(index, chunk));
    }
    if let Some(xor) = recovery { shards.push(frame(count, &xor)); }
    Some(shards)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::read::DeflateDecoder;
    use std::io::Read;

    #[test]
    fn checked_shards_recover_every_single_erasure() {
        let data = (0..480).map(|n| format!("{:08x}", (n as u32).wrapping_mul(0x5ffd_907d).rotate_left(n % 32)))
            .collect::<Vec<_>>().concat();
        let frames = encode(42, 18, data.as_bytes(), 1000, true).unwrap();
        let n = usize::from(frames[0][11]);
        assert!(n > 1);
        assert_eq!(frames.len(), n + 1);
        for erased in 0..n {
            let mut restored = frames[n][HEADER_BYTES..].to_vec();
            for (i, frame) in frames[..n].iter().enumerate().filter(|(i, _)| *i != erased) {
                assert_eq!(usize::from(frame[10]), i);
                assert!(frame.len() <= 1000);
                for (byte, &s) in restored.iter_mut().zip(&frame[HEADER_BYTES..]) { *byte ^= s; }
            }
            let packed: Vec<u8> = frames[..n].iter().enumerate().flat_map(|(i, f)| {
                if i == erased { &restored[..f.len() - HEADER_BYTES] } else { &f[HEADER_BYTES..] }
            }).copied().collect();
            let mut decoded = String::new();
            DeflateDecoder::new(packed.as_slice()).read_to_string(&mut decoded).unwrap();
            assert_eq!(decoded, data);
        }
    }

    #[test]
    fn wire_limit_and_ids_are_required() {
        let text = "字".repeat(MAX_PACKET);
        assert!(encode(1, 1, text.as_bytes(), 1150, true).is_none());
        assert!(encode(0, 1, b"valid", 1150, true).is_none());
        assert!(encode(1, 1, b"valid", 18, true).is_none());
        assert!(encode(1, 1, b"some packet", 20, true).is_none());
        assert_eq!(encode(1, 1, b"some packet", 1200, false).unwrap().len(), 1);
    }
}
