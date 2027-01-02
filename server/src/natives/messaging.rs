use crate::interp::*;
use crate::net::CachedFile;
use crate::text;
use crate::value::*;
use std::sync::Arc;
use super::encoding::url_encode;
use super::tables::UI_MARK;
use super::util::arg;

const JSON_HEX_LUT: &[u8; 16] = b"0123456789abcdef";

/// Append a JSON-quoted string matching `serde_json::to_string` byte-for-byte
/// (keeps non-ASCII UTF-8 verbatim, escapes `"`, `\`, `\b`, `\f`, `\n`, `\r`, `\t`, `< 0x20`).
#[inline]
fn push_json_escaped_str(out: &mut String, s: &str) {
    out.push('"');
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut run_start = 0;
    while i < len {
        let b = bytes[i];
        if b >= 0x20 && b != b'"' && b != b'\\' {
            i += 1;
            continue;
        }
        if run_start < i {
            out.push_str(&s[run_start..i]);
        }
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            0x08 => out.push_str("\\b"),
            0x0c => out.push_str("\\f"),
            _ => {
                let esc = [
                    b'\\',
                    b'u',
                    b'0',
                    b'0',
                    JSON_HEX_LUT[(b >> 4) as usize],
                    JSON_HEX_LUT[(b & 0x0f) as usize],
                ];
                // SAFETY: `esc` is pure ASCII.
                out.push_str(unsafe { std::str::from_utf8_unchecked(&esc) });
            }
        }
        i += 1;
        run_start = i;
    }
    if run_start < len {
        out.push_str(&s[run_start..]);
    }
    out.push('"');
}

/// Direct encoder equivalent to `serde_json::json!({ "t": "msg", "text": text }).to_string()`.
#[inline]
pub(super) fn encode_msg_event_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len().saturating_add(24));
    out.push_str("{\"t\":\"msg\",\"text\":");
    push_json_escaped_str(&mut out, text);
    out.push('}');
    out
}

/// Direct encoder equivalent to `serde_json::json!(...)` for `output`/`browse`/`link` UI events
/// (preserves exact key order matching `serde_json/preserve_order`).
#[inline]
pub(super) fn encode_ui_event_json(kind: &str, arg1: &str, body: &str) -> String {
    match kind {
        "browse" => {
            let mut out = String::with_capacity(arg1.len().saturating_add(body.len()).saturating_add(40));
            out.push_str("{\"t\":\"browse\",\"options\":");
            push_json_escaped_str(&mut out, arg1);
            out.push_str(",\"html\":");
            push_json_escaped_str(&mut out, body);
            out.push('}');
            out
        }
        "link" => {
            let mut out = String::with_capacity(body.len().saturating_add(24));
            out.push_str("{\"t\":\"link\",\"url\":");
            push_json_escaped_str(&mut out, body);
            out.push('}');
            out
        }
        _ => {
            let mut out = String::with_capacity(arg1.len().saturating_add(body.len()).saturating_add(40));
            out.push_str("{\"t\":\"output\",\"control\":");
            push_json_escaped_str(&mut out, arg1);
            out.push_str(",\"text\":");
            push_json_escaped_str(&mut out, body);
            out.push('}');
            out
        }
    }
}

// Only a DM builtin can authorize an output marker to publish a cache entry.
fn resource_tag(kind: &str, argument: &str, body: &str) -> u64 {
    use std::collections::hash_map::RandomState;
    use std::hash::BuildHasher;
    static KEY: std::sync::LazyLock<RandomState> = std::sync::LazyLock::new(RandomState::new);
    KEY.hash_one((kind, argument, body))
}

// The marker retains the DM distinction between a compiled resource and file()
// even when both have exactly the same name. Include it in the authorization tag.
fn browse_resource_marker(kind: &str, argument: &str, source: &ResourceFile) -> Value {
    let origin = match source {
        ResourceFile::Cached(_) => 'c',
        ResourceFile::Filesystem(_) => 'f',
    };
    let argument = format!("{origin}:{argument}");
    let tag = resource_tag(kind, &argument, source);
    Value::str(&format!("{UI_MARK}{kind}\0{tag:016x}:{argument}\0{source}"))
}

fn browse_options(options: &str) -> String {
    options.split([';', '&', ',']).filter_map(|param| {
        let (key, value) = param.split_once('=')?;
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        let value = if key == "display" && value.eq_ignore_ascii_case("false") { "0" } else { value };
        Some(format!("{key}={value}"))
    }).collect::<Vec<_>>().join(";")
}

fn browse_option<'a>(options: &'a str, key: &str) -> Option<&'a str> {
    options.rsplit(';').filter_map(|param| param.split_once('='))
        .find_map(|(k, value)| (k == key).then_some(value))
}

/// SS13's simple transport publishes copies as asset.<hash>.<ext>.
/// A browser that has yet to receive its mapping can request the original name.
fn copied_asset_basename<'a>(source: &'a str, alias: &str) -> Option<&'a str> {
    let copied_name = crate::icons::generated_resource_name(source)?;
    if copied_name.contains(['/', '\\']) { return None; }
    let (digest, original) = copied_name.split_once('-')?;
    if digest.len() != 32 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
    let (_, ext) = original.rsplit_once('.')?;
    let (asset_digest, asset_ext) = alias.strip_prefix("asset.")?.split_once('.')?;
    (asset_digest == digest && asset_ext == ext).then_some(original)
}

const MAX_BROWSER_SOUND_SNAPSHOT_BYTES: u64 = 16 * 1024 * 1024;

fn filename_has_content_hash(path: &str) -> bool {
    let Some(name) = path.rsplit('/').next() else {
        return false;
    };
    name.split(['.', '-', '_'])
        .any(|tok| tok.len() >= 32 && tok.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn is_volatile_sound_dir(rel: &str) -> bool {
    let top = rel.split('/').next().unwrap_or("");
    top.eq_ignore_ascii_case("tmp")
        || top.eq_ignore_ascii_case("data")
        || top.eq_ignore_ascii_case("cache")
}

fn sanitize_sound_basename(rel: &str) -> String {
    let raw = rel.rsplit('/').next().unwrap_or("");
    let (raw_stem, raw_ext) = match raw.rsplit_once('.') {
        Some((s, e)) if !e.is_empty() => (s, Some(e)),
        _ => (raw, None),
    };
    let stem = raw_stem
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        .take(48)
        .collect::<String>()
        .trim_matches('.')
        .to_string();
    let ext = raw_ext
        .map(|e| {
            e.chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .take(12)
                .collect::<String>()
                .to_ascii_lowercase()
        })
        .filter(|e| !e.is_empty());
    let stem = if stem.is_empty() {
        "sound".to_string()
    } else {
        stem
    };
    match ext {
        Some(ext) => format!("{stem}.{ext}"),
        None => stem,
    }
}

fn write_sound_snapshot_file(dest: &std::path::Path, bytes: &[u8]) -> bool {
    use std::io::Write;
    if dest.is_file() {
        return true;
    }
    let Some(dir) = dest.parent() else {
        return false;
    };
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let Ok(mut tmp) = tempfile::NamedTempFile::new_in(dir) else {
        return false;
    };
    if tmp.write_all(bytes).is_err() {
        return false;
    }
    match tmp.persist_noclobber(dest) {
        Ok(_) => true,
        Err(err) => err.error.kind() == std::io::ErrorKind::AlreadyExists,
    }
}

struct BrowserSound<'a> {
    file: &'a str,
    vars: &'a VarStore,
}

impl serde::Serialize for BrowserSound<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut cue = serializer.serialize_map(None)?;
        cue.serialize_entry("t", "sound")?;
        cue.serialize_entry("file", self.file)?;
        for (ks, k, default) in [
            (sym::VOLUME, "volume", 100.0), (sym::CHANNEL, "channel", 0.0), (sym::REPEAT, "repeat", 0.0),
            (sym::WAIT, "wait", 0.0), (sym::FREQUENCY, "frequency", 0.0), (sym::PAN, "pan", 0.0),
            (sym::PRIORITY, "priority", 0.0),
            (sym::STATUS, "status", 0.0), (sym::X, "x", 0.0), (sym::Y, "y", 0.0), (sym::Z, "z", 0.0),
            (sym::FALLOFF, "falloff", 1.0), (sym::OFFSET, "offset", 0.0),
        ] {
            let value = self.vars.get_sym(ks).and_then(Value::as_num).unwrap_or(default);
            if value != default || ks == sym::VOLUME {
                cue.serialize_entry(k, &f64::from(value))?;
            }
        }
        cue.end()
    }
}

impl Vm {
    pub(crate) fn load_resource_marker(&self, entries: &[(ResourceFile, i32)]) -> Value {
        let mut payload = String::new();
        for (idx, (file, keep_time)) in entries.iter().enumerate() {
            if idx > 0 {
                payload.push('\n');
            }
            let origin = match file {
                ResourceFile::Cached(_) => 'c',
                ResourceFile::Filesystem(_) => 'f',
            };
            payload.push(origin);
            payload.push(':');
            payload.push_str(&keep_time.to_string());
            payload.push(':');
            payload.push_str(file.as_ref());
        }
        let tag = resource_tag("load_resource", "", &payload);
        Value::str(&format!("{UI_MARK}load_resource\0{tag:016x}\0{payload}"))
    }

