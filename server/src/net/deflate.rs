//! One raw stream per socket. A binary WS message starts with the big-endian
//! JSON byte length, followed by one sync-flushed chunk (including its marker).
use libz_sys as z;
use std::io;
use std::ptr::null_mut;

/// Upper bound on retained per-socket scratch capacity; larger bursts shrink back
/// down to `COMPRESSED_FRAGMENT` once flushed so a login/keyframe burst never pins RAM.
const MAX_SCRATCH_CAPACITY: usize = 256 * 1024;

/// zlib keeps a back-pointer to z_stream. The box stays at the same address
/// from deflateInit2 through deflateEnd and is owned by one socket writer.
pub(super) struct Encoder {
    level: i32,
    stream: Box<z::z_stream>,
    // zlib allocates its five working buffers at initialization and releases
    // them together at deflateEnd. Keep their pages adjacent on the writer.
    _arena: Box<Arena>,
    // Persistent sync-flush output buffer reused across messages instead of
    // allocating a fresh 4 KiB Vec per fragment inside the deflate loop.
    scratch: Vec<u8>,
}

struct Arena {
    words: Box<[std::mem::MaybeUninit<u64>]>,
    used: usize,
}

unsafe extern "C" fn alloc(opaque: z::voidpf, count: u32, size: u32) -> z::voidpf {
    let arena = unsafe { &mut *opaque.cast::<Arena>() };
    let Some(bytes) = (count as usize).checked_mul(size as usize) else {
        return null_mut();
    };
    let words = bytes.div_ceil(8);
    let Some(block) = arena.words.get_mut(arena.used..).and_then(|free| free.get_mut(..words)) else {
        return null_mut();
    };
    arena.used += words;
    // Stock zlib uses malloc on 32/64-bit hosts and initializes buffers as needed.
    block.as_mut_ptr().cast()
}

unsafe extern "C" fn free(_: z::voidpf, _: z::voidpf) {
    // The arena belongs to this stream until deflateEnd returns.
}

impl Encoder {
    pub(super) fn new() -> io::Result<Self> {
        // zlib documents (1 << (windowBits + 2)) + (1 << (memLevel + 9))
        // bytes plus a few KiB of state: 128 KiB + 16 KiB = 144 KiB at memLevel=5.
        // Leave room in a 160 KiB arena for alignment and z_stream state.
        let mut arena = Box::new(Arena {
            words: Box::new_uninit_slice(160 * 1024 / 8),
            used: 0,
        });
        let mut stream = Box::new(z::z_stream {
            next_in: null_mut(),
            avail_in: 0,
            total_in: 0,
            next_out: null_mut(),
            avail_out: 0,
            total_out: 0,
            msg: null_mut(),
            state: null_mut(),
            zalloc: alloc,
            zfree: free,
            opaque: (&mut *arena as *mut Arena).cast(),
            data_type: 0,
            adler: 0,
            reserved: 0,
        });
        // A 32 KiB history with memLevel=5 (~29% faster and tighter on DM view deltas
        // than memLevel=3, costing only +16 KiB per socket vs flate2 default >30 MiB/100).
        let status = unsafe {
            z::deflateInit2_(
                &mut *stream,
                4,
                z::Z_DEFLATED,
                -15,
                5,
                z::Z_DEFAULT_STRATEGY,
                z::zlibVersion(),
                std::mem::size_of::<z::z_stream>() as i32,
            )
        };
        if status != z::Z_OK {
            return Err(io::Error::other(format!("deflate init: {status}")));
        }
        Ok(Self {
            level: 4,
            stream,
            _arena: arena,
            scratch: Vec::with_capacity(super::COMPRESSED_FRAGMENT),
        })
    }

    // Called only between complete sync-flushes, with no buffered input.
    pub(super) fn adapt(&mut self, backlog: usize, players: usize, payload_len: usize) {
        let level = if backlog > 0 || players >= 32 || payload_len >= 16_384 { 1 } else { 4 };
        if level == self.level {
            return;
        }
        let mut scratch = [0u8; 64];
        self.stream.next_out = scratch.as_mut_ptr();
        self.stream.avail_out = 64;
        let status = unsafe { z::deflateParams(&mut *self.stream, level, z::Z_DEFAULT_STRATEGY) };
        self.stream.next_out = null_mut();
        debug_assert_eq!(self.stream.avail_out, 64);
        if status == z::Z_OK {
            self.level = level;
        }
    }

