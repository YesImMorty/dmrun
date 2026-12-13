//! Shared newline-delimited JSON-RPC protocol between `dmrun-client` and the
//! dedicated `dmrun-webview-host` companion process.
//!
//! Hosting GTK3 + WebKitGTK (Linux) / WebView2 (Windows) / WKWebView (macOS) in a
//! companion process eliminates Wayland/`winit` vs GTK3 toolkit conflicts while
//! giving every `browse()` and TGUI window a real OS browser engine.

use serde::{Deserialize, Serialize};

/// Commands sent from `dmrun-client` to `dmrun-webview-host` (one JSON object per line on stdin).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HostCommand {
    /// Configure the connected server's HTTP base URL and active cache scope for asset proxying.
    SetOrigin {
        http_origin: Option<String>,
        cache_scope: Option<String>,
    },
    /// Populate or update an in-memory `browse_rsc` asset served over `dmrun://rsc/<name>`.
    RegisterRsc {
        name: String,
        content_type: String,
        base64_bytes: String,
    },
    /// Open a new native WebView window or refresh an already-open window's HTML and size.
    OpenWindow {
        id: String,
        title: String,
        html: String,
        width: u32,
        height: u32,
        can_close: bool,
        can_resize: bool,
        full_size_lobby: bool,
    },
    /// Open a new native WebView window loading a live HTTP(S) URL (e.g. DMRun Studio)
    /// or navigate and focus an already-open window with the same `id`.
    OpenUrl {
        id: String,
        title: String,
        url: String,
        width: u32,
        height: u32,
        can_resize: bool,
    },
    /// Show or hide an existing native WebView window.
    SetVisible { id: String, visible: bool },
    /// Resize an existing native WebView window.
    ResizeWindow { id: String, width: u32, height: u32 },
    /// Bring an existing native WebView window to the foreground.
    FocusWindow { id: String },
    /// Close and destroy an existing native WebView window.
    CloseWindow { id: String },
    /// Execute JavaScript inside a hosted native WebView window.
    EvalJs { id: String, script: String },
    /// Shut down the companion process cleanly and close all windows.
    Shutdown,
}

/// Events emitted from `dmrun-webview-host` to `dmrun-client` (one JSON object per line on stdout).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HostEvent {
    /// Emitted once the platform GUI toolkit is initialized and ready for commands.
    Ready { backend: String },
    /// Raw `window.ipc.postMessage(...)` payload or intercepted `byond://...` / `?src=...` URL.
    IpcMessage { id: String, payload: String },
    /// Emitted when a user or compositor closes a hosted WebView window.
    WindowClosed { id: String },
    /// Forwarded browser console / runtime log entry from a hosted WebView.
    Log {
        id: String,
        level: String,
        message: String,
    },
    /// Fatal or recoverable companion error message.
    Error { message: String },
}

/// Machine-readable capability report printed by `dmrun-webview-host --check`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostCapabilities {
    pub binary: String,
    pub version: String,
    pub webview_compiled: bool,
    pub backend: String,
    pub platform: String,
    pub custom_protocol: String,
    pub supported_commands: Vec<String>,
}

/// Serialize a protocol message to a single newline-free JSON line.
pub fn encode_json_line<T: Serialize>(msg: &T) -> Result<String, serde_json::Error> {
    serde_json::to_string(msg)
}

/// Deserialize a single JSON line into a protocol message.
pub fn decode_json_line<T: for<'de> Deserialize<'de>>(line: &str) -> Result<T, serde_json::Error> {
    serde_json::from_str(line.trim())
}

// ── Minimal pure-Rust Base64 codec (RFC 4648 standard alphabet, zero extra deps) ──

