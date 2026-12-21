use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};
use std::fmt;

/// Maximum permitted uncompressed WebSocket JSON frame payload (64 MiB),
/// matching DMRun's `client/src/socket.ts`.
pub const MAX_DEFLATE_FRAME_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeflateError {
    FrameTooShort,
    InvalidUncompressedLength(usize),
    DecompressFailed(String),
    TruncatedFrame { expected: usize, got: usize },
    InvalidUtf8(String),
}

impl fmt::Display for DeflateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FrameTooShort => write!(f, "binary WebSocket frame shorter than 4-byte length header"),
            Self::InvalidUncompressedLength(n) => write!(f, "invalid uncompressed WebSocket JSON length: {n}"),
            Self::DecompressFailed(e) => write!(f, "raw DEFLATE decompression failed: {e}"),
            Self::TruncatedFrame { expected, got } => {
                write!(f, "truncated DEFLATE frame: expected {expected} bytes, inflated {got}")
            }
            Self::InvalidUtf8(e) => write!(f, "inflated WebSocket frame is not valid UTF-8: {e}"),
        }
    }
}

impl std::error::Error for DeflateError {}

/// Persistent raw-DEFLATE (`compress=deflate`) WebSocket binary frame decoder.
///
/// Each DMRun binary frame starts with a 4-byte big-endian `u32` uncompressed
/// length followed by raw DEFLATE bytes flushed with `Z_SYNC_FLUSH`. The sliding
/// LZ77 dictionary persists across messages for the lifetime of the socket.
pub struct SyncDeflateDecoder {
    inner: Decompress,
    scratch_out: Vec<u8>,
}

impl Default for SyncDeflateDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl SyncDeflateDecoder {
    pub fn new() -> Self {
        Self {
            inner: Decompress::new(false),
            scratch_out: Vec::new(),
        }
    }

    /// Inflate a single binary frame `[len_be: u32][raw_deflate_sync_bytes...]`
    /// into the decoder's reusable scratch buffer, avoiding per-frame allocation
    /// and zero-fill in steady state while keeping the LZ77 dictionary intact.
    pub fn decode_frame_slice(&mut self, frame: &[u8]) -> Result<&[u8], DeflateError> {
        if frame.len() < 4 {
            return Err(DeflateError::FrameTooShort);
        }
        let expected_len = u32::from_be_bytes([frame[0], frame[1], frame[2], frame[3]]) as usize;
        if expected_len == 0 || expected_len > MAX_DEFLATE_FRAME_BYTES {
            return Err(DeflateError::InvalidUncompressedLength(expected_len));
        }

        // Trim oversized scratch capacity after rare multi-MB keyframes while retaining
        // warm steady-state capacity for normal delta frames.
        const MAX_WARM_SCRATCH_BYTES: usize = 2 * 1024 * 1024;
        const TRIM_TARGET_BYTES: usize = 512 * 1024;
        if self.scratch_out.capacity() > MAX_WARM_SCRATCH_BYTES
            && expected_len <= TRIM_TARGET_BYTES
        {
            self.scratch_out.truncate(TRIM_TARGET_BYTES);
            self.scratch_out.shrink_to(TRIM_TARGET_BYTES);
        }
        if self.scratch_out.len() < expected_len {
            if self.scratch_out.capacity() < expected_len {
                let target = expected_len
                    .next_power_of_two()
                    .max(16 * 1024)
                    .min(MAX_DEFLATE_FRAME_BYTES);
                self.scratch_out.reserve(target.saturating_sub(self.scratch_out.len()));
            }
            self.scratch_out.resize(expected_len, 0);
        }

        let payload = &frame[4..];
        let mut written = 0usize;
        let mut consumed = 0usize;

        while written < expected_len {
            let before_in = self.inner.total_in();
            let before_out = self.inner.total_out();
            // Bound output slice strictly to `expected_len` so decompress never over-reads
            // into a subsequent logical frame.
            let status = self
                .inner
                .decompress(
                    &payload[consumed..],
                    &mut self.scratch_out[written..expected_len],
                    FlushDecompress::Sync,
                )
                .map_err(|e| DeflateError::DecompressFailed(e.to_string()))?;

            let delta_in = (self.inner.total_in() - before_in) as usize;
            let delta_out = (self.inner.total_out() - before_out) as usize;
            consumed += delta_in;
            written += delta_out;

            if written == expected_len {
                break;
            }
            if delta_in == 0 && delta_out == 0 {
                return Err(DeflateError::TruncatedFrame {
                    expected: expected_len,
                    got: written,
                });
            }
            if status == Status::StreamEnd && written < expected_len {
                return Err(DeflateError::TruncatedFrame {
                    expected: expected_len,
                    got: written,
                });
            }
        }

        // Drain any trailing sync-flush marker bytes (`00 00 FF FF`) if not yet consumed.
        if consumed < payload.len() {
            let mut scratch = [0u8; 16];
            while consumed < payload.len() {
                let before_in = self.inner.total_in();
                let before_out = self.inner.total_out();
                let _ = self.inner.decompress(
                    &payload[consumed..],
                    &mut scratch,
                    FlushDecompress::Sync,
                );
                let delta_in = (self.inner.total_in() - before_in) as usize;
                let delta_out = (self.inner.total_out() - before_out) as usize;
                consumed += delta_in;
                if delta_in == 0 && delta_out == 0 {
                    break;
                }
            }
        }

        Ok(&self.scratch_out[..expected_len])
    }