    pub(super) fn frames<E: From<io::Error>>(
        &mut self,
        text: &str,
        write: impl FnMut(Vec<u8>, bool, bool) -> Result<(), E>,
    ) -> Result<(), E> {
        self.frames_bytes(text.as_bytes(), write)
    }

    #[inline]
    fn trim_scratch(&mut self) {
        self.scratch.clear();
        if self.scratch.capacity() > MAX_SCRATCH_CAPACITY {
            self.scratch.shrink_to(super::COMPRESSED_FRAGMENT);
        }
    }

    pub(super) fn frames_bytes<E: From<io::Error>>(
        &mut self,
        data: &[u8],
        mut write: impl FnMut(Vec<u8>, bool, bool) -> Result<(), E>,
    ) -> Result<(), E> {
        let len = u32::try_from(data.len()).map_err(io::Error::other)?;
        self.scratch.clear();
        if self.scratch.capacity() < super::COMPRESSED_FRAGMENT {
            self.scratch.reserve(super::COMPRESSED_FRAGMENT);
        }
        self.scratch.extend_from_slice(&len.to_be_bytes());
        self.stream.next_in = data.as_ptr().cast_mut();
        self.stream.avail_in = len;
        loop {
            if self.scratch.len() == self.scratch.capacity() {
                let grow = self.scratch.len().clamp(super::COMPRESSED_FRAGMENT, 64 * 1024);
                self.scratch.reserve(grow);
            }
            let spare = self.scratch.spare_capacity_mut();
            let available = spare.len().min(u32::MAX as usize) as u32;
            self.stream.next_out = spare.as_mut_ptr().cast();
            self.stream.avail_out = available;
            // next_in is read-only and remains live until this function returns.
            // zlib initializes the prefix it reports as consumed in next_out.
            let status = unsafe { z::deflate(&mut *self.stream, z::Z_SYNC_FLUSH) };
            let n = (available - self.stream.avail_out) as usize;
            self.stream.next_out = null_mut();
            if status != z::Z_OK {
                self.stream.next_in = null_mut();
                self.trim_scratch();
                return Err(io::Error::other(format!("deflate: {status}")).into());
            }
            unsafe {
                let new_len = self.scratch.len() + n;
                self.scratch.set_len(new_len);
            }
            if self.stream.avail_in == 0 && self.stream.avail_out != 0 {
                break;
            }
        }
        self.stream.next_in = null_mut();
        let total = self.scratch.len();
        let mut offset = 0usize;
        let mut result = Ok(());
        while offset < total {
            let end = (offset + super::COMPRESSED_FRAGMENT).min(total);
            let first = offset == 0;
            let last = end == total;
            result = write(self.scratch[offset..end].to_vec(), first, last);
            if result.is_err() {
                break;
            }
            offset = end;
        }
        self.trim_scratch();
        result
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // A WS close discards the stream without a final DEFLATE block.
        unsafe {
            z::deflateEnd(&mut *self.stream);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Decompress, FlushDecompress};

    #[test]
    fn sync_flush_keeps_history_and_decodes_without_waiting_for_the_next_message() {
        for _ in 0..2 {
            let mut deflate = Encoder::new().unwrap();
            let mut inflate = Decompress::new(false);
            let large: String = {
                use rand::{Rng, SeedableRng};
                rand::rngs::StdRng::seed_from_u64(17)
                    .sample_iter(rand::distr::Alphanumeric)
                    .take(512 * 1024)
                    .map(char::from)
                    .collect()
            };
            for index in 0..1025 {
                let text = format!(
                    r#"{{"row":{},"name":"{}"}}"#,
                    index,
                    if index == 999 { large.clone() } else { "界".repeat(75) }
                );
                deflate.adapt(index % 2, if index % 3 == 0 { 32 } else { 1 }, text.len());
                let mut frame = Vec::new();
                deflate
                    .frames(&text, |chunk, first, last| {
                        assert_eq!(first, frame.is_empty());
                        if !last {
                            assert_eq!(chunk.len(), super::super::COMPRESSED_FRAGMENT);
                        }
                        frame.extend_from_slice(&chunk);
                        Ok::<_, io::Error>(())
                    })
                    .unwrap();
                assert_eq!(u32::from_be_bytes(frame[..4].try_into().unwrap()) as usize, text.len());
                assert!(frame.ends_with(&[0, 0, 255, 255]));
                let mut output = Vec::with_capacity(text.len() + 1);
                inflate
                    .decompress_vec(&frame[4..], &mut output, FlushDecompress::Sync)
                    .unwrap();
                assert_eq!(output, text.as_bytes());
            }
        }
    }

    #[test]
    fn adapt_uses_fast_level_on_backlog_crowd_or_large_payload() {
        let mut enc = Encoder::new().unwrap();
        assert_eq!(enc.level, 4);
        // Uncongested, low population, small payload stays at level 4.
        enc.adapt(0, 1, 512);
        assert_eq!(enc.level, 4);
        // Any backlog immediately drops to fast level 1 (never level 4 under congestion).
        enc.adapt(1, 1, 512);
        assert_eq!(enc.level, 1);
        // Back to idle + small restores level 4.
        enc.adapt(0, 16, 2048);
        assert_eq!(enc.level, 4);
        // Crowd >= 32 uses fast level 1.
        enc.adapt(0, 32, 512);
        assert_eq!(enc.level, 1);
        enc.adapt(0, 10, 512);
        assert_eq!(enc.level, 4);
        // Large payload >= 16 KiB uses fast level 1 even solo with zero backlog.
        enc.adapt(0, 1, 16_384);
        assert_eq!(enc.level, 1);
    }

    #[test]
    fn scratch_buffer_reuses_allocation_and_shrinks_after_oversized_burst() {
        use rand::{Rng, SeedableRng};

        let mut enc = Encoder::new().unwrap();
        let mut dec = Decompress::new(false);
        let initial_ptr = enc.scratch.as_ptr();
        let initial_cap = enc.scratch.capacity();
        assert!(initial_cap >= super::super::COMPRESSED_FRAGMENT);

        let mut roundtrip = |enc: &mut Encoder, payload: &[u8]| {
            let mut wire = Vec::new();
            let mut fragments = 0usize;
            enc.frames_bytes(payload, |chunk, first, last| {
                assert_eq!(first, fragments == 0);
                if !last {
                    assert_eq!(chunk.len(), super::super::COMPRESSED_FRAGMENT);
                } else {
                    assert!(!chunk.is_empty() && chunk.len() <= super::super::COMPRESSED_FRAGMENT);
                }
                wire.extend_from_slice(&chunk);
                fragments += 1;
                Ok::<_, io::Error>(())
            })
            .unwrap();
            assert_eq!(u32::from_be_bytes(wire[..4].try_into().unwrap()) as usize, payload.len());
            assert!(wire.ends_with(&[0, 0, 255, 255]));
            let mut out = Vec::with_capacity(payload.len() + 1);
            dec.decompress_vec(&wire[4..], &mut out, FlushDecompress::Sync).unwrap();
            assert_eq!(out, payload);
        };

        // Empty + consecutive small frames reuse the exact same scratch allocation.
        roundtrip(&mut enc, b"");
        for i in 0..32 {
            let msg = format!(r#"{{"t":"view_delta","seq":{i},"atoms":[[1,2,3,0,"floor",0]]}}"#);
            roundtrip(&mut enc, msg.as_bytes());
        }
        assert_eq!(enc.scratch.as_ptr(), initial_ptr, "small frames must reuse scratch buffer in place");
        assert_eq!(enc.scratch.capacity(), initial_cap);

        // Medium frame (~32 KiB incompressible) grows scratch <= MAX_SCRATCH_CAPACITY and keeps it warm.
        let mut rng = rand::rngs::StdRng::seed_from_u64(42);
        let medium: Vec<u8> = (0..32 * 1024).map(|_| rng.random()).collect();
        roundtrip(&mut enc, &medium);
        let warm_cap = enc.scratch.capacity();
        assert!(warm_cap > initial_cap && warm_cap <= MAX_SCRATCH_CAPACITY);
        let warm_ptr = enc.scratch.as_ptr();
        roundtrip(&mut enc, b"small after medium");
        assert_eq!(enc.scratch.as_ptr(), warm_ptr, "warm scratch under cap should stay reusable");

        // Oversized burst (> 256 KiB incompressible) streams cleanly and shrinks scratch back down.
        let huge: Vec<u8> = (0..400 * 1024).map(|_| rng.random()).collect();
        roundtrip(&mut enc, &huge);
        assert!(
            enc.scratch.capacity() <= MAX_SCRATCH_CAPACITY,
            "oversized scratch capacity {} should shrink below cap {}",
            enc.scratch.capacity(),
            MAX_SCRATCH_CAPACITY
        );

        // Stream history remains intact after shrinking.
        for i in 0..16 {
            let msg = format!("post-burst-frame-{i}-{}", "abcde".repeat(20));
            roundtrip(&mut enc, msg.as_bytes());
        }
    }
}