    pub fn output(&mut self, target: &Value, msg: &Value) {
        let is_ui_directive = matches!(msg, Value::Text(t) if t.as_str().starts_with(UI_MARK));
        if self.standby_mode && matches!(target,Value::Resource(_)|Value::WorldLog){return}
        if let Value::Resource(path) = target {
            if is_ui_directive {
                return;
            }
            // `file << text` appends a line.
            use std::io::Write;
            let line = format!("{}\n", text::strip_markers(&self.flat(msg)));
            if let Some(parent) = std::path::Path::new(&**path).parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::OpenOptions::new().create(true).append(true).open(&**path).and_then(|mut f| f.write_all(line.as_bytes()));
            return;
        }
        if matches!(target, Value::WorldLog) {
            if is_ui_directive {
                return;
            }
            // One prefix per line, so multi-line messages stay recognizable.
            for line in text::strip_markers(&self.flat(msg)).split('\n') {
                self.emit_world_log(line);
            }
            return;
        }
        if matches!(msg, Value::Null) {
            return;
        }
        // A bare sound file plays, like sound(file).
        if matches!(msg, Value::Resource(file) if crate::net::is_audio(std::path::Path::new(&**file))) {
            if let Ok(sound) = self.native_sound(vec![(None, msg.clone())]) {
                self.output(target, &sound);
                return;
            }
        }
        let origin = crate::replay_visual::origin(target);
        let public = target.as_ref() == Some(self.world) || origin.is_some();
        if crate::replay_visual::recording() && !is_ui_directive && matches!(msg, Value::Text(_)) {
            let text = text::strip_markers(&self.flat(msg));
            let pos = origin.or_else(|| target.as_ref().and_then(|id| self.coords(id)));
            crate::replay_visual::record_chat(&text, public, pos);
        }
        let mut clients: smallvec::SmallVec<[ObjId; 4]> = smallvec::SmallVec::new();
        self.collect_recipients_small(target, &mut clients, 0);
        if let Value::Ref(id) = msg {
            if self.obj(*id).is_some_and(|o| o.kind != Kind::Appearance && self.has_type_flag(o.ty, tflags::IMAGE)) {
                for client in clients {
                    if let Ok(Value::List(images)) = self.get_var_sym(&Value::Ref(client), sym::IMAGES) {
                        if !images.borrow().contains(msg) {
                            self.gc_list_add_all(&images, msg);
                        }
                    }
                }
                return;
            }
            // `<< sound(...)` sends a sound cue.
            if self.obj(*id).is_some_and(|o| self.type_path(o.ty) == "/sound") {
                let (runtime_file, file) = {
                    let o = self.obj(*id).unwrap();
                    let file_value = o.vars.get_sym(sym::FILE);
                    let runtime_file = matches!(file_value, Some(Value::Resource(ResourceFile::Filesystem(_))));
                    let file = match file_value {
                        Some(Value::Resource(r)) => r.to_string(),
                        Some(v) => self.flat(v).to_string(),
                        None => String::new(),
                    };
                    (runtime_file, file)
                };
                let recording = crate::replay_visual::recording();
                let any_browser = clients
                    .iter()
                    .any(|c| self.clients.get(c).is_some_and(|cl| cl.native.is_none()));
                let cue = if any_browser || recording {
                    let browser_file = self.resolve_browser_sound_file(&file, runtime_file);
                    let o = self.obj(*id).unwrap();
                    // BYOND's /sound vars as the client plays them (see playSound in main.ts).
                    let cue = serde_json::to_string(&BrowserSound { file: &browser_file, vars: &o.vars })
                        .expect("serializing a sound cue to a string");
                    if recording {
                        if let Ok(mut s) = serde_json::from_str::<serde_json::Value>(&cue) {
                            s["vis"] = if public { "public" } else { "admin" }.into();
                            if let Some((x, y, z)) = origin {
                                s["x"] = x.into();
                                s["y"] = y.into();
                                s["z"] = z.into();
                            }
                            crate::replay_visual::event("sounds", s);
                        }
                    }
                    Some(cue)
                } else {
                    None
                };
                if let [c] = clients.as_slice() {
                    if let Some(cl) = self.clients.get(c).filter(|cl| cl.native.is_none()) {
                        if let Some(cue) = cue {
                            let _ = cl.out.send(cue);
                        }
                        return;
                    }
                }
                let mut native_sound = None;
                let any_native = clients
                    .iter()
                    .any(|c| self.clients.get(c).is_some_and(|cl| cl.native.is_some()));
                if any_native {
                    let env_sym = self.intern("environment");
                    let o = self.obj(*id).unwrap();
                    let num = |ks: Sym, default: f32| {
                        o.vars.get_sym(ks).and_then(|v| v.as_num()).unwrap_or(default)
                    };
                    let env = num(env_sym, -1.0);
                    let status = num(sym::STATUS, 0.0) as i32 as u8;
                    native_sound = Some(crate::byond_media::SoundPacket {
                        slot: crate::byond_media::NULL_SLOT,
                        repeat: num(sym::REPEAT, 0.0) != 0.0,
                        wait: num(sym::WAIT, 0.0) != 0.0,
                        channel: num(sym::CHANNEL, 0.0).clamp(0.0, f32::from(u16::MAX)) as u16,
                        volume: num(sym::VOLUME, 100.0),
                        pan: num(sym::PAN, 0.0),
                        frequency: num(sym::FREQUENCY, 0.0),
                        priority: num(sym::PRIORITY, 0.0) as u8,
                        status,
                        environment: env.clamp(-128.0, 127.0) as i8,
                        x: num(sym::X, 0.0),
                        y: num(sym::Y, 0.0),
                        z: num(sym::Z, 0.0),
                        falloff: num(sym::FALLOFF, 1.0),
                        offset: num(sym::OFFSET, 0.0),
                    });
                }
                let path = file.replace('\\', "/");
                let preload = if path.is_empty() {
                    Some(crate::byond_media::NULL_SLOT)
                } else if runtime_file {
                    // file("x") denotes today's contents even when 'x' was compiled.
                    None
                } else {
                    self.ext.native_resources.as_ref().and_then(|r| r.slot(&path))
                };
                for c in clients {
                    let Some(cl) = self.clients.get(&c) else { continue };
                    if cl.native.is_none() {
                        if let Some(cue) = &cue {
                            self.send_raw(c, cue);
                        }
                        continue;
                    }
                    if let Some(packet) = &mut native_sound {
                        // Drop ephemeral one-shot SFX while a slow DreamSeeker TCP socket is
                        // paused on map views; keep SOUND_UPDATE (bit 16), channel stops (empty
                        // file), and looping ambience/music reliable.
                        if (packet.status & 16 == 0)
                            && !packet.repeat
                            && !path.is_empty()
                            && cl.out.queued_native_views() >= crate::world::view::MAX_UNSENT_VIEWS
                        {
                            continue;
                        }
                        let slot = preload.or_else(|| crate::byond_native::browser_resource::late_sound_slot(
                            &cl.out, &self.rsc_root, &path,
                        )).or_else(|| (packet.status & 16 != 0).then_some(crate::byond_media::NULL_SLOT));
                        if let Some(slot) = slot {
                            packet.slot = slot;
                            cl.out.send_native(crate::byond_media::SOUND, crate::byond_media::encode_sound(packet));
                        } else {
                            eprintln!("[sound] native audio unavailable: {file:?}");
                        }
                    }
                }
                return;
            }
        }
        // browse()/output() markers become their own messages.
        if let Value::Text(t) = msg {
            if let Some(rest) = t.as_str().strip_prefix(UI_MARK) {
                let mut parts = rest.splitn(3, '\u{0}');
                let (kind, arg1, body) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
                if kind == "none" {
                    return;
                }
                if kind == "browse_rsc" || kind == "browse_file" {
                    let Some((tag, argument)) = arg1.split_once(':') else { return };
                    if u64::from_str_radix(tag, 16).ok() != Some(resource_tag(kind, argument, body)) {
                        return;
                    }
                    let Some((origin, argument)) = argument.split_once(':') else { return };
                    let source = match origin {
                        "c" => ResourceFile::Cached(body.into()),
                        "f" => ResourceFile::Filesystem(body.into()),
                        _ => return,
                    };
                    if kind == "browse_rsc" {
                        self.output_browser_resource(&clients, argument, &source, true);
                    } else {
                        let hidden = browse_option(argument, "display") == Some("0");
                        let alias = browse_option(argument, "file").filter(|name| !name.is_empty())
                            .or_else(|| if hidden { source.rsplit(['/', '\\']).next() } else { None });
                        if let Some(alias) = alias {
                            self.output_browser_resource(&clients, alias, &source, false);
                        }
                        if !hidden {
                            let html = self.read_resource_text(&source).unwrap_or_default();
                            self.send_ui_broadcast(&clients, "browse", argument, &html);
                        }
                    }
                    return;
                }
                if kind == "browse_text_file" {
                    let Some((tag, options)) = arg1.split_once(':') else { return };
                    if u64::from_str_radix(tag, 16).ok() != Some(resource_tag(kind, options, body)) {
                        return;
                    }
                    let Some(alias) = browse_option(options, "file").filter(|name| !name.is_empty()) else { return };
                    let body_bytes: Arc<[u8]> = Arc::from(body.as_bytes());
                    let mut browsers = clients.iter().filter_map(|id| self.clients.get(id))
                        .filter(|client| !client.out.is_native()).map(|client| &client.cache_scope).peekable();
                    if browsers.peek().is_some() {
                        self.cache_browser_resource(browsers, alias, CachedFile::from(Arc::clone(&body_bytes)), None, None);
                    }
                    let hidden = browse_option(options, "display") == Some("0");
                    let mut browser_msg: Option<Arc<str>> = None;
                    let mut native_body: Option<Arc<[u8]>> = None;
                    for id in clients {
                        let Some(cl) = self.clients.get(&id) else { continue };
                        // DreamSeeker handles the text and its file option in BROWSE.
                        if cl.out.is_native() {
                            let bytes = native_body.get_or_insert_with(|| {
                                crate::byond_ui::encode_browse_body(body, options).into()
                            });
                            cl.out.send_native_shared(crate::byond_ui::BROWSE, Arc::clone(bytes));
                        } else {
                            if cl.out.is_ss14() {
                                cl.out.send_ss14_browse_resource(alias, Arc::clone(&body_bytes));
                            }
                            if !hidden {
                                let message = browser_msg.get_or_insert_with(|| {
                                    serde_json::json!({ "t": "browse", "options": options, "html": body })
                                        .to_string()
                                        .into()
                                });
                                cl.out.broadcast_event(message);
                            }
                        }
                    }
                    return;
                }
                // ftp()/run(): the file under a one-time name only that player gets.
                if kind == "ftp" || kind == "run" {
                    let Some((tag, arg1)) = arg1.split_once(':') else { return };
                    if u64::from_str_radix(tag, 16).ok() != Some(resource_tag(kind, arg1, body)) || !std::path::Path::new(body).is_file() {
                        return;
                    }
                    use std::hash::BuildHasher;
                    for c in clients {
                        let token = std::collections::hash_map::RandomState::new().hash_one((c, body, self.time.to_bits()));
                        let key = format!("dl-{token:016x}/{arg1}");
                        let Some(connection) = self.clients.get(&c) else { continue };
                        let scope = &connection.cache_scope;
                        self.ext.rsc_cache.lock().unwrap().entry(scope.clone()).or_default().insert(key.clone(), std::path::PathBuf::from(body).into());
                        self.send(c, serde_json::json!({ "t": kind, "url": format!("/cache/{scope}/{key}"), "name": arg1 }));
                    }
                    return;
                }
                if kind == "load_resource" {
                    if u64::from_str_radix(arg1, 16).ok() != Some(resource_tag(kind, "", body)) {
                        return;
                    }
                    let mut entries = Vec::new();
                    for line in body.split('\n') {
                        let mut fields = line.splitn(3, ':');
                        let (Some(origin), Some(keep), Some(path)) = (fields.next(), fields.next(), fields.next()) else {
                            continue;
                        };
                        let Ok(keep_time) = keep.parse::<i32>() else { continue };
                        if path.is_empty() {
                            continue;
                        }
                        let file = match origin {
                            "c" => ResourceFile::Cached(path.into()),
                            "f" => ResourceFile::Filesystem(path.into()),
                            _ => continue,
                        };
                        entries.push((file, keep_time));
                    }
                    self.emit_preload(&clients, &entries);
                    return;
                }
                if kind != "browse" && kind != "link" && crate::replay_visual::recording() {
                    let pos = origin.or_else(|| target.as_ref().and_then(|id| self.coords(id)));
                    crate::replay_visual::record_output_directive(arg1, body, public, pos);
                }
                self.send_ui_broadcast(&clients, kind, arg1, body);
                return;
            }
        }
        if clients.len() == 1 {
            let c = clients[0];
            let rendered = self.render_for(c, msg);
            if let Some(cl) = self.clients.get(&c) {
                if cl.out.is_native() {
                    let body: Arc<[u8]> = crate::byond_ui::encode_msg_body(&rendered).into();
                    cl.out.send_native_shared(crate::byond_ui::MSG, body);
                } else {
                    let _ = cl.out.send(encode_msg_event_json(&rendered));
                }
            }
            return;
        }
        // Cache rendered text, browser JSON, and native BYOND body per distinct i18n catalog
        // pointer so 70-player chat broadcasts render and encode once per active locale.
        let mut by_catalog: smallvec::SmallVec<[(usize, String, Option<Arc<str>>, Option<Arc<[u8]>>); 4]> =
            smallvec::SmallVec::new();
        for c in clients {
            let Some(cl) = self.clients.get(&c) else { continue };
            let cat_key = self.catalog_for(c).map_or(0, |cat| cat as *const _ as usize);
            let idx = match by_catalog.iter().position(|(k, _, _, _)| *k == cat_key) {
                Some(i) => i,
                None => {
                    let rendered = self.render_for(c, msg);
                    by_catalog.push((cat_key, rendered, None, None));
                    by_catalog.len() - 1
                }
            };
            let entry = &mut by_catalog[idx];
            if cl.out.is_native() {
                let body = entry
                    .3
                    .get_or_insert_with(|| crate::byond_ui::encode_msg_body(&entry.1).into());
                cl.out.send_native_shared(crate::byond_ui::MSG, Arc::clone(body));
            } else {
                let json_msg = entry.2.get_or_insert_with(|| {
                    encode_msg_event_json(&entry.1).into()
                });
                cl.out.broadcast_event(json_msg);
            }
        }
    }

