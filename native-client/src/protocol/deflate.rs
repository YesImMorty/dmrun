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
        }
    }

    /// Inflate a single binary frame `[len_be: u32][raw_deflate_sync_bytes...]`
    /// into raw UTF-8 JSON bytes while keeping the LZ77 dictionary intact.
    pub fn decode_frame_bytes(&mut self, frame: &[u8]) -> Result<Vec<u8>, DeflateError> {
        if frame.len() < 4 {
            return Err(DeflateError::FrameTooShort);
        }
        let expected_len = u32::from_be_bytes([frame[0], frame[1], frame[2], frame[3]]) as usize;
        if expected_len == 0 || expected_len > MAX_DEFLATE_FRAME_BYTES {
            return Err(DeflateError::InvalidUncompressedLength(expected_len));
        }

        let payload = &frame[4..];
        let mut out = Vec::with_capacity(expected_len);
        let mut consumed = 0usize;

        while out.len() < expected_len {
            let before_in = self.inner.total_in();
            let before_out = self.inner.total_out();
            let remaining_out = expected_len - out.len();
            // Reserve exact remaining bytes so decompress_vec can write directly without over-reading
            // into a subsequent logical frame.
            let old_len = out.len();
            out.resize(old_len + remaining_out, 0);
            let status = self
                .inner
                .decompress(
                    &payload[consumed..],
                    &mut out[old_len..],
                    FlushDecompress::Sync,
                )
                .map_err(|e| DeflateError::DecompressFailed(e.to_string()))?;

            let delta_in = (self.inner.total_in() - before_in) as usize;
            let delta_out = (self.inner.total_out() - before_out) as usize;
            consumed += delta_in;
            out.truncate(old_len + delta_out);

            if out.len() == expected_len {
                break;
            }
            if delta_in == 0 && delta_out == 0 {
                return Err(DeflateError::TruncatedFrame {
                    expected: expected_len,
                    got: out.len(),
                });
            }
            if status == Status::StreamEnd && out.len() < expected_len {
                return Err(DeflateError::TruncatedFrame {
                    expected: expected_len,
                    got: out.len(),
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

        Ok(out)
    }

    /// Inflate a single binary frame into a UTF-8 JSON string.
    pub fn decode_frame_text(&mut self, frame: &[u8]) -> Result<String, DeflateError> {
        let bytes = self.decode_frame_bytes(frame)?;
        String::from_utf8(bytes).map_err(|e| DeflateError::InvalidUtf8(e.to_string()))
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