    /// Inflate a single binary frame `[len_be: u32][raw_deflate_sync_bytes...]`
    /// into owned raw UTF-8 JSON bytes while keeping the LZ77 dictionary intact.
    pub fn decode_frame_bytes(&mut self, frame: &[u8]) -> Result<Vec<u8>, DeflateError> {
        self.decode_frame_slice(frame).map(|s| s.to_vec())
    }

    /// Inflate a single binary frame into a UTF-8 JSON string.
    pub fn decode_frame_text(&mut self, frame: &[u8]) -> Result<String, DeflateError> {
        let bytes = self.decode_frame_slice(frame)?;
        std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|e| DeflateError::InvalidUtf8(e.to_string()))
    }
}

/// Companion raw-DEFLATE sync-flush encoder matching DMRun's server wire format
/// (useful for tests and loopback tools).
pub struct SyncDeflateEncoder {
    inner: Compress,
}

impl Default for SyncDeflateEncoder {
    fn default() -> Self {
        Self::new()
    }
}

impl SyncDeflateEncoder {
    pub fn new() -> Self {
        Self {
            inner: Compress::new(Compression::fast(), false),
        }
    }

    pub fn encode_frame(&mut self, data: &[u8]) -> Vec<u8> {
        let mut frame = Vec::with_capacity(4 + data.len() + 16);
        frame.extend_from_slice(&(data.len() as u32).to_be_bytes());

        let mut consumed = 0usize;
        let mut chunk = [0u8; 4096];
        loop {
            let before_in = self.inner.total_in();
            let before_out = self.inner.total_out();
            let _ = self
                .inner
                .compress(&data[consumed..], &mut chunk, FlushCompress::Sync);
            let delta_in = (self.inner.total_in() - before_in) as usize;
            let delta_out = (self.inner.total_out() - before_out) as usize;
            consumed += delta_in;
            frame.extend_from_slice(&chunk[..delta_out]);
            if consumed >= data.len() && delta_out < chunk.len() {
                break;
            }
        }
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_deflate_decoder_reuses_scratch_buffer_across_frames() {
        let mut enc = SyncDeflateEncoder::new();
        let mut dec = SyncDeflateDecoder::new();

        let p1 = b"{\"t\":\"view\",\"atoms\":[[1,10,10,0,\"floor\",0]]}";
        let p2 = b"{\"t\":\"view_delta\",\"atoms\":[[2,11,10,1,\"wall\",1]]}";
        let p3 = b"{\"t\":\"view_delta\",\"atoms\":[[3,12,10,2,\"ghost\",2]]}";

        let f1 = enc.encode_frame(p1);
        let f2 = enc.encode_frame(p2);
        let f3 = enc.encode_frame(p3);

        let ptr1 = {
            let s1 = dec.decode_frame_slice(&f1).expect("frame 1");
            assert_eq!(s1, p1);
            s1.as_ptr()
        };
        let ptr2 = {
            let s2 = dec.decode_frame_slice(&f2).expect("frame 2");
            assert_eq!(s2, p2);
            s2.as_ptr()
        };
        let ptr3 = {
            let s3 = dec.decode_frame_slice(&f3).expect("frame 3");
            assert_eq!(s3, p3);
            s3.as_ptr()
        };
        assert_eq!(ptr1, ptr2, "steady-state frames must reuse persistent scratch_out");
        assert_eq!(ptr2, ptr3, "steady-state frames must reuse persistent scratch_out");
    }
}