    /// Resolve the path emitted in a browser/desktop `BrowserSound` JSON cue.
    ///
    /// Web (`SoundPlayer.buffers`) and Desktop (`sound_cache` + `disk_cache`)
    /// cache audio permanently by `cue.file`. Static compiled sounds and
    /// already content-hashed runtime files pass through untouched, while
    /// mutable runtime sounds (or any sound whose on-disk metadata changed)
    /// are snapshotted into `<rsc_root>/data/dmrun-rsc/snd-<md5>-<basename>`.
    pub(crate) fn resolve_browser_sound_file<'a>(&mut self, file: &'a str, runtime_file: bool) -> std::borrow::Cow<'a, str> {
        use std::borrow::Cow;
        use std::io::Read;
        use std::path::Path;

        if file.is_empty() {
            return Cow::Borrowed(file);
        }
        let normalized: Cow<'a, str> = if file.contains('\\') {
            Cow::Owned(file.replace('\\', "/"))
        } else {
            Cow::Borrowed(file)
        };
        let rel = normalized.trim_start_matches("./");
        if rel.is_empty()
            || rel.starts_with('/')
            || rel.split('/').any(|seg| seg == "..")
            || crate::icons::generated_resource_name(rel).is_some()
        {
            return Cow::Borrowed(file);
        }
        if !crate::net::is_media(Path::new(rel)) {
            return Cow::Borrowed(file);
        }

        let unique_runtime = filename_has_content_hash(rel)
            || crate::prompt_upload::is_safe_prompt_rel_path(rel);

        // Fast path for live cache hits: one stat() without canonicalize().
        if !self.standby_mode {
            if let Some(cached) = self.ext.browser_sound_cache.get(rel).cloned() {
                if let Ok(meta) = std::fs::metadata(self.rsc_root.join(rel)) {
                    if meta.is_file() && crate::natives::SoundFileStamp::from_metadata(&meta) == cached.stamp {
                        match cached.resolved {
                            Some(snapshot) if self.rsc_root.join(&snapshot).is_file() => {
                                return Cow::Owned(snapshot);
                            }
                            None if !runtime_file || unique_runtime => {
                                return Cow::Borrowed(file);
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        // Resolve the backing file inside `rsc_root` (or standby overlay).
        let source_path = if self.standby_mode && crate::standby::overlay_active() {
            match crate::standby::overlay_read_path(Path::new(rel)) {
                crate::standby::OverlayRead::Deleted => return Cow::Borrowed(file),
                crate::standby::OverlayRead::Overlay(staged) => {
                    if !crate::net::is_media(&staged) || !staged.is_file() {
                        return Cow::Borrowed(file);
                    }
                    staged
                }
                crate::standby::OverlayRead::Real => {
                    let Some(p) = crate::net::safe_join(&self.rsc_root, rel, true)
                        .filter(|p| crate::net::is_media(p) && p.is_file())
                    else {
                        return Cow::Borrowed(file);
                    };
                    p
                }
            }
        } else {
            let Some(p) = crate::net::safe_join(&self.rsc_root, rel, true)
                .filter(|p| crate::net::is_media(p) && p.is_file())
            else {
                return Cow::Borrowed(file);
            };
            p
        };

        let Ok(meta) = std::fs::metadata(&source_path) else {
            return Cow::Borrowed(file);
        };
        if !meta.is_file() {
            return Cow::Borrowed(file);
        }
        let stamp = crate::natives::SoundFileStamp::from_metadata(&meta);

        if let Some(cached) = self.ext.browser_sound_cache.get(rel).cloned() {
            if cached.stamp == stamp {
                match cached.resolved {
                    Some(snapshot) => {
                        let exists = if self.standby_mode && crate::standby::overlay_active() {
                            self.rsc_root.join(&snapshot).is_file()
                                || matches!(
                                    crate::standby::overlay_read_path(Path::new(&snapshot)),
                                    crate::standby::OverlayRead::Overlay(p) if p.is_file()
                                )
                        } else {
                            self.rsc_root.join(&snapshot).is_file()
                        };
                        if exists {
                            return Cow::Owned(snapshot);
                        }
                    }
                    None if !runtime_file || unique_runtime => {
                        return Cow::Borrowed(file);
                    }
                    None => {}
                }
            }
            // Otherwise: file changed on disk, snapshot vanished, or upgraded to `file(...)`.
        } else {
            let is_compiled = !runtime_file
                && (self.ext.native_resources.as_ref().is_some_and(|r| r.slot(rel).is_some())
                    || self.compiled_resources.as_ref().is_some_and(|c| c.contains(rel)));
            let pre_boot_static = !runtime_file
                && !is_volatile_sound_dir(rel)
                && stamp.modified.is_some_and(|m| m <= self.boot_time);
            if unique_runtime || is_compiled || pre_boot_static {
                self.ext.browser_sound_cache.insert(
                    rel.to_owned(),
                    crate::natives::BrowserSoundCacheEntry {
                        stamp,
                        resolved: None,
                    },
                );
                return Cow::Borrowed(file);
            }
        }

        if stamp.len == 0 || stamp.len > MAX_BROWSER_SOUND_SNAPSHOT_BYTES {
            return Cow::Borrowed(file);
        }
        let Ok(Some((mut opened, open_len))) = crate::net::open_regular(&source_path) else {
            return Cow::Borrowed(file);
        };
        if open_len == 0 || open_len > MAX_BROWSER_SOUND_SNAPSHOT_BYTES {
            return Cow::Borrowed(file);
        }
        let open_stamp = opened
            .metadata()
            .ok()
            .map(|m| crate::natives::SoundFileStamp::from_metadata(&m))
            .unwrap_or(stamp);
        let mut bytes = Vec::with_capacity(open_len as usize);
        if (&mut opened)
            .take(MAX_BROWSER_SOUND_SNAPSHOT_BYTES + 1)
            .read_to_end(&mut bytes)
            .is_err()
        {
            return Cow::Borrowed(file);
        }
        if bytes.is_empty() || bytes.len() as u64 > MAX_BROWSER_SOUND_SNAPSHOT_BYTES {
            return Cow::Borrowed(file);
        }
        let after_stamp = opened
            .metadata()
            .ok()
            .map(|m| crate::natives::SoundFileStamp::from_metadata(&m));

        let Some(digest) = super::encoding::hash("md5", &bytes) else {
            return Cow::Borrowed(file);
        };
        let base = sanitize_sound_basename(rel);
        let snapshot_rel = format!("{}/snd-{digest}-{base}", crate::icons::GENERATED_DIR);

        if self.standby_mode {
            if !self.rsc_root.join(&snapshot_rel).is_file() {
                if crate::standby::overlay_active() {
                    let Some(staged) = crate::standby::overlay_write_path(Path::new(&snapshot_rel)) else {
                        return Cow::Borrowed(file);
                    };
                    if !write_sound_snapshot_file(&staged, &bytes) {
                        return Cow::Borrowed(file);
                    }
                } else {
                    return Cow::Borrowed(file);
                }
            }
        } else if !write_sound_snapshot_file(&self.rsc_root.join(&snapshot_rel), &bytes) {
            return Cow::Borrowed(file);
        }

        if after_stamp == Some(open_stamp) {
            self.ext.browser_sound_cache.insert(
                rel.to_owned(),
                crate::natives::BrowserSoundCacheEntry {
                    stamp: open_stamp,
                    resolved: Some(snapshot_rel.clone()),
                },
            );
        }
        Cow::Owned(snapshot_rel)
    }

    fn cache_browser_resource<'a>(
        &self,
        scopes: impl Iterator<Item = &'a String>,
        alias: &str,
        mut file: CachedFile,
        copied_basename: Option<&str>,
        source_basename: Option<&str>,
    ) {
        let basename = alias.rsplit(['/', '\\']).next()
            .filter(|base| !base.is_empty() && *base != alias && *base != "." && *base != "..");
        self.ext.resource_pool.borrow_mut().share(&mut file);
        let mut files = self.ext.rsc_cache.lock().unwrap();
        for scope in scopes {
            let entries = files.entry(scope.clone()).or_default();
            for name in [Some(alias), basename, copied_basename].into_iter().flatten() {
                entries.insert(name.to_owned(), file.clone());
            }
            if let Some(name) = source_basename.filter(|name| *name != alias) {
                entries.entry(name.to_owned()).or_insert_with(|| file.clone());
            }
        }
    }

    fn output_browser_resource(&self, clients: &[ObjId], alias: &str, source: &ResourceFile, index_source_basename: bool) {
        use crate::byond_native::browser_resource::{valid_alias, Asset};
        use std::path::Path;

        let mut browsers = Vec::new();
        let mut native = Vec::new();
        let mut ss14 = Vec::new();
        for client in clients.iter().filter_map(|id| self.clients.get(id)) {
            if client.out.is_native() {
                native.push(&client.out);
            } else {
                browsers.push(&client.cache_scope);
                if client.out.is_ss14() {
                    ss14.push(&client.out);
                }
            }
        }
        if !native.is_empty() && !valid_alias(alias) {
            eprintln!("[browse_rsc] native alias is not a relative cache name");
            native.clear();
        }
        if native.is_empty() && browsers.is_empty() { return; }

        let source = source.normalized();
        let path = self.rsc_root.join(source.as_ref());
        let alias_for_log = || alias.chars().take(128).collect::<String>();
        let asset = self.compiled_browser_resource(&source).and_then(|compiled| {
            if let Some((file, allowed)) = compiled {
                return Ok((file, allowed, None));
            }
            let relative = path.strip_prefix(&self.rsc_root).ok().and_then(Path::to_str);
            let allowed = if native.is_empty() { None } else {
                relative.and_then(|rel| crate::net::safe_join(&self.rsc_root, rel, true))
            };
            let file = if !browsers.is_empty() {
                CachedFile::snapshot(allowed.as_deref().unwrap_or(&path))?
            } else if let Some(path) = &allowed {
                CachedFile::from(path.clone())
            } else {
                return Err(std::io::Error::other("native source is missing or outside the game resource roots"));
            };
            let native_allowed = allowed.is_some();
            Ok((file, native_allowed, allowed))
        });
        let (file, native_allowed, canonical_path) = match asset {
            Ok(asset) => asset,
            Err(e) => {
                eprintln!("[browse_rsc] could not send {:?}: {e}", alias_for_log());
                return;
            }
        };
        if !browsers.is_empty() {
            let copied_basename = match &source {
                ResourceFile::Cached(name) => copied_asset_basename(name, alias),
                ResourceFile::Filesystem(_) => None,
            };
            // Stylesheets can refer to the original filename before the game
            // sends the mapping for a content-hashed alias.
            let source_basename = if index_source_basename {
                Path::new(source.as_ref()).file_name().and_then(|name| name.to_str())
            } else {
                None
            };
            self.cache_browser_resource(browsers.into_iter(), alias, file.clone(), copied_basename, source_basename);
            if crate::skin::is_font(source.as_ref()) || crate::skin::is_font(alias) {
                let name = Path::new(source.as_ref()).file_name().and_then(|name| name.to_str()).unwrap_or(alias);
                for &id in clients {
                    if self.clients.get(&id).is_some_and(|client| !client.out.is_native()) {
                        self.send(id, serde_json::json!({ "t": "font_resource", "file": alias, "name": name }));
                    }
                }
            }
        }
        if !ss14.is_empty() {
            const MAX_SS14_BROWSE_RSC_BYTES: usize = 32 * 1024 * 1024;
            match file.read_vec(MAX_SS14_BROWSE_RSC_BYTES) {
                Ok(bytes) => {
                    let shared: Arc<[u8]> = Arc::from(bytes);
                    for out in ss14 {
                        out.send_ss14_browse_resource(alias, Arc::clone(&shared));
                    }
                }
                Err(e) => eprintln!("[browse_rsc] ss14 resource {:?} omitted: {e}", alias_for_log()),
            }
        }
        if native.is_empty() { return; }
        if !native_allowed {
            eprintln!("[browse_rsc] native source outside the game resource roots for {:?}", alias_for_log());
            return;
        }
        let name = path.file_name().and_then(|v| v.to_str()).unwrap_or("");
        // PNG aliases for DM icon datums address the PNG pixels of their DMI.
        let preview_name;
        let name = if name.to_ascii_lowercase().ends_with(".dmi") && alias.to_ascii_lowercase().ends_with(".png") {
            preview_name = format!("{}.png", &name[..name.len() - 4]);
            &preview_name
        } else { name };
        match Asset::read_cached(&file, canonical_path.as_deref(), name) {
            Ok(asset) => {
                for out in native { out.send_browser_resource(alias, asset.clone()); }
            }
            Err(e) => eprintln!("[browse_rsc] native resource {:?} omitted: {e}", alias_for_log()),
        }
    }

    pub fn collect_recipients(&self, t: &Value, out: &mut Vec<ObjId>, depth: u32) {
        match t {
            Value::Ref(id) => match self.obj(*id).map(|o| o.kind) {
                Some(Kind::Client) => out.push(*id),
                Some(Kind::Mob) => {
                    if let Some(Value::Ref(c)) = self.obj(*id).unwrap().vars.get_sym(sym::CLIENT) {
                        if self.clients.contains_key(c) {
                            out.push(*c);
                        }
                    }
                }
                Some(Kind::World) => out.extend(self.clients.keys().copied()),
                _ => {}
            },
            Value::List(l) if depth == 0 => {
                for item in &self.list_items_vec(l) {
                    self.collect_recipients(item, out, depth + 1);
                }
            }
            _ => {}
        }
    }

    fn collect_recipients_small(&self, t: &Value, out: &mut smallvec::SmallVec<[ObjId; 4]>, depth: u32) {
        match t {
            Value::Ref(id) => match self.obj(*id).map(|o| o.kind) {
                Some(Kind::Client) => out.push(*id),
                Some(Kind::Mob) => {
                    if let Some(Value::Ref(c)) = self.obj(*id).unwrap().vars.get_sym(sym::CLIENT) {
                        if self.clients.contains_key(c) {
                            out.push(*c);
                        }
                    }
                }
                Some(Kind::World) => out.extend(self.clients.keys().copied()),
                _ => {}
            },
            Value::List(l) if depth == 0 => {
                for item in &self.list_items_vec(l) {
                    self.collect_recipients_small(item, out, depth + 1);
                }
            }
            _ => {}
        }
    }

    pub fn catalog_for(&self, client: ObjId) -> Option<&crate::i18n::Catalog> {
        let locale = &self.clients.get(&client)?.locale;
        if locale == "en" {
            None
        } else {
            self.catalogs.get(locale)
        }
    }

    pub fn render_for(&self, client: ObjId, msg: &Value) -> String {
        let cat = self.catalog_for(client);
        match msg {
            Value::Text(t) => t.render(cat),
            Value::Ref(id) => match (self.snapshot(*id), cat) {
                (Some(s), Some(c)) => c.atom_name(&s),
                _ => self.to_text(msg).render(cat),
            },
            other => self.to_text(other).render(cat),
        }
    }

    fn send_ui_broadcast(&self, clients: &[ObjId], kind: &str, arg1: &str, body: &str) {
        let mut browser_msg: Option<Arc<str>> = None;
        let mut native_frame: Option<(u16, Arc<[u8]>)> = None;
        let log_browse = kind == "browse" && crate::byond_native::native_ui_stats();
        for &c in clients {
            let Some(cl) = self.clients.get(&c) else { continue };
            if cl.out.is_native() {
                if log_browse {
                    let window = arg1
                        .split(';')
                        .find_map(|part| part.trim().strip_prefix("window="))
                        .filter(|id| {
                            id.len() <= 100
                                && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                        });
                    if let Some(window) = window {
                        eprintln!("[native-ui] browse window={window} html_bytes={}", body.len());
                    }
                }
                let (wire_kind, wire_body) = native_frame.get_or_insert_with(|| match kind {
                    "browse" => (
                        crate::byond_ui::BROWSE,
                        crate::byond_ui::encode_browse_body(body, arg1).into(),
                    ),
                    "link" => (
                        crate::byond_ui::LINK,
                        crate::byond_ui::encode_link_body(body).into(),
                    ),
                    _ => (
                        crate::byond_ui::OUTPUT,
                        crate::byond_ui::encode_output_body(body, arg1).into(),
                    ),
                });
                cl.out.send_native_shared(*wire_kind, Arc::clone(wire_body));
            } else {
                let msg = browser_msg.get_or_insert_with(|| {
                    encode_ui_event_json(kind, arg1, body).into()
                });
                cl.out.broadcast_event(msg);
            }
        }
    }

    pub fn send(&self, client: ObjId, msg: serde_json::Value) {
        self.send_raw(client, &msg.to_string());
    }

    pub fn send_raw(&self, client: ObjId, text: &str) {
        if let Some(c) = self.clients.get(&client) {
            let _ = c.out.send(text.to_string());
        }
    }
    pub(crate) fn global_output(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "output" => {
                let control_owned;
                let control: &str = match a.get(1) {
                    Some(Value::Text(t)) => t.as_str(),
                    Some(Value::Null) | None => "",
                    Some(other) => {
                        control_owned = self.flat(other);
                        &control_owned
                    }
                };
                if control.is_empty() {
                    a.first().cloned().unwrap_or(Value::Null)
                } else {
                    let msg_owned;
                    let msg: &str = match a.first() {
                        Some(Value::Text(t)) => t.as_str(),
                        Some(Value::Null) | None => "",
                        Some(other) => {
                            msg_owned = self.flat(other);
                            &msg_owned
                        }
                    };
                    let mut buf = String::with_capacity(UI_MARK.len() + 8 + control.len() + msg.len());
                    buf.push_str(UI_MARK);
                    buf.push_str("output\0");
                    buf.push_str(control);
                    buf.push('\0');
                    buf.push_str(msg);
                    Value::str(&buf)
                }
            }
            _ => return Ok(None),
        }))
    }

    pub(crate) fn ext_rsc(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        if name != "browse_rsc" { return Ok(None); }
        let Value::Resource(file) = self.icon_var_value(arg(a, 0)) else { return Ok(Some(Value::Null)) };
        let alias = match arg(a, 1) {
            Value::Null => std::path::Path::new(&*file).file_name()
                .map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            v => self.flat(&v).to_string(),
        };
        if alias.is_empty() || alias.contains('\0') || file.contains('\0') {
            eprintln!("[browse_rsc] invalid empty alias or NUL in resource name");
            return Ok(Some(Value::Null));
        }
        Ok(Some(browse_resource_marker("browse_rsc", &alias, &file)))
    }

    pub(crate) fn global_ui(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            // browse()/output() build a value that `<<` turns into a UI message.
            "browse" => {
                let opts = browse_options(&self.flat(&arg(a, 1)));
                let named = browse_option(&opts, "file").is_some_and(|name| !name.is_empty());
                let hidden = browse_option(&opts, "display") == Some("0");
                let body = if named || hidden {
                    self.icon_var_value(arg(a, 0))
                } else {
                    arg(a, 0)
                };
                if !opts.contains('\0') {
                    match &body {
                        Value::Resource(r) if !r.contains('\0') && (named || hidden) => {
                            return Ok(Some(browse_resource_marker("browse_file", &opts, r)));
                        }
                        Value::Text(text) if named => {
                            let body = text.flat();
                            let kind = "browse_text_file";
                            let tag = resource_tag(kind, &opts, &body);
                            return Ok(Some(Value::str(&format!("{UI_MARK}{kind}\0{tag:016x}:{opts}\0{body}"))));
                        }
                        Value::Text(_) if hidden => return Ok(Some(Value::Null)),
                        _ => {}
                    }
                }
                let body = match body {
                    Value::Resource(r) => self.read_resource_text(&r).unwrap_or_default(),
                    v => self.flat(&v).to_string(),
                };
                Value::str(&format!("{UI_MARK}browse\u{0}{opts}\u{0}{body}"))
            }
            "winset" => {
                // winset(player, control, params): validate client, mutate live per-client
                // skin tree, sync winexists control table, and forward to the client.
                let target = arg(&a, 0);
                let clients = self.resolve_win_clients(&target)?;
                let control = self.flat(&arg(&a, 1)).to_string();
                let is_list_params = matches!(arg(&a, 2), Value::List(_));
                let params = match arg(&a, 2) {
                    Value::List(list) => {
                        let list = list.borrow();
                        let encode = |v: &Value| url_encode(&self.flat(v)).replace('+', "%20");
                        list.items.iter().map(|key| match list.assoc.get(&key.key()) {
                            Some(value) => format!("{}={}", encode(key), encode(value)),
                            None => encode(key),
                        }).collect::<Vec<_>>().join("&")
                    }
                    value => self.flat(&value).to_string(),
                };
                for c in clients {
                    self.apply_client_winset(c, &control, &params, is_list_params);
                    self.send(c, serde_json::json!({ "t": "winset", "control": control, "params": params }));
                }
                Value::Null
            }
            _ => return Ok(None),
        }))
    }

    pub(crate) fn ext_stat(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        let s = |vm: &Vm, i: usize| vm.flat(&arg(a, i));
        Ok(Some(match name {
            // stat(Name, Value) and statpanel(Panel, Name, Value): lines of the
            // legacy info panels, filled while Stat() runs (see Vm::refresh_stat).
            "stat" | "statpanel" => {
                let (panel, rest) = if name == "statpanel" { (Some(s(self, 0).to_string()), &a[a.len().min(1)..]) } else { (None, a) };
                if let Some(client) = self.stat_client() {
                    // With no panels shown yet, the first one Stat() names is opened.
                    if (panel.is_some() || !rest.is_empty())
                        && self.stat_collect.as_ref().is_some_and(|(_, panels)| panels.is_empty())
                        && self.clients.get(&client).is_some_and(|c| c.stat_tabs.is_empty())
                    {
                        self.select_stat_panel(client, panel.as_deref().unwrap_or(""));
                    }
                }
                let shown = match (&panel, self.stat_client()) {
                    (Some(p), Some(client)) => Value::bool(self.is_open_stat_panel(client, p)),
                    _ => Value::bool(true),
                };
                if let Some(p) = panel {
                    if let Some((current, panels)) = self.stat_collect.as_mut() {
                        if !panels.iter().any(|(n, _)| *n == p) {
                            panels.push((p.clone(), Vec::new()));
                        }
                        *current = p;
                    }
                }
                if !rest.is_empty() && self.stat_collect.is_some() {
                    let label = rest.first().map(|v| self.flat(v).to_string()).unwrap_or_default();
                    let value = rest.get(1).cloned().unwrap_or(Value::Null);
                    let mut lines = Vec::new();
                    let item = |vm: &Vm, label: String, v: &Value| -> serde_json::Value {
                        match v.as_ref().filter(|id| vm.obj(*id).is_some()) {
                            Some(id) => {
                                let name = vm.obj(id).and_then(|o| o.vars.get_sym(sym::NAME)).map(|n| crate::text::strip_markers(&vm.flat(n))).unwrap_or_default();
                                serde_json::json!([label, name, id.0])
                            }
                            None => serde_json::json!([label, vm.flat(v).to_string()]),
                        }
                    };
                    match (&value, rest.len()) {
                        (Value::List(l), _) => {
                            for it in &self.list_items_vec(l) {
                                lines.push(item(self, label.clone(), it));
                            }
                        }
                        // stat(object): one line naming it.
                        (_, 1) => lines.push(item(self, String::new(), rest.first().unwrap())),
                        _ => lines.push(item(self, label, &value)),
                    }
                    if let Some((current, panels)) = self.stat_collect.as_mut() {
                        if !panels.iter().any(|(n, _)| n == current) {
                            panels.push((current.clone(), Vec::new()));
                        }
                        let current = current.clone();
                        panels.iter_mut().find(|(n, _)| *n == current).unwrap().1.extend(lines);
                    }
                }
                shown
            }
            _ => return Ok(None),
        }))
    }

    pub(crate) fn ext_transfer(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        let s = |vm: &Vm, i: usize| vm.flat(&arg(a, i));
        Ok(Some(match name {
            // ftp(file, name) offers a file for download, run(file) opens it,
            // both to the player it is sent to (`usr << ftp(file)`).
            "ftp" | "run" => {
                let file = match arg(a, 0) {
                    Value::Resource(r) => r.to_string(),
                    v => self.flat(&v).to_string(),
                };
                let save_as = match arg(a, 1) {
                    Value::Null => std::path::Path::new(&file).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                    v => self.flat(&v).to_string(),
                };
                let tag = resource_tag(name, &save_as, &file);
                Value::str(&format!("{UI_MARK}{name}\0{tag:016x}:{save_as}\0{file}"))
            }
            // link(url): opened by the player it is sent to (`usr << link(url)`).
            "link" => Value::str(&format!("{}link\u{0}\u{0}{}", UI_MARK, s(self, 0))),
            _ => return Ok(None),
        }))
    }

}

