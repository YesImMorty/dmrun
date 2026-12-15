//! Zero-dependency Linux XDG Desktop Portal (`org.freedesktop.portal.FileChooser`) client
//! over the session D-Bus Unix domain socket.
//!
//! Talks directly to `xdg-desktop-portal` (GNOME Files, KDE Dolphin, GTK, Hyprland, niri, etc.)
//! without requiring `zenity`, `kdialog`, `yad`, `gdbus`, or any external Rust/C crate dependencies.

#![cfg(target_os = "linux")]

use std::io::{Read, Write};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static TOKEN_SEQ: AtomicU64 = AtomicU64::new(1);

/// Kind of portal file/folder dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortalPickKind {
    OpenFile,
    SaveFile,
    OpenFolder,
}

/// Outcome of calling `org.freedesktop.portal.FileChooser`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortalPickOutcome {
    Selected(PathBuf),
    Cancelled,
    Unavailable(String),
}

/// Open a native Linux file/folder dialog via `org.freedesktop.portal.FileChooser`.
pub fn pick_via_xdg_portal(
    kind: PortalPickKind,
    title: &str,
    initial_dir: Option<&Path>,
    default_name: Option<&str>,
    filters: &[(String, Vec<String>)],
) -> PortalPickOutcome {
    match pick_via_xdg_portal_inner(kind, title, initial_dir, default_name, filters) {
        Ok(Some(path)) => PortalPickOutcome::Selected(path),
        Ok(None) => PortalPickOutcome::Cancelled,
        Err(reason) => PortalPickOutcome::Unavailable(reason),
    }
}

/// Lightweight live check confirming the session D-Bus & `org.freedesktop.portal.Desktop` exist.
#[cfg(test)]
pub fn probe_portal_owner() -> Result<bool, String> {
    let mut conn = DbusConn::connect_session()?;
    let serial = conn.send_method_call(
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "NameHasOwner",
        "s",
        |w| w.write_string("org.freedesktop.portal.Desktop"),
    )?;
    let reply = conn.read_reply(serial)?;
    let mut r = DbusReader::new(&reply.body, reply.little_endian);
    r.read_bool()
}

