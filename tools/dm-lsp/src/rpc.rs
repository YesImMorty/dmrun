//! Framed JSON-RPC 2.0 / DAP message I/O (`Content-Length` stdio framing).

use std::io::{self, BufRead, Write};

use serde::Serialize;
use serde_json::Value;

/// Maximum accepted JSON-RPC / DAP frame size (64 MiB).
const MAX_MESSAGE_BYTES: usize = 64 * 1024 * 1024;

/// Read a single `Content-Length`-framed JSON payload from `reader`.
///
/// Returns `Ok(None)` on clean EOF before any header line is read.
pub fn read_message<R: BufRead>(reader: &mut R) -> io::Result<Option<Value>> {
    let mut content_length: Option<usize> = None;
    let mut saw_any_header = false;
    let mut line = String::new();

    loop {
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            if !saw_any_header {
                return Ok(None);
            }
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "unexpected EOF while reading JSON-RPC headers",
            ));
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            if saw_any_header {
                break;
            }
            // Tolerate stray blank lines between frames.
            continue;
        }
        saw_any_header = true;
        if let Some((name, value)) = trimmed.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                let len = value.trim().parse::<usize>().map_err(|err| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("invalid Content-Length header: {err}"),
                    )
                })?;
                if len > MAX_MESSAGE_BYTES {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("message exceeds maximum size ({len} bytes)"),
                    ));
                }
                content_length = Some(len);
            }
        }
    }

    let len = content_length.ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "missing Content-Length header")
    })?;
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body)?;
    let value = serde_json::from_slice(&body)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, format!("invalid JSON: {err}")))?;
    Ok(Some(value))
}

/// Write a `Content-Length`-framed JSON payload to `writer` and flush it.
pub fn write_message<W: Write, T: Serialize>(writer: &mut W, payload: &T) -> io::Result<()> {
    let body = serde_json::to_vec(payload).map_err(|err| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("failed to serialize JSON payload: {err}"),
        )
    })?;
    write!(writer, "Content-Length: {}\r\n\r\n", body.len())?;
    writer.write_all(&body)?;
    writer.flush()
}

/// Encode a message into a `Content-Length`-framed byte buffer (useful in tests).
pub fn encode_message<T: Serialize>(payload: &T) -> io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    write_message(&mut buf, payload)?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Cursor;

    #[test]
    fn roundtrip_multiple_framed_messages() {
        let mut wire = Vec::new();
        let m1 = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize"});
        let m2 = json!({"jsonrpc": "2.0", "method": "initialized", "params": {}});
        write_message(&mut wire, &m1).unwrap();
        write_message(&mut wire, &m2).unwrap();

        let mut cursor = Cursor::new(wire);
        assert_eq!(read_message(&mut cursor).unwrap(), Some(m1));
        assert_eq!(read_message(&mut cursor).unwrap(), Some(m2));
        assert_eq!(read_message(&mut cursor).unwrap(), None);
    }

    #[test]
    fn handles_extra_headers_and_case_insensitive_length() {
        let body = r#"{"ok":true}"#;
        let raw = format!(
            "Content-Type: application/vscode-jsonrpc; charset=utf-8\r\ncontent-length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let mut cursor = Cursor::new(raw.into_bytes());
        assert_eq!(read_message(&mut cursor).unwrap(), Some(json!({"ok": true})));
    }
}