#[cfg(test)]
mod browser_resource_tests {
    use super::*;
    use crate::net::{Login, WsOut, WsPayload};
    use std::sync::mpsc::channel;

    fn cache_http(vm: &Vm, root: &std::path::Path) -> (std::net::SocketAddr, ureq::Agent) {
        use crate::net::{spawn_http, CacheFiles};
        use std::net::TcpListener;
        use std::time::Duration;

        let (events, _rx) = channel();
        let addr = (0..5).find_map(|_| {
            let addr = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
            let files = CacheFiles::World(vm.ext.rsc_cache.clone(), Default::default());
            spawn_http(addr, root.into(), root.into(), files, "{}".into(),
                Default::default(), events.clone(), Default::default(), false, None, None).ok().map(|_| addr)
        }).expect("could not bind a loopback HTTP listener");
        let http = ureq::AgentBuilder::new().timeout(Duration::from_secs(5)).build();
        (addr, http)
    }

    #[test]
    fn browse_publishes_text_and_files_with_byond_options() {
        let root = tempfile::tempdir().unwrap();
        let dme = root.path().join("test.dme");
        std::fs::write(&dme, "/world\n    maxx = 1\n    maxy = 1\n").unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let login = Login { key: "Manifest".into(), locale: "en".into(), token: "".into(), cid: "".into(), address: "127.0.0.1".into(), view_delta: false };
        let (tx, rx) = channel();
        let client = vm.connect(&login, WsOut::from_channel(tx));
        let target = Value::Ref(client);
        let scope = vm.clients[&client].cache_scope.clone();
        rx.try_iter().for_each(drop);

        let (addr, http) = cache_http(&vm, root.path());
        let manifest_url = format!("http://{addr}/cache/{scope}/manifest.json");
        let read_manifest = || http.get(&format!("{manifest_url}?__dmrun_cache_xhr=1")).call().unwrap();
        assert_eq!(read_manifest().status(), 204);
        assert!(matches!(http.get(&manifest_url).call(), Err(ureq::Error::Status(404, _))));
        assert!(matches!(http.get(&format!("http://{addr}/cache/unknown/manifest.json?__dmrun_cache_xhr=1")).call(),
            Err(ureq::Error::Status(404, _))));

        let manifest = r#"{"本地.png":"digest"}"#;
        let source = root.path().join("image.png");
        let image = b"\x89PNG\r\n\x1a\n";
        std::fs::write(&source, image).unwrap();
        let resource = Value::Resource(source.to_str().unwrap().into());
        for (body, options, alias, bytes) in [
            (Value::str(manifest), "file=manifest.json&display=0", "manifest.json", manifest.as_bytes()),
            (Value::str(manifest), "FILE=second.json, DISPLAY=FaLsE", "second.json", manifest.as_bytes()),
            (resource.clone(), "File=alias.png;display=false", "alias.png", image.as_slice()),
            (resource, "Display=0", "image.png", image.as_slice()),
        ] {
            let marker = vm.global_ui("browse", &[body, Value::str(options)]).unwrap().unwrap();
            assert!(!vm.ext.rsc_cache.lock().unwrap()[&scope].contains_key(alias));
            vm.output(&target, &marker);
            let file = vm.ext.rsc_cache.lock().unwrap()[&scope][alias].clone();
            assert_eq!(&*file.read_limited(bytes.len()).unwrap(), bytes);
        }
        assert!(rx.try_recv().is_err());
        let response = read_manifest();
        assert_eq!(response.status(), 200);
        assert_eq!(response.into_string().unwrap(), manifest);

        let html = "<b>Named page</b>";
        let marker = vm.global_ui("browse", &[Value::str(html), Value::str("FILE=page.htm, WINDOW=preview")]).unwrap().unwrap();
        vm.output(&target, &marker);
        assert_eq!(&*vm.ext.rsc_cache.lock().unwrap()[&scope]["page.htm"].read_limited(html.len()).unwrap(), html.as_bytes());
        let message: serde_json::Value = serde_json::from_str(&rx.try_recv().unwrap()).unwrap();
        assert_eq!(message, serde_json::json!({"t": "browse", "options": "file=page.htm;window=preview", "html": html}));
    }