fn pick_via_xdg_portal_inner(
    kind: PortalPickKind,
    title: &str,
    initial_dir: Option<&Path>,
    default_name: Option<&str>,
    filters: &[(String, Vec<String>)],
) -> Result<Option<PathBuf>, String> {
    let mut conn = DbusConn::connect_session()?;

    let unique_name = conn.unique_name.clone();
    let sender_sanitized = unique_name
        .trim_start_matches(':')
        .replace('.', "_");
    let token = generate_handle_token();
    let expected_handle = format!(
        "/org/freedesktop/portal/desktop/request/{sender_sanitized}/{token}"
    );

    // Subscribe to Response BEFORE invoking OpenFile/SaveFile so we never miss a fast reply.
    let match_rule = format!(
        "type='signal',sender='org.freedesktop.portal.Desktop',interface='org.freedesktop.portal.Request',member='Response',path='{expected_handle}'"
    );
    let add_match_serial = conn.send_method_call(
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "AddMatch",
        "s",
        |w| w.write_string(&match_rule),
    )?;
    let _ = conn.read_reply(add_match_serial)?;

    let method = match kind {
        PortalPickKind::SaveFile => "SaveFile",
        PortalPickKind::OpenFile | PortalPickKind::OpenFolder => "OpenFile",
    };

    let call_serial = conn.send_method_call(
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.FileChooser",
        method,
        "ssa{sv}",
        |w| {
            w.write_string(""); // parent_window (empty string works cleanly across Wayland & X11)
            w.write_string(title);
            w.write_array(8, |aw| {
                aw.write_dict_entry_str_variant("handle_token", "s", |vw| {
                    vw.write_string(&token);
                });
                aw.write_dict_entry_str_variant("modal", "b", |vw| {
                    vw.write_bool(true);
                });
                if kind == PortalPickKind::OpenFolder {
                    aw.write_dict_entry_str_variant("directory", "b", |vw| {
                        vw.write_bool(true);
                    });
                }
                if let Some(dir) = initial_dir {
                    let mut bytes = dir.as_os_str().as_encoded_bytes().to_vec();
                    if !bytes.ends_with(&[0]) {
                        bytes.push(0);
                    }
                    aw.write_dict_entry_str_variant("current_folder", "ay", |vw| {
                        vw.write_byte_array(&bytes);
                    });
                }
                if kind == PortalPickKind::SaveFile {
                    if let Some(name) = default_name.filter(|s| !s.is_empty()) {
                        aw.write_dict_entry_str_variant("current_name", "s", |vw| {
                            vw.write_string(name);
                        });
                    }
                }
                if kind != PortalPickKind::OpenFolder && !filters.is_empty() {
                    aw.write_dict_entry_str_variant("filters", "a(sa(us))", |vw| {
                        vw.write_array(8, |fw| {
                            for (label, exts) in filters {
                                if exts.is_empty() {
                                    continue;
                                }
                                fw.align(8);
                                fw.write_string(label);
                                fw.write_array(8, |pw| {
                                    for ext in exts {
                                        let lower = format!("*.{}", ext.to_ascii_lowercase());
                                        pw.align(8);
                                        pw.write_u32(0); // 0 = glob pattern
                                        pw.write_string(&lower);
                                        let upper = format!("*.{}", ext.to_ascii_uppercase());
                                        if upper != lower {
                                            pw.align(8);
                                            pw.write_u32(0);
                                            pw.write_string(&upper);
                                        }
                                    }
                                });
                            }
                            // Always include an "All Files" fallback filter so users aren't trapped.
                            fw.align(8);
                            fw.write_string("All Files");
                            fw.write_array(8, |pw| {
                                pw.align(8);
                                pw.write_u32(0);
                                pw.write_string("*");
                            });
                        });
                    });
                }
            });
        },
    )?;

    let reply = conn.read_reply(call_serial)?;
    let mut rr = DbusReader::new(&reply.body, reply.little_endian);
    let actual_handle = rr.read_string()?;

    if actual_handle != expected_handle {
        let extra_rule = format!(
            "type='signal',sender='org.freedesktop.portal.Desktop',interface='org.freedesktop.portal.Request',member='Response',path='{actual_handle}'"
        );
        let s = conn.send_method_call(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "AddMatch",
            "s",
            |w| w.write_string(&extra_rule),
        )?;
        let _ = conn.read_reply(s)?;
    }

    // Clear short setup timeout while waiting for the user to interact with the native dialog.
    let _ = conn.stream.set_read_timeout(None);

    loop {
        let msg = conn.read_message()?;
        if msg.msg_type == MSG_TYPE_SIGNAL
            && msg.interface.as_deref() == Some("org.freedesktop.portal.Request")
            && msg.member.as_deref() == Some("Response")
            && msg.path.as_deref() == Some(actual_handle.as_str())
        {
            return parse_portal_response(&msg.body, msg.little_endian);
        }
    }
}