const B64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Encode raw bytes as standard RFC 4648 Base64 (with `=` padding).
pub fn encode_base64(input: &[u8]) -> String {
    if input.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0;
    while i + 3 <= input.len() {
        let n = ((input[i] as u32) << 16) | ((input[i + 1] as u32) << 8) | (input[i + 2] as u32);
        out.push(B64_TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(B64_TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(B64_TABLE[((n >> 6) & 0x3f) as usize] as char);
        out.push(B64_TABLE[(n & 0x3f) as usize] as char);
        i += 3;
    }
    match input.len() - i {
        1 => {
            let n = (input[i] as u32) << 16;
            out.push(B64_TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(B64_TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push('=');
            out.push('=');
        }
        2 => {
            let n = ((input[i] as u32) << 16) | ((input[i + 1] as u32) << 8);
            out.push(B64_TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(B64_TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push(B64_TABLE[((n >> 6) & 0x3f) as usize] as char);
            out.push('=');
        }
        _ => {}
    }
    out
}

/// Decode standard RFC 4648 Base64 (ignoring ASCII whitespace).
pub fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let mut vals: Vec<u8> = Vec::with_capacity(input.len());
    let mut pad = 0usize;
    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            pad += 1;
            continue;
        }
        if pad > 0 {
            return Err("unexpected data after base64 padding".to_string());
        }
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(format!("invalid base64 byte: 0x{b:02x}")),
        };
        vals.push(v);
    }

    let total_chars = vals.len() + pad;
    if total_chars == 0 {
        return Ok(Vec::new());
    }
    if pad > 2 || !total_chars.is_multiple_of(4) || vals.len() % 4 == 1 {
        return Err("invalid base64 length or padding".to_string());
    }

    let mut out = Vec::with_capacity((total_chars / 4) * 3);
    let mut i = 0;
    while i + 4 <= vals.len() {
        let n = ((vals[i] as u32) << 18)
            | ((vals[i + 1] as u32) << 12)
            | ((vals[i + 2] as u32) << 6)
            | (vals[i + 3] as u32);
        out.push(((n >> 16) & 0xff) as u8);
        out.push(((n >> 8) & 0xff) as u8);
        out.push((n & 0xff) as u8);
        i += 4;
    }
    match vals.len() - i {
        2 => {
            let n = ((vals[i] as u32) << 18) | ((vals[i + 1] as u32) << 12);
            out.push(((n >> 16) & 0xff) as u8);
        }
        3 => {
            let n =
                ((vals[i] as u32) << 18) | ((vals[i + 1] as u32) << 12) | ((vals[i + 2] as u32) << 6);
            out.push(((n >> 16) & 0xff) as u8);
            out.push(((n >> 8) & 0xff) as u8);
        }
        _ => {}
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_roundtrip_all_lengths_and_binary() {
        let samples: &[&[u8]] = &[
            b"",
            b"f",
            b"fo",
            b"foo",
            b"foob",
            b"fooba",
            b"foobar",
            &[0x00, 0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0xff],
        ];
        for sample in samples {
            let enc = encode_base64(sample);
            let dec = decode_base64(&enc).expect("valid base64 must decode");
            assert_eq!(dec.as_slice(), *sample);
        }
        assert_eq!(encode_base64(b"foobar"), "Zm9vYmFy");
        assert!(decode_base64("abc!").is_err());
        assert!(decode_base64("a").is_err());
    }

    #[test]
    fn host_command_and_event_json_roundtrip() {
        let cmds = vec![
            HostCommand::SetOrigin {
                http_origin: Some("https://station.example.org/play".into()),
                cache_scope: Some("scope-123".into()),
            },
            HostCommand::RegisterRsc {
                name: "tgui.bundle.js".into(),
                content_type: "application/javascript; charset=utf-8".into(),
                base64_bytes: encode_base64(b"console.log('ok');"),
            },
            HostCommand::OpenWindow {
                id: "title_browser".into(),
                title: "SPLURT-zh Lobby".into(),
                html: "<html><body>Lobby</body></html>".into(),
                width: 1200,
                height: 780,
                can_close: true,
                can_resize: true,
                full_size_lobby: true,
            },
            HostCommand::OpenUrl {
                id: "dmrun-studio-atelier".into(),
                title: "DMRun Studio · Atelier".into(),
                url: "http://127.0.0.1:8400/?token=deadbeef#atelier".into(),
                width: 1380,
                height: 880,
                can_resize: true,
            },
            HostCommand::SetVisible {
                id: "tgui-window-1".into(),
                visible: true,
            },
            HostCommand::ResizeWindow {
                id: "tgui-window-1".into(),
                width: 640,
                height: 480,
            },
            HostCommand::FocusWindow {
                id: "title_browser".into(),
            },
            HostCommand::CloseWindow {
                id: "tgui-window-1".into(),
            },
            HostCommand::EvalJs {
                id: "tgui-window-1".into(),
                script: "window.dmrunDispatchOutput(\"update\",\"%7B%7D\")".into(),
            },
            HostCommand::Shutdown,
        ];
        for cmd in cmds {
            let line = encode_json_line(&cmd).unwrap();
            assert!(!line.contains('\n'));
            let back: HostCommand = decode_json_line(&line).unwrap();
            assert_eq!(back, cmd);
        }

        let events = vec![
            HostEvent::Ready {
                backend: "WebKitGTK (wry + GTK3)".into(),
            },
            HostEvent::IpcMessage {
                id: "tgui-window-1".into(),
                payload: "byond://?tgui=1&window_id=tgui-window-1&type=ready".into(),
            },
            HostEvent::WindowClosed {
                id: "tgui-window-1".into(),
            },
            HostEvent::Log {
                id: "title_browser".into(),
                level: "info".into(),
                message: "loaded".into(),
            },
            HostEvent::Error {
                message: "compiled without webview feature".into(),
            },
        ];
        for ev in events {
            let line = encode_json_line(&ev).unwrap();
            assert!(!line.contains('\n'));
            let back: HostEvent = decode_json_line(&line).unwrap();
            assert_eq!(back, ev);
        }

        // Exact wire format check required when compiled without webview feature
        let err_line = encode_json_line(&HostEvent::Error {
            message: "compiled without webview feature".into(),
        })
        .unwrap();
        assert_eq!(
            err_line,
            r#"{"type":"error","message":"compiled without webview feature"}"#
        );
    }

    #[test]
    fn open_url_command_wire_tag_and_roundtrip() {
        let cmd = HostCommand::OpenUrl {
            id: "dmrun-studio".into(),
            title: "DMRun Studio".into(),
            url: "http://127.0.0.1:8411/?token=0123456789abcdef#operator".into(),
            width: 1380,
            height: 880,
            can_resize: true,
        };
        let line = encode_json_line(&cmd).expect("encode OpenUrl");
        assert!(line.contains(r#""type":"open_url""#));
        let decoded: HostCommand = decode_json_line(&line).expect("decode OpenUrl");
        assert_eq!(decoded, cmd);
    }
}