    #[test]
    fn browse_display_zero_publishes_icon_datum_wallpaper() {
        let root = tempfile::tempdir().unwrap();
        let wallpaper = root.path().join("wallpaper.png");
        // Valid 1x1 RGBA PNG bytes so `/icon` creation and resource rendering succeed.
        let wallpaper_bytes: &[u8] = &[
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A,
            0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
            0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
            0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
            0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41,
            0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
            0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00,
            0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
            0x42, 0x60, 0x82,
        ];
        std::fs::write(&wallpaper, wallpaper_bytes).unwrap();

        let dme = root.path().join("test.dme");
        std::fs::write(&dme, "/world\n    maxx = 1\n    maxy = 1\n").unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        let login = Login { key: "LobbyTester".into(), locale: "en".into(), token: "".into(), cid: "".into(), address: "127.0.0.1".into(), view_delta: false };
        let (tx, rx) = channel();
        let client = vm.connect(&login, WsOut::from_channel(tx));
        let target = Value::Ref(client);
        let scope = vm.clients[&client].cache_scope.clone();
        rx.try_iter().for_each(drop);

        // Simulate `SStitle`: `new /icon(fcopy_rsc(file_path))` passed to
        // `src << browse(icon_datum, "file=loading_screen.gif;display=0")`.
        let digest = crate::natives::hash("md5", wallpaper_bytes).unwrap();
        let copy = format!("data/dmrun-rsc/{digest}-wallpaper.png");
        let copy_path = root.path().join(&copy);
        std::fs::create_dir_all(copy_path.parent().unwrap()).unwrap();
        std::fs::write(&copy_path, wallpaper_bytes).unwrap();
        let icon_ty = vm.find_type("/icon").unwrap();
        let icon_id = vm.instantiate(icon_ty).unwrap();
        vm.icon_init(icon_id, &[Value::cached_resource(copy)]).unwrap();
        let icon_datum = Value::Ref(icon_id);

        let marker = vm
            .global_ui("browse", &[icon_datum, Value::str("file=loading_screen.gif;display=0")])
            .unwrap()
            .unwrap();
        vm.output(&target, &marker);

        // Must publish the real image bytes under `loading_screen.gif` and NOT send `"html": "/icon"`.
        assert!(rx.try_recv().is_err(), "display=0 icon browse must not emit a popup browse packet");
        let cached = vm.ext.rsc_cache.lock().unwrap()[&scope]["loading_screen.gif"].clone();
        assert_eq!(&*cached.read_limited(wallpaper_bytes.len() + 64).unwrap(), wallpaper_bytes);

        // Serving the PNG wallpaper under `loading_screen.gif` with `nosniff` must report `image/png`.
        let (addr, http) = cache_http(&vm, root.path());
        let resp = http.get(&format!("http://{addr}/cache/{scope}/loading_screen.gif")).call().unwrap();
        assert_eq!(resp.status(), 200);
        assert_eq!(resp.header("Content-Type"), Some("image/png"));
    }