fn parse_portal_response(body: &[u8], little_endian: bool) -> Result<Option<PathBuf>, String> {
    let mut r = DbusReader::new(body, little_endian);
    let response_code = r.read_u32()?;
    if response_code != 0 {
        // 1 = user cancelled, 2 = closed/aborted
        return Ok(None);
    }
    let uris = read_response_uris(&mut r)?;
    for uri in uris {
        if let Some(path) = decode_file_uri(&uri) {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

fn read_response_uris(r: &mut DbusReader<'_>) -> Result<Vec<String>, String> {
    let arr_len = r.read_u32()? as usize;
    r.align(8)?;
    let end = r
        .pos
        .checked_add(arr_len)
        .ok_or_else(|| "D-Bus array length overflow".to_string())?;
    if end > r.buf.len() {
        return Err("D-Bus a{sv} array truncated".to_string());
    }
    let mut uris = Vec::new();
    while r.pos < end {
        r.align(8)?;
        if r.pos >= end {
            break;
        }
        let key = r.read_string()?;
        let sig = r.read_signature()?;
        if key == "uris" && sig == "as" {
            let str_arr_len = r.read_u32()? as usize;
            r.align(4)?;
            let str_end = r
                .pos
                .checked_add(str_arr_len)
                .ok_or_else(|| "D-Bus string array overflow".to_string())?;
            if str_end > end {
                return Err("D-Bus uris array truncated".to_string());
            }
            while r.pos < str_end {
                uris.push(r.read_string()?);
            }
        } else {
            r.skip_value(&sig)?;
        }
    }
    r.pos = end;
    Ok(uris)
}

/// Decode a `file://` URI (percent-encoded UTF-8 / raw POSIX bytes) into a `PathBuf`.
pub fn decode_file_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path_part = if let Some(stripped) = rest.strip_prefix("localhost/") {
        format!("/{stripped}")
    } else if rest.starts_with('/') {
        rest.to_string()
    } else {
        return None;
    };
    let bytes = percent_decode_bytes(path_part.as_bytes());
    if bytes.is_empty() {
        return None;
    }
    Some(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

fn percent_decode_bytes(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if input[i] == b'%' && i + 2 < input.len() {
            if let (Some(hi), Some(lo)) = (hex_val(input[i + 1]), hex_val(input[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(input[i]);
        i += 1;
    }
    out
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn generate_handle_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = TOKEN_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("dmrun_{}_{}_{}", std::process::id(), seq, (nanos as u64) & 0xffff_ffff)
}

fn current_uid() -> Result<u32, String> {
    std::fs::metadata("/proc/self")
        .map(|m| m.uid())
        .map_err(|e| format!("failed to read current uid: {e}"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum DbusSocketTarget {
    Path(PathBuf),
    Abstract(Vec<u8>),
}

fn parse_dbus_session_targets(
    dbus_addr_env: Option<&str>,
    xdg_runtime_dir: Option<&str>,
    uid: u32,
) -> Vec<DbusSocketTarget> {
    let mut targets = Vec::new();
    if let Some(addr) = dbus_addr_env {
        for entry in addr.split(';') {
            let trimmed = entry.trim();
            let Some(params) = trimmed.strip_prefix("unix:") else {
                continue;
            };
            for kv in params.split(',') {
                if let Some(raw_path) = kv.strip_prefix("path=") {
                    let bytes = percent_decode_bytes(raw_path.as_bytes());
                    if !bytes.is_empty() {
                        targets.push(DbusSocketTarget::Path(PathBuf::from(
                            std::ffi::OsString::from_vec(bytes),
                        )));
                    }
                } else if let Some(raw_abs) = kv.strip_prefix("abstract=") {
                    let bytes = percent_decode_bytes(raw_abs.as_bytes());
                    if !bytes.is_empty() {
                        targets.push(DbusSocketTarget::Abstract(bytes));
                    }
                }
            }
        }
    }
    if let Some(rt) = xdg_runtime_dir.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(rt).join("bus");
        if !targets.contains(&DbusSocketTarget::Path(p.clone())) {
            targets.push(DbusSocketTarget::Path(p));
        }
    }
    let fallback = PathBuf::from(format!("/run/user/{uid}/bus"));
    if !targets.contains(&DbusSocketTarget::Path(fallback.clone())) {
        targets.push(DbusSocketTarget::Path(fallback));
    }
    targets
}

const MSG_TYPE_METHOD_CALL: u8 = 1;
const MSG_TYPE_METHOD_RETURN: u8 = 2;
const MSG_TYPE_ERROR: u8 = 3;
const MSG_TYPE_SIGNAL: u8 = 4;

const HDR_PATH: u8 = 1;
const HDR_INTERFACE: u8 = 2;
const HDR_MEMBER: u8 = 3;
const HDR_ERROR_NAME: u8 = 4;
const HDR_REPLY_SERIAL: u8 = 5;
const HDR_DESTINATION: u8 = 6;
const HDR_SIGNATURE: u8 = 8;

struct DbusMessage {
    little_endian: bool,
    msg_type: u8,
    path: Option<String>,
    interface: Option<String>,
    member: Option<String>,
    error_name: Option<String>,
    reply_serial: Option<u32>,
    body: Vec<u8>,
}

struct DbusConn {
    stream: UnixStream,
    next_serial: u32,
    unique_name: String,
}

impl DbusConn {
    fn connect_session() -> Result<Self, String> {
        let uid = current_uid()?;
        let dbus_env = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok();
        let xdg_rt = std::env::var("XDG_RUNTIME_DIR").ok();
        let targets = parse_dbus_session_targets(dbus_env.as_deref(), xdg_rt.as_deref(), uid);

        let mut last_err = String::from("no D-Bus session socket found");
        let mut stream_opt = None;
        for target in targets {
            let attempt = match target {
                DbusSocketTarget::Path(ref p) => UnixStream::connect(p),
                DbusSocketTarget::Abstract(ref name) => SocketAddr::from_abstract_name(name)
                    .and_then(|sa| UnixStream::connect_addr(&sa)),
            };
            match attempt {
                Ok(s) => {
                    stream_opt = Some(s);
                    break;
                }
                Err(e) => last_err = format!("D-Bus connect failed: {e}"),
            }
        }
        let mut stream = stream_opt.ok_or(last_err)?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

        // SASL EXTERNAL authentication
        let uid_ascii = uid.to_string();
        let mut uid_hex = String::with_capacity(uid_ascii.len() * 2);
        for b in uid_ascii.as_bytes() {
            uid_hex.push_str(&format!("{b:02x}"));
        }
        stream
            .write_all(format!("\0AUTH EXTERNAL {uid_hex}\r\n").as_bytes())
            .map_err(|e| format!("D-Bus auth write failed: {e}"))?;
        stream
            .flush()
            .map_err(|e| format!("D-Bus auth flush failed: {e}"))?;

        let auth_line = read_crlf_line(&mut stream)?;
        if !auth_line.starts_with("OK ") {
            return Err(format!("D-Bus EXTERNAL auth rejected: {auth_line}"));
        }
        stream
            .write_all(b"BEGIN\r\n")
            .map_err(|e| format!("D-Bus BEGIN write failed: {e}"))?;
        stream
            .flush()
            .map_err(|e| format!("D-Bus BEGIN flush failed: {e}"))?;

        let mut conn = Self {
            stream,
            next_serial: 1,
            unique_name: String::new(),
        };

        // Hello() assigns our persistent unique bus name.
        let hello_serial = conn.send_method_call(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "Hello",
            "",
            |_| {},
        )?;
        let reply = conn.read_reply(hello_serial)?;
        let mut r = DbusReader::new(&reply.body, reply.little_endian);
        conn.unique_name = r.read_string()?;
        if conn.unique_name.is_empty() {
            return Err("D-Bus Hello returned empty unique name".to_string());
        }
        Ok(conn)
    }

    fn send_method_call<F>(
        &mut self,
        dest: &str,
        path: &str,
        iface: &str,
        member: &str,
        body_sig: &str,
        write_body: F,
    ) -> Result<u32, String>
    where
        F: FnOnce(&mut DbusWriter),
    {
        let serial = self.next_serial;
        self.next_serial = self.next_serial.wrapping_add(1).max(1);
        let raw = build_method_call_bytes(serial, dest, path, iface, member, body_sig, write_body);
        self.stream
            .write_all(&raw)
            .map_err(|e| format!("D-Bus write failed: {e}"))?;
        self.stream
            .flush()
            .map_err(|e| format!("D-Bus flush failed: {e}"))?;
        Ok(serial)
    }

    fn read_reply(&mut self, serial: u32) -> Result<DbusMessage, String> {
        loop {
            let msg = self.read_message()?;
            if msg.reply_serial == Some(serial) {
                if msg.msg_type == MSG_TYPE_ERROR {
                    let err_name = msg.error_name.as_deref().unwrap_or("org.freedesktop.DBus.Error");
                    let mut r = DbusReader::new(&msg.body, msg.little_endian);
                    let detail = r.read_string().unwrap_or_default();
                    return Err(if detail.is_empty() {
                        format!("D-Bus error: {err_name}")
                    } else {
                        format!("D-Bus error {err_name}: {detail}")
                    });
                }
                if msg.msg_type == MSG_TYPE_METHOD_RETURN {
                    return Ok(msg);
                }
            }
        }
    }

    fn read_message(&mut self) -> Result<DbusMessage, String> {
        let mut prefix = [0u8; 16];
        self.stream
            .read_exact(&mut prefix)
            .map_err(|e| format!("D-Bus read header failed: {e}"))?;
        let little_endian = match prefix[0] {
            b'l' => true,
            b'B' => false,
            other => return Err(format!("invalid D-Bus endianness byte: {other}")),
        };
        let msg_type = prefix[1];
        let body_len = read_u32_raw(&prefix[4..8], little_endian) as usize;
        let fields_len = read_u32_raw(&prefix[12..16], little_endian) as usize;

        if fields_len > 1024 * 1024 || body_len > 4 * 1024 * 1024 {
            return Err("D-Bus message exceeds safety limit".to_string());
        }

        let header_end_unpadded = 16 + fields_len;
        let pad = (8 - (header_end_unpadded % 8)) % 8;
        let mut rest = vec![0u8; fields_len + pad + body_len];
        self.stream
            .read_exact(&mut rest)
            .map_err(|e| format!("D-Bus read message body failed: {e}"))?;

        let mut header_buf = Vec::with_capacity(16 + fields_len);
        header_buf.extend_from_slice(&prefix);
        header_buf.extend_from_slice(&rest[..fields_len]);

        let mut hr = DbusReader::new(&header_buf, little_endian);
        hr.pos = 16;

        let mut path = None;
        let mut interface = None;
        let mut member = None;
        let mut error_name = None;
        let mut reply_serial = None;

        while hr.pos < header_buf.len() {
            hr.align(8)?;
            if hr.pos >= header_buf.len() {
                break;
            }
            let code = hr.read_u8()?;
            let sig = hr.read_signature()?;
            match (code, sig.as_str()) {
                (HDR_PATH, "o") => path = Some(hr.read_string()?),
                (HDR_INTERFACE, "s") => interface = Some(hr.read_string()?),
                (HDR_MEMBER, "s") => member = Some(hr.read_string()?),
                (HDR_ERROR_NAME, "s") => error_name = Some(hr.read_string()?),
                (HDR_REPLY_SERIAL, "u") => reply_serial = Some(hr.read_u32()?),
                _ => hr.skip_value(&sig)?,
            }
        }

        let body = rest[fields_len + pad..].to_vec();
        Ok(DbusMessage {
            little_endian,
            msg_type,
            path,
            interface,
            member,
            error_name,
            reply_serial,
            body,
        })
    }
}

fn read_crlf_line(stream: &mut UnixStream) -> Result<String, String> {
    // Read byte-by-byte so we never over-read D-Bus binary frames that follow BEGIN\r\n.
    let mut line = Vec::with_capacity(64);
    let mut byte = [0u8; 1];
    loop {
        stream
            .read_exact(&mut byte)
            .map_err(|e| format!("D-Bus auth read failed: {e}"))?;
        line.push(byte[0]);
        if line.len() > 4096 {
            return Err("D-Bus auth line too long".to_string());
        }
        if byte[0] == b'\n' {
            break;
        }
    }
    Ok(String::from_utf8_lossy(&line)
        .trim_end_matches(['\r', '\n'])
        .to_string())
}

fn build_method_call_bytes<F>(
    serial: u32,
    dest: &str,
    path: &str,
    iface: &str,
    member: &str,
    body_sig: &str,
    write_body: F,
) -> Vec<u8>
where
    F: FnOnce(&mut DbusWriter),
{
    let mut body = DbusWriter::new();
    write_body(&mut body);

    let mut msg = DbusWriter::new();
    msg.buf.push(b'l'); // little-endian
    msg.buf.push(MSG_TYPE_METHOD_CALL);
    msg.buf.push(0); // flags
    msg.buf.push(1); // protocol version
    msg.write_u32(body.buf.len() as u32);
    msg.write_u32(serial);

    msg.write_array(8, |hw| {
        hw.write_header_field_str(HDR_PATH, "o", path);
        hw.write_header_field_str(HDR_DESTINATION, "s", dest);
        hw.write_header_field_str(HDR_INTERFACE, "s", iface);
        hw.write_header_field_str(HDR_MEMBER, "s", member);
        if !body_sig.is_empty() {
            hw.align(8);
            hw.buf.push(HDR_SIGNATURE);
            hw.write_signature("g");
            hw.write_signature(body_sig);
        }
    });
    msg.align(8);
    msg.buf.extend_from_slice(&body.buf);
    msg.buf
}

struct DbusWriter {
    buf: Vec<u8>,
}

impl DbusWriter {
    fn new() -> Self {
        Self {
            buf: Vec::with_capacity(256),
        }
    }

    fn align(&mut self, n: usize) {
        let rem = self.buf.len() % n;
        if rem != 0 {
            self.buf.resize(self.buf.len() + (n - rem), 0);
        }
    }

    fn write_u32(&mut self, v: u32) {
        self.align(4);
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn write_bool(&mut self, v: bool) {
        self.write_u32(if v { 1 } else { 0 });
    }

    fn write_string(&mut self, s: &str) {
        self.write_u32(s.len() as u32);
        self.buf.extend_from_slice(s.as_bytes());
        self.buf.push(0);
    }

    fn write_signature(&mut self, sig: &str) {
        self.buf.push(sig.len() as u8);
        self.buf.extend_from_slice(sig.as_bytes());
        self.buf.push(0);
    }

    fn write_byte_array(&mut self, bytes: &[u8]) {
        self.write_u32(bytes.len() as u32);
        self.buf.extend_from_slice(bytes);
    }

    fn write_array<F>(&mut self, elem_align: usize, f: F)
    where
        F: FnOnce(&mut Self),
    {
        self.align(4);
        let len_pos = self.buf.len();
        self.buf.extend_from_slice(&0u32.to_le_bytes());
        self.align(elem_align);
        let start = self.buf.len();
        f(self);
        let byte_len = (self.buf.len() - start) as u32;
        self.buf[len_pos..len_pos + 4].copy_from_slice(&byte_len.to_le_bytes());
    }

    fn write_header_field_str(&mut self, code: u8, sig: &str, value: &str) {
        self.align(8);
        self.buf.push(code);
        self.write_signature(sig);
        self.write_string(value);
    }

    fn write_dict_entry_str_variant<F>(&mut self, key: &str, sig: &str, write_val: F)
    where
        F: FnOnce(&mut Self),
    {
        self.align(8);
        self.write_string(key);
        self.write_signature(sig);
        write_val(self);
    }
}

struct DbusReader<'a> {
    buf: &'a [u8],
    pos: usize,
    little_endian: bool,
}

impl<'a> DbusReader<'a> {
    fn new(buf: &'a [u8], little_endian: bool) -> Self {
        Self {
            buf,
            pos: 0,
            little_endian,
        }
    }

    fn align(&mut self, n: usize) -> Result<(), String> {
        let rem = self.pos % n;
        if rem != 0 {
            self.pos = self
                .pos
                .checked_add(n - rem)
                .ok_or_else(|| "D-Bus align overflow".to_string())?;
        }
        if self.pos > self.buf.len() {
            return Err("D-Bus unexpected EOF while aligning".to_string());
        }
        Ok(())
    }

    fn read_u8(&mut self) -> Result<u8, String> {
        if self.pos >= self.buf.len() {
            return Err("D-Bus unexpected EOF reading byte".to_string());
        }
        let b = self.buf[self.pos];
        self.pos += 1;
        Ok(b)
    }

    fn read_u16(&mut self) -> Result<u16, String> {
        self.align(2)?;
        if self.pos + 2 > self.buf.len() {
            return Err("D-Bus unexpected EOF reading u16".to_string());
        }
        let bytes = [self.buf[self.pos], self.buf[self.pos + 1]];
        self.pos += 2;
        Ok(if self.little_endian {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        })
    }

    fn read_u32(&mut self) -> Result<u32, String> {
        self.align(4)?;
        if self.pos + 4 > self.buf.len() {
            return Err("D-Bus unexpected EOF reading u32".to_string());
        }
        let v = read_u32_raw(&self.buf[self.pos..self.pos + 4], self.little_endian);
        self.pos += 4;
        Ok(v)
    }

    fn read_u64(&mut self) -> Result<u64, String> {
        self.align(8)?;
        if self.pos + 8 > self.buf.len() {
            return Err("D-Bus unexpected EOF reading u64".to_string());
        }
        let bytes: [u8; 8] = self.buf[self.pos..self.pos + 8]
            .try_into()
            .map_err(|_| "D-Bus u64 slice error".to_string())?;
        self.pos += 8;
        Ok(if self.little_endian {
            u64::from_le_bytes(bytes)
        } else {
            u64::from_be_bytes(bytes)
        })
    }

    #[cfg(test)]
    fn read_bool(&mut self) -> Result<bool, String> {
        Ok(self.read_u32()? != 0)
    }

    fn read_string(&mut self) -> Result<String, String> {
        let len = self.read_u32()? as usize;
        let end = self
            .pos
            .checked_add(len)
            .and_then(|e| e.checked_add(1))
            .ok_or_else(|| "D-Bus string length overflow".to_string())?;
        if end > self.buf.len() {
            return Err("D-Bus unexpected EOF reading string".to_string());
        }
        let s = String::from_utf8_lossy(&self.buf[self.pos..self.pos + len]).into_owned();
        self.pos = end;
        Ok(s)
    }

    fn read_signature(&mut self) -> Result<String, String> {
        let len = self.read_u8()? as usize;
        let end = self
            .pos
            .checked_add(len)
            .and_then(|e| e.checked_add(1))
            .ok_or_else(|| "D-Bus signature length overflow".to_string())?;
        if end > self.buf.len() {
            return Err("D-Bus unexpected EOF reading signature".to_string());
        }
        let s = String::from_utf8_lossy(&self.buf[self.pos..self.pos + len]).into_owned();
        self.pos = end;
        Ok(s)
    }

    fn skip_value(&mut self, sig: &str) -> Result<(), String> {
        let bytes = sig.as_bytes();
        let mut idx = 0;
        self.skip_single_type(bytes, &mut idx)
    }

    fn skip_single_type(&mut self, sig: &[u8], idx: &mut usize) -> Result<(), String> {
        if *idx >= sig.len() {
            return Err("D-Bus empty type signature".to_string());
        }
        let c = sig[*idx];
        *idx += 1;
        match c {
            b'y' => {
                let _ = self.read_u8()?;
            }
            b'n' | b'q' => {
                let _ = self.read_u16()?;
            }
            b'b' | b'i' | b'u' | b'h' => {
                let _ = self.read_u32()?;
            }
            b'x' | b't' | b'd' => {
                let _ = self.read_u64()?;
            }
            b's' | b'o' => {
                let _ = self.read_string()?;
            }
            b'g' => {
                let _ = self.read_signature()?;
            }
            b'v' => {
                let inner = self.read_signature()?;
                self.skip_value(&inner)?;
            }
            b'a' => {
                let elem_align = type_alignment(sig, *idx);
                let arr_len = self.read_u32()? as usize;
                self.align(elem_align)?;
                let end = self
                    .pos
                    .checked_add(arr_len)
                    .ok_or_else(|| "D-Bus skip array overflow".to_string())?;
                if end > self.buf.len() {
                    return Err("D-Bus skip array truncated".to_string());
                }
                self.pos = end;
                skip_type_token(sig, idx)?;
            }
            b'(' => {
                self.align(8)?;
                while *idx < sig.len() && sig[*idx] != b')' {
                    self.skip_single_type(sig, idx)?;
                }
                if *idx >= sig.len() || sig[*idx] != b')' {
                    return Err("D-Bus unclosed struct signature".to_string());
                }
                *idx += 1;
            }
            b'{' => {
                self.align(8)?;
                while *idx < sig.len() && sig[*idx] != b'}' {
                    self.skip_single_type(sig, idx)?;
                }
                if *idx >= sig.len() || sig[*idx] != b'}' {
                    return Err("D-Bus unclosed dict signature".to_string());
                }
                *idx += 1;
            }
            other => return Err(format!("unsupported D-Bus type code '{}'", other as char)),
        }
        Ok(())
    }
}

fn type_alignment(sig: &[u8], idx: usize) -> usize {
    match sig.get(idx).copied() {
        Some(b'y' | b'g' | b'v') => 1,
        Some(b'n' | b'q') => 2,
        Some(b'b' | b'i' | b'u' | b'h' | b's' | b'o' | b'a') => 4,
        Some(b'x' | b't' | b'd' | b'(' | b'{') => 8,
        _ => 1,
    }
}

fn skip_type_token(sig: &[u8], idx: &mut usize) -> Result<(), String> {
    if *idx >= sig.len() {
        return Err("D-Bus truncated signature".to_string());
    }
    let c = sig[*idx];
    *idx += 1;
    match c {
        b'a' => skip_type_token(sig, idx),
        b'(' => {
            while *idx < sig.len() && sig[*idx] != b')' {
                skip_type_token(sig, idx)?;
            }
            if *idx >= sig.len() {
                return Err("D-Bus unclosed struct in signature".to_string());
            }
            *idx += 1;
            Ok(())
        }
        b'{' => {
            while *idx < sig.len() && sig[*idx] != b'}' {
                skip_type_token(sig, idx)?;
            }
            if *idx >= sig.len() {
                return Err("D-Bus unclosed dict in signature".to_string());
            }
            *idx += 1;
            Ok(())
        }
        _ => Ok(()),
    }
}

fn read_u32_raw(slice: &[u8], little_endian: bool) -> u32 {
    let bytes = [slice[0], slice[1], slice[2], slice[3]];
    if little_endian {
        u32::from_le_bytes(bytes)
    } else {
        u32::from_be_bytes(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_file_uris_with_spaces_and_cjk() {
        assert_eq!(
            decode_file_uri("file:///home/sernseek/my%20maps/%E5%A4%A9%E5%85%B3.dmm"),
            Some(PathBuf::from("/home/sernseek/my maps/天关.dmm"))
        );
        assert_eq!(
            decode_file_uri("file://localhost/tmp/test.dme"),
            Some(PathBuf::from("/tmp/test.dme"))
        );
        assert_eq!(decode_file_uri("https://example.com/a.dmm"), None);
    }

    #[test]
    fn parses_dbus_session_address_variants() {
        let targets = parse_dbus_session_targets(
            Some("unix:path=/run/user/1000/bus,guid=abc;unix:abstract=/tmp/dbus-xyz"),
            Some("/run/user/1000"),
            1000,
        );
        assert_eq!(
            targets,
            vec![
                DbusSocketTarget::Path(PathBuf::from("/run/user/1000/bus")),
                DbusSocketTarget::Abstract(b"/tmp/dbus-xyz".to_vec()),
            ]
        );
    }

    #[test]
    fn roundtrips_portal_response_uris_and_cancel() {
        let mut w = DbusWriter::new();
        w.write_u32(0); // response = OK
        w.write_array(8, |aw| {
            aw.write_dict_entry_str_variant("other", "u", |vw| vw.write_u32(42));
            aw.write_dict_entry_str_variant("uris", "as", |vw| {
                vw.write_array(4, |sw| {
                    sw.write_string("file:///tmp/my%20station.dmm");
                });
            });
        });
        let got = parse_portal_response(&w.buf, true).expect("parse ok");
        assert_eq!(got, Some(PathBuf::from("/tmp/my station.dmm")));

        let mut cancel = DbusWriter::new();
        cancel.write_u32(1);
        cancel.write_array(8, |_| {});
        assert_eq!(parse_portal_response(&cancel.buf, true).unwrap(), None);
    }

    #[test]
    fn live_session_dbus_probe_when_bus_present() {
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
            return;
        }
        // Only verifies wire handshake + NameHasOwner without popping any GUI dialog.
        let has_portal = probe_portal_owner().expect("D-Bus Hello & NameHasOwner should succeed");
        let _ = has_portal;
    }
}