    #[test]
    fn pending_image_and_font_requests_resolve_after_browse_rsc() {
        use std::io::{ErrorKind, Read, Write};
        use std::net::TcpStream;
        use std::time::Duration;

        let root = tempfile::tempdir().unwrap();
        let dme = root.path().join("test.dme");
        std::fs::write(&dme, "/world\n    maxx = 1\n    maxy = 1\n").unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let login = Login { key: "AssetReader".into(), locale: "en".into(), token: "".into(), cid: "".into(), address: "127.0.0.1".into(), view_delta: false };
        let (tx, rx) = channel();
        let client = vm.connect(&login, WsOut::from_channel(tx));
        let target = Value::Ref(client);
        let scope = vm.clients[&client].cache_scope.clone();
        let (addr, http) = cache_http(&vm, root.path());

        let html = r#"<style>@font-face{font-family:test;src:url(type.woff)}</style><img src=card.gif>"#;
        let page = vm.global_ui("browse", &[Value::str(html)]).unwrap().unwrap();
        vm.output(&target, &page);
        assert!(rx.try_iter().any(|msg| msg.contains("\"t\":\"browse\"")));

        let mut requests = Vec::new();
        for (dest, alias, bytes) in [("image", "card.gif", "GIF89a"), ("font", "type.woff", "wOFF")] {
            let mut stream = TcpStream::connect(addr).unwrap();
            write!(stream, "GET /cache/{scope}/{alias} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nSec-Fetch-Dest: {dest}\r\n\r\n").unwrap();
            stream.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
            let err = stream.read(&mut [0]).unwrap_err();
            assert!(matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut));
            requests.push((stream, alias, bytes));
        }
        assert_eq!(http.get(&format!("http://{addr}/status")).call().unwrap().status(), 200);
        for (_, alias, bytes) in &requests {
            std::fs::write(root.path().join(alias), bytes).unwrap();
            let marker = vm.ext_rsc("browse_rsc", &[Value::Resource((*alias).into())]).unwrap().unwrap();
            vm.output(&target, &marker);
        }
        for (mut stream, _, bytes) in requests {
            stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut response = String::new();
            stream.read_to_string(&mut response).unwrap();
            assert!(response.starts_with("HTTP/1.1 200 "), "{response}");
            assert!(response.ends_with(bytes), "{response}");
        }
    }

    #[test]
    fn splurt_spawn_menu_copy_serves_the_hashed_and_bare_urls() {
        let root = tempfile::tempdir().unwrap();
        let dme = root.path().join("test.dme");
        std::fs::write(&dme, "/world\n    maxx = 1\n    maxy = 1\n").unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let connect = |vm: &mut Vm, key: &str| {
            let login = Login { key: key.into(), locale: "en".into(), token: "".into(), cid: "".into(), address: "127.0.0.1".into(), view_delta: false };
            let (tx, _rx) = channel();
            let id = vm.connect(&login, WsOut::from_channel(tx));
            (id, vm.clients[&id].cache_scope.clone())
        };
        let (client, scope) = connect(&mut vm, "SpawnAdmin");
        let (_, other_scope) = connect(&mut vm, "SpawnPeer");

        // Reproduce the runtime fcopy_rsc snapshot and the simple transport's
        // hashed browse_rsc alias at the size observed in SPLURT-zh.
        let alias = "spawn_menu_atom_data.json";
        let mut data = br#"{"types":{"/obj/item":""#.to_vec();
        data.resize(4_543_825 - 3, b'x');
        data.extend_from_slice(b"\"}}");
        let digest = crate::natives::hash("md5", &data).unwrap();
        let copy = format!("data/dmrun-rsc/{digest}-{alias}");
        let mapped = format!("asset.{digest}.json");
        let source = root.path().join(&copy);
        std::fs::create_dir_all(source.parent().unwrap()).unwrap();
        std::fs::write(&source, &data).unwrap();
        let marker = vm.ext_rsc("browse_rsc", &[Value::cached_resource(copy), Value::str(&mapped)]).unwrap().unwrap();
        vm.output(&Value::Ref(client), &marker);
        std::fs::remove_file(source).unwrap();

        let (addr, http) = cache_http(&vm, root.path());
        for name in [mapped.as_str(), alias] {
            let response = http.get(&format!("http://{addr}/cache/{scope}/{name}")).call().unwrap();
            assert_eq!(response.status(), 200);
            assert_eq!(response.header("Content-Type"), Some("application/json"));
            let mut received = Vec::new();
            std::io::Read::read_to_end(&mut response.into_reader(), &mut received).unwrap();
            assert!(received == data, "cache response bytes differ for {name}");
            assert!(matches!(http.get(&format!("http://{addr}/cache/{other_scope}/{name}")).call(), Err(ureq::Error::Status(404, _))));
        }
    }

    #[test]
    fn browse_rsc_serves_font_by_alias_and_source_basename_in_its_session() {
        use std::io::Read;

        const BASENAME: &str = "FixedsysExcelsior3.01Regular.ttf";
        const HASHED: &str = "asset.9de66fe4842edf59e46e15c90e686087.ttf";
        let root = tempfile::tempdir().unwrap();
        let dme = root.path().join("test.dme");
        std::fs::write(&dme, format!("/var/global/fixture_font = 'fonts/{BASENAME}'\n")).unwrap();
        let font = b"\x00\x01\x00\x00font fixture\xff";
        let explicit = b"explicit alias fixture";
        std::fs::create_dir(root.path().join("fonts")).unwrap();
        std::fs::write(root.path().join("fonts").join(BASENAME), font).unwrap();
        std::fs::write(root.path().join("explicit.ttf"), explicit).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let [(owner, messages), (peer, peer_messages)] = ["FontOwner", "FontPeer"].map(|key| {
            let login = Login { key: key.into(), locale: "en".into(), token: "".into(), cid: "".into(), address: "127.0.0.1".into(), view_delta: false };
            let (tx, rx) = channel();
            (vm.connect(&login, WsOut::from_channel(tx)), rx)
        });
        messages.try_iter().for_each(drop);
        peer_messages.try_iter().for_each(drop);
        let [scope, peer_scope] = [owner, peer].map(|id| vm.clients[&id].cache_scope.clone());
        let publish = |vm: &mut Vm, source, alias| {
            let message = vm.ext_rsc("browse_rsc", &[source, Value::str(alias)]).unwrap().unwrap();
            vm.output(&Value::Ref(owner), &message);
        };
        let font_resource = Value::cached_resource(format!("fonts/{BASENAME}"));
        publish(&mut vm, font_resource.clone(), HASHED);
        let notice: serde_json::Value = serde_json::from_str(&messages.try_recv().unwrap()).unwrap();
        assert_eq!(notice, serde_json::json!({ "t": "font_resource", "file": HASHED, "name": BASENAME }));
        assert!(peer_messages.try_recv().is_err());


        let (addr, http) = cache_http(&vm, root.path());
        let request = |scope: &str, name: &str| http.get(&format!("http://{addr}/cache/{scope}/{name}")).call();
        let check = |name, expected: &[u8]| {
            let response = request(&scope, name).unwrap();
            assert_eq!(response.status(), 200);
            let mut received = Vec::new();
            response.into_reader().read_to_end(&mut received).unwrap();
            assert_eq!(received, expected);
            assert!(matches!(request(&peer_scope, name), Err(ureq::Error::Status(404, _))));
        };
        check(HASHED, font);
        check(BASENAME, font);

        publish(&mut vm, Value::Resource("explicit.ttf".into()), BASENAME);
        publish(&mut vm, font_resource, HASHED);
        check(BASENAME, explicit);
        check(HASHED, font);
    }

    #[test]
    fn deleting_a_cloned_window_removes_only_its_controls_for_that_client() {
        let root = tempfile::tempdir().unwrap();
        let dme = root.path().join("test.dme");
        std::fs::write(&dme, "/world\n    maxx = 1\n    maxy = 1\n").unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let mut receivers = Vec::new();
        let mut clients = Vec::new();
        for key in ["WindowOwner", "WindowPeer"] {
            let login = Login { key: key.into(), locale: "en".into(), token: "".into(), cid: "".into(), address: "127.0.0.1".into(), view_delta: false };
            let (tx, rx) = channel();
            let client = vm.connect(&login, WsOut::from_channel(tx));
            clients.push(Value::Ref(client));
            receivers.push(rx);
        }
        vm.ext.skin_controls.insert("template".into(), "MAIN".into());
        vm.ext.skin_controls.insert("template.input".into(), "INPUT".into());
        let mut frame = Frame::new(Value::Null, Value::Null);
        vm.ext_ui(&mut frame, "winclone", &[Value::list(clients.clone()), Value::str("template"), Value::str("copy")]).unwrap();
        let exists = |vm: &mut Vm, client: &Value, path: &str| {
            vm.ext_winexists("winexists", &[client.clone(), Value::str(path)]).unwrap().unwrap().truthy()
        };
        assert!(exists(&mut vm, &clients[0], "copy.input"));
        vm.global_ui("winset", &[clients[0].clone(), Value::str("copy"), Value::str("parent=none")]).unwrap();
        assert!(!exists(&mut vm, &clients[0], "copy"));
        assert!(!exists(&mut vm, &clients[0], "copy.input"));
        assert!(exists(&mut vm, &clients[0], "template.input"));
        assert!(exists(&mut vm, &clients[1], "copy.input"));
    }

    #[test]
    fn browse_rsc_uses_the_output_target_and_preserves_web_paths() {
        let root = tempfile::tempdir().unwrap();
        let dme = root.path().join("test.dme");
        std::fs::write(&dme, "/world\n    maxx = 1\n    maxy = 1\n").unwrap();
        let ctx: &'static dm::Context = Box::leak(Box::default());
        let pp = dm::preprocessor::Preprocessor::new(ctx, dme).unwrap();
        let mut parser = dm::parser::Parser::new(ctx, dm::indents::IndentProcessor::new(ctx, pp.collect::<Vec<_>>()));
        parser.enable_procs();
        let (fatal, tree) = parser.parse_object_tree_2();
        assert!(!fatal);
        let mut vm = Vm::new(ctx, Box::leak(Box::new(tree)), root.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let login = Login { key: "".into(), locale: "en".into(), token: "".into(), cid: "".into(), address: "127.0.0.1".into(), view_delta: false };
        let (tx, browser) = channel();
        let web = vm.connect(&login, WsOut::from_channel(tx));
        let (tx, first) = channel();
        let native = vm.connect(&login, WsOut::from_native_channel(tx));
        let (tx, other) = channel();
        vm.connect(&login, WsOut::from_native_channel(tx));

        let inside = root.path().join("x.js");
        std::fs::write(&inside, "hello").unwrap();
        let outside = tempfile::tempdir().unwrap();
        let file = outside.path().join("absolute.css");
        std::fs::write(&file, "body{}").unwrap();
        let marker = |vm: &mut Vm, path: &std::path::Path, alias: &str| {
            vm.ext_rsc("browse_rsc", &[Value::Resource(path.to_str().unwrap().into()), Value::str(alias)]).unwrap().unwrap()
        };
        let named = marker(&mut vm, &file, "style v1.css");
        let scope = vm.clients[&web].cache_scope.clone();
        {
            let cache = vm.ext.rsc_cache.lock().unwrap();
            assert_eq!(cache.len(), 1);
            assert!(cache[&scope].is_empty());
        }
        vm.output(&Value::Ref(web), &named);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(&*vm.ext.rsc_cache.lock().unwrap()[&scope]["style v1.css"].read_limited(32).unwrap(), b"body{}");
        let nested = marker(&mut vm, &inside, "browserassets/src/images/card.gif");
        vm.output(&Value::Ref(web), &nested);
        assert_eq!(&*vm.ext.rsc_cache.lock().unwrap()[&scope]["browserassets/src/images/card.gif"].read_limited(32).unwrap(), b"hello");
        assert_eq!(&*vm.ext.rsc_cache.lock().unwrap()[&scope]["card.gif"].read_limited(32).unwrap(), b"hello");
        std::fs::write(&file, "changed").unwrap();
        let good = marker(&mut vm, &inside, "script.js");
        let mob = vm.obj(native).unwrap().vars.get_sym(sym::MOB).unwrap().clone();
        vm.output(&Value::list(vec![mob]), &good);
        vm.output(&Value::Ref(native), &named);
        assert_eq!(first.try_iter().filter(|m| matches!(m, WsPayload::BrowserResource(_))).count(), 1);
        assert!(other.try_iter().all(|m| !matches!(m, WsPayload::BrowserResource(_))));
        assert!(!vm.ext.rsc_cache.lock().unwrap()[&scope].contains_key("script.js"));
        drop(browser);
    }

    fn sound_test_vm(root: &std::path::Path, dme_source: &str) -> (Vm, ObjId, std::sync::mpsc::Receiver<String>) {
        let dme = root.join("test.dme");
        std::fs::write(&dme, dme_source).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, root.into(), Default::default());
        vm.boot(&[]).unwrap();
        let login = Login {
            key: "SoundTester".into(),
            locale: "en".into(),
            token: String::new(),
            cid: String::new(),
            address: "127.0.0.1".into(),
            view_delta: false,
        };
        let (tx, rx) = channel();
        let client = vm.connect(&login, WsOut::from_channel(tx));
        rx.try_iter().for_each(drop);
        (vm, client, rx)
    }

    fn emit_sound_cue(vm: &mut Vm, client: ObjId, rx: &std::sync::mpsc::Receiver<String>, file_arg: Value) -> String {
        let snd = vm.native_sound(vec![(None, file_arg)]).unwrap();
        vm.output(&Value::Ref(client), &snd);
        let msg: serde_json::Value = serde_json::from_str(&rx.try_recv().unwrap()).unwrap();
        assert_eq!(msg["t"], "sound");
        msg["file"].as_str().unwrap().to_owned()
    }

    #[test]
    fn overwritten_runtime_sound_emits_distinct_content_addressed_snapshots_and_serves_over_http() {
        use std::io::Read;

        let root = tempfile::tempdir().unwrap();
        let (mut vm, client, rx) = sound_test_vm(root.path(), "/world\n    maxx = 1\n    maxy = 1\n");

        let tts_dir = root.path().join("tmp/tts");
        std::fs::create_dir_all(&tts_dir).unwrap();
        let invalid_path = tts_dir.join("invalid.ogg");

        let clip1 = b"OggS\x00first-tts-clip-bytes";
        let clip2 = b"OggS\x00second-overwritten-tts-clip-payload";
        let md5_1 = crate::natives::hash("md5", clip1).unwrap();
        let md5_2 = crate::natives::hash("md5", clip2).unwrap();
        assert_ne!(md5_1, md5_2);

        std::fs::write(&invalid_path, clip1).unwrap();
        let cue1 = emit_sound_cue(&mut vm, client, &rx, Value::str("tmp/tts/invalid.ogg"));
        assert_eq!(cue1, format!("data/dmrun-rsc/snd-{md5_1}-invalid.ogg"));
        assert_eq!(std::fs::read(root.path().join(&cue1)).unwrap(), clip1);

        // Replaying unchanged file reuses the exact same snapshot path.
        let cue1_repeat = emit_sound_cue(&mut vm, client, &rx, Value::str("tmp/tts/invalid.ogg"));
        assert_eq!(cue1_repeat, cue1);

        // Overwriting the same path on disk must produce a distinct snapshot path.
        std::fs::write(&invalid_path, clip2).unwrap();
        let cue2 = emit_sound_cue(&mut vm, client, &rx, Value::str("tmp/tts/invalid.ogg"));
        assert_eq!(cue2, format!("data/dmrun-rsc/snd-{md5_2}-invalid.ogg"));
        assert_ne!(cue1, cue2);
        assert_eq!(std::fs::read(root.path().join(&cue2)).unwrap(), clip2);

        // Rewriting the first bytes back deduplicates to the first snapshot path.
        std::fs::write(&invalid_path, clip1).unwrap();
        let cue1_again = emit_sound_cue(&mut vm, client, &rx, Value::str("tmp/tts/invalid.ogg"));
        assert_eq!(cue1_again, cue1);
        assert_eq!(
            std::fs::read_dir(root.path().join("data/dmrun-rsc")).unwrap().count(),
            2
        );

        // Verify /rsc/ serves both immutable snapshots with audio/ogg and immutable Cache-Control.
        let (addr, http) = cache_http(&vm, root.path());
        for (rel, expected) in [(&cue1, clip1.as_slice()), (&cue2, clip2.as_slice())] {
            let resp = http.get(&format!("http://{addr}/rsc/{rel}")).call().unwrap();
            assert_eq!(resp.status(), 200);
            assert_eq!(resp.header("Content-Type"), Some("audio/ogg"));
            assert_eq!(resp.header("Cache-Control"), Some("public, max-age=31536000, immutable"));
            let mut body = Vec::new();
            resp.into_reader().read_to_end(&mut body).unwrap();
            assert_eq!(body, expected);
        }
    }

    #[test]
    fn a_bare_sound_file_plays_instead_of_printing_its_name() {
        let root = tempfile::tempdir().unwrap();
        for name in ["siren.ogg", "note.txt"] {
            std::fs::write(root.path().join(name), b"OggS\x00siren").unwrap();
        }
        let (mut vm, client, rx) = sound_test_vm(root.path(), "/world\n    maxx = 1\n    maxy = 1\n");
        let mut sent = |target: &Value, file: &str| -> serde_json::Value {
            vm.output(target, &Value::cached_resource(file));
            serde_json::from_str(&rx.try_recv().unwrap()).unwrap()
        };
        for target in [Value::Ref(client), Value::list(vec![Value::Ref(client)])] {
            let cue = sent(&target, "siren.ogg");
            assert_eq!((&cue["t"], &cue["file"], &cue["volume"]), (&"sound".into(), &"siren.ogg".into(), &100.0.into()));
        }
        assert_eq!(sent(&Value::Ref(client), "note.txt")["t"], "msg");
    }

    #[test]
    fn filesystem_sound_file_overwritten_on_disk_produces_distinct_snapshots() {
        let root = tempfile::tempdir().unwrap();
        let preview_dir = root.path().join("custom");
        std::fs::create_dir_all(&preview_dir).unwrap();
        let preview_path = preview_dir.join("preview.ogg");

        let clip_a = b"OggS\x00preview-alpha";
        let clip_b = b"OggS\x00preview-beta-longer-clip";
        std::fs::write(&preview_path, clip_a).unwrap();

        let (mut vm, client, rx) = sound_test_vm(root.path(), "/world\n    maxx = 1\n    maxy = 1\n");

        // Even though preview.ogg existed before boot, `file("...")` (`ResourceFile::Filesystem`)
        // denotes mutable filesystem bytes and is snapshotted by content.
        let first = emit_sound_cue(
            &mut vm,
            client,
            &rx,
            Value::Resource(ResourceFile::Filesystem("custom/preview.ogg".into())),
        );
        let md5_a = crate::natives::hash("md5", clip_a).unwrap();
        assert_eq!(first, format!("data/dmrun-rsc/snd-{md5_a}-preview.ogg"));
        assert_eq!(std::fs::read(root.path().join(&first)).unwrap(), clip_a);

        std::fs::write(&preview_path, clip_b).unwrap();
        let second = emit_sound_cue(
            &mut vm,
            client,
            &rx,
            Value::Resource(ResourceFile::Filesystem("custom/preview.ogg".into())),
        );
        let md5_b = crate::natives::hash("md5", clip_b).unwrap();
        assert_eq!(second, format!("data/dmrun-rsc/snd-{md5_b}-preview.ogg"));
        assert_ne!(first, second);
        assert_eq!(std::fs::read(root.path().join(&second)).unwrap(), clip_b);
    }

    #[test]
    fn static_preexisting_and_compiled_sounds_pass_through_without_copying() {
        let root = tempfile::tempdir().unwrap();
        let sound_dir = root.path().join("sound");
        std::fs::create_dir_all(&sound_dir).unwrap();
        std::fs::write(sound_dir.join("click.ogg"), b"OggS\x00static-click").unwrap();
        std::fs::write(sound_dir.join("plain.ogg"), b"OggS\x00static-plain").unwrap();

        let (mut vm, client, rx) = sound_test_vm(
            root.path(),
            "/world\n    maxx = 1\n    maxy = 1\n/var/global/click_snd = 'sound/click.ogg'\n",
        );

        // Compiled resource literal and pre-existing static string both pass through untouched.
        let compiled_cue = emit_sound_cue(
            &mut vm,
            client,
            &rx,
            Value::cached_resource("sound/click.ogg"),
        );
        assert_eq!(compiled_cue, "sound/click.ogg");
        let compiled_repeat = emit_sound_cue(
            &mut vm,
            client,
            &rx,
            Value::cached_resource("sound/click.ogg"),
        );
        assert_eq!(compiled_repeat, "sound/click.ogg");

        let plain_cue = emit_sound_cue(&mut vm, client, &rx, Value::str("sound/plain.ogg"));
        assert_eq!(plain_cue, "sound/plain.ogg");
        assert!(
            !root.path().join("data/dmrun-rsc").exists(),
            "static unchanged sounds must not copy into data/dmrun-rsc/"
        );

        // Empty path, already-snapshotted path, non-media, and traversal pass through untouched.
        assert_eq!(emit_sound_cue(&mut vm, client, &rx, Value::str("")), "");
        let pre_snap = "data/dmrun-rsc/snd-0123456789abcdef0123456789abcdef-click.ogg";
        assert_eq!(emit_sound_cue(&mut vm, client, &rx, Value::str(pre_snap)), pre_snap);
        std::fs::create_dir_all(root.path().join("config")).unwrap();
        std::fs::write(root.path().join("config/admins.txt"), b"secret").unwrap();
        assert_eq!(
            emit_sound_cue(&mut vm, client, &rx, Value::str("config/admins.txt")),
            "config/admins.txt"
        );
        assert!(
            !root.path().join("data/dmrun-rsc").exists(),
            "passthrough / non-media sounds must not create data/dmrun-rsc/"
        );
    }

    #[test]
    fn already_hashed_runtime_tts_skips_copy_until_overwritten() {
        let root = tempfile::tempdir().unwrap();
        let (mut vm, client, rx) = sound_test_vm(root.path(), "/world\n    maxx = 1\n    maxy = 1\n");

        let tts_dir = root.path().join("tmp/tts");
        std::fs::create_dir_all(&tts_dir).unwrap();
        let hashed_rel = "tmp/tts/39402a4cd6fba4ea5e43747b4921636c64c22507.12494.ogg";
        let hashed_path = root.path().join(hashed_rel);

        let initial = b"OggS\x00unique-chat-tts-line";
        std::fs::write(&hashed_path, initial).unwrap();

        // Both string and file(...) pass through without copying when not overwritten.
        assert_eq!(emit_sound_cue(&mut vm, client, &rx, Value::str(hashed_rel)), hashed_rel);
        assert_eq!(
            emit_sound_cue(
                &mut vm,
                client,
                &rx,
                Value::Resource(ResourceFile::Filesystem(hashed_rel.into())),
            ),
            hashed_rel
        );
        assert!(
            !root.path().join("data/dmrun-rsc").exists(),
            "already-hashed unique TTS files must not create duplicate copies"
        );

        // If the same hashed path IS later overwritten on disk, snapshot it.
        let replaced = b"OggS\x00replaced-audio-at-same-hashed-path";
        std::fs::write(&hashed_path, replaced).unwrap();
        let md5_replaced = crate::natives::hash("md5", replaced).unwrap();
        let after = emit_sound_cue(&mut vm, client, &rx, Value::str(hashed_rel));
        assert_eq!(
            after,
            format!("data/dmrun-rsc/snd-{md5_replaced}-39402a4cd6fba4ea5e43747b4921636c64c22507.12494.ogg")
        );
        assert_eq!(std::fs::read(root.path().join(&after)).unwrap(), replaced);
    }

    #[test]
    fn direct_ui_and_msg_json_match_serde_json() {
        let samples = [
            ("tgui_panel.browser:update", r#"{"type":"chat/message","text":"你好 \"world\"\n\t\r\\end\u0001"}"#),
            ("win1", "plain ascii 123"),
            ("", "line\x08\x0c\x1f"),
        ];
        for (a, b) in samples {
            assert_eq!(
                encode_ui_event_json("output", a, b),
                serde_json::json!({"t": "output", "control": a, "text": b}).to_string()
            );
            assert_eq!(
                encode_ui_event_json("browse", a, b),
                serde_json::json!({"t": "browse", "options": a, "html": b}).to_string()
            );
            assert_eq!(
                encode_ui_event_json("link", a, b),
                serde_json::json!({"t": "link", "url": b}).to_string()
            );
            assert_eq!(
                encode_msg_event_json(b),
                serde_json::json!({"t": "msg", "text": b}).to_string()
            );
        }
    }
}
