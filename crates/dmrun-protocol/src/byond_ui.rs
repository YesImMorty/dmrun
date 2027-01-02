use std::borrow::Cow;

use serde_json::{json, Value};

/// DreamDaemon 516.1689 requests a new world session on the existing connection.
pub const WORLD_REBOOT: u16 = 0x001e;

/// Lightweight local storage iframe served at `/dmrun-storage-iframe` so modern
/// TGUI (`Byond.storageCdn`) connects instantaneously without hitting external
/// CDNs, waiting 5 seconds, or displaying the red "Chat storage problem" box.
/// All storage operations bridge straight to the parent frame's `window.hubStorage`.
pub const TGUI_STORAGE_IFRAME_HTML: &str = r#"<!doctype html>
<html>
<head><meta charset="utf-8"><title>DMRun Storage</title></head>
<body><script>
(function () {
  var seq = 0;
  var pending = Object.create(null);
  window.addEventListener('message', function (ev) {
    var d = ev.data;
    if (!d || typeof d !== 'object') return;
    if (d.__dmrunStorageReply) {
      if (ev.source !== window.parent) return;
      var cb = pending[d.id];
      if (cb) {
        delete pending[d.id];
        cb(d.value);
      }
      return;
    }
    if (ev.source !== window.parent) return;
    // Outbound __dmrunStorageReq payloads deliberately avoid a `key` property:
    // TGUI's IFrameIndexedDbBackend.get(k) listens on window for any message
    // from this iframe whose `data.key === k` and resolves with `data.value`.
    if (d.type === 'get' && typeof d.key === 'string') {
      if (d.key === 'byondstorage-migrated') {
        window.parent.postMessage({ key: d.key, value: true }, '*');
        return;
      }
      var reqKey = d.key;
      var id = ++seq;
      pending[id] = function (val) {
        window.parent.postMessage({ key: reqKey, value: val }, '*');
      };
      window.parent.postMessage({ __dmrunStorageReq: true, id: id, op: 'get', storageKey: reqKey }, '*');
    } else if (d.type === 'set' && typeof d.key === 'string') {
      window.parent.postMessage({ __dmrunStorageReq: true, op: 'set', storageKey: d.key, storageValue: d.value }, '*');
    } else if (d.type === 'remove' && typeof d.key === 'string') {
      window.parent.postMessage({ __dmrunStorageReq: true, op: 'remove', storageKey: d.key }, '*');
    } else if (d.type === 'clear') {
      window.parent.postMessage({ __dmrunStorageReq: true, op: 'clear' }, '*');
    }
  });
  window.parent.postMessage('ready', '*');
})();
</script></body>
</html>"#;
pub const RESOURCE_ANNOUNCE: u16 = 14;
pub const MSG: u16 = 39;
pub const RESOURCE_UPLOAD: u16 = 40;
pub const RESOURCE_UPLOAD_ID: u16 = 41;
pub const SEND_PAGE: u16 = 95;
pub const INPUT: u16 = 98;
pub const LINK: u16 = 121;
pub const BROWSE: u16 = 132;
pub const ALERT: u16 = 146;
pub const OUTPUT: u16 = 167;
pub const WINSET: u16 = 168;
pub const WINGET: u16 = 169;
pub const WINCLONE: u16 = 177;
pub const WINSHOW: u16 = 178; // 0x00b2: [control: cstring][show: u8]
pub const MEASURE_TEXT: u16 = 252;

const CANCELLED: [u8; 5] = [0, 0xff, 0xff, 0, 0];

/// Decode text coming from Windows DreamSeeker 516: fast-path valid UTF-8, and
/// fall back to Windows-1252 single-byte decoding instead of lossy U+FFFD replacement.
pub fn decode_byond_text(bytes: &[u8]) -> Cow<'_, str> {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return Cow::Borrowed(s);
    }
    const CP1252_80_9F: [char; 32] = [
        '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
        '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008D}', '\u{017D}', '\u{008F}',
        '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
        '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{009D}', '\u{017E}', '\u{0178}',
    ];
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        let ch = if b < 0x80 || b >= 0xa0 {
            b as char
        } else {
            CP1252_80_9F[(b - 0x80) as usize]
        };
        out.push(ch);
    }
    Cow::Owned(out)
}

fn string(bytes: &mut &[u8]) -> Option<String> {
    let end = bytes.iter().position(|&byte| byte == 0)?;
    let text = decode_byond_text(&bytes[..end]).into_owned();
    *bytes = &bytes[end + 1..];
    Some(text)
}

fn put(body: &mut Vec<u8>, text: &str) {
    body.reserve(text.len() + 1);
    if text.as_bytes().contains(&0) {
        body.extend(text.bytes().filter(|&byte| byte != 0));
    } else {
        body.extend_from_slice(text.as_bytes());
    }
    body.push(0);
}

fn put_line(body: &mut Vec<u8>, text: &str) {
    body.reserve(text.len() + 2);
    if text.as_bytes().contains(&0) {
        body.extend(text.bytes().filter(|&byte| byte != 0));
    } else {
        body.extend_from_slice(text.as_bytes());
    }
    body.push(b'\n');
    body.push(0);
}

/// Encode a `MSG` (`39`) body directly without an intermediate JSON value.
pub fn encode_msg_body(text: &str) -> Vec<u8> {
    let mut body = Vec::with_capacity(text.len() + 2);
    put_line(&mut body, text);
    body
}

/// Encode an `OUTPUT` (`167`) body directly without an intermediate JSON value.
pub fn encode_output_body(text: &str, control: &str) -> Vec<u8> {
    let mut body = Vec::with_capacity(text.len() + control.len() + 3);
    put_line(&mut body, text);
    put(&mut body, control);
    body
}

/// Encode a `LINK` (`121`) body directly without an intermediate JSON value.
pub fn encode_link_body(url: &str) -> Vec<u8> {
    let mut body = Vec::with_capacity(url.len() + 1);
    put(&mut body, url);
    body
}

/// Encode a `BROWSE` (`132`) body directly without an intermediate JSON value.
pub fn encode_browse_body(html: &str, options: &str) -> Vec<u8> {
    let mut body = Vec::with_capacity(html.len() + options.len() + 3);
    put(&mut body, html);
    put(&mut body, options);
    body.push(html.is_empty() as u8);
    body
}

fn word(bytes: &mut &[u8]) -> Option<u32> {
    let (head, rest) = bytes.split_at_checked(4)?;
    *bytes = rest;
    Some(u32::from_le_bytes(head.try_into().ok()?))
}

pub fn decode_measure_text(mut bytes: &[u8]) -> Option<(u32, Value)> {
    if bytes.len() > 65_536 { return None; }
    let text = string(&mut bytes)?;
    let style = string(&mut bytes)?;
    let [w0, w1, i0, i1, i2, i3] = bytes else { return None; };
    let width = u16::from_le_bytes([*w0, *w1]);
    let id = u32::from_le_bytes([*i0, *i1, *i2, *i3]);
    Some((id, json!({"t": "measure", "id": id, "text": text, "style": style, "width": width})))
}

pub fn encode_measure_text_reply(id: u32, size: &str) -> Option<[u8; 8]> {
    let (width, height) = size.split_once('x')?;
    let mut body = [0; 8];
    body[..2].copy_from_slice(&width.parse::<u16>().ok()?.to_le_bytes());
    body[2..4].copy_from_slice(&height.parse::<u16>().ok()?.to_le_bytes());
    body[4..].copy_from_slice(&id.to_le_bytes());
    Some(body)
}

#[derive(Debug, PartialEq)]
pub enum Prompt {
    Text,
    Number,
    Message,
    Buttons(Vec<String>),
    List(Vec<String>),
}

impl Prompt {
    pub fn reply(&self, id: u32, value: &str) -> Option<(u16, Vec<u8>)> {
        let mut body = Vec::new();
        if value.len() > 16384 || value.contains('\0') {
            return None;
        }
        let kind = match self {
            Self::List(choices) => {
                if !choices.iter().any(|choice| choice == value) {
                    return None;
                }
                put(&mut body, &format!("{value} "));
                body.extend(id.to_le_bytes());
                body.extend([0; 4]);
                99
            }
            Self::Buttons(buttons) => {
                if !buttons.iter().any(|button| button == value) {
                    return None;
                }
                body.extend(id.to_le_bytes());
                put(&mut body, value);
                ALERT
            }
            input => {
                if input == &Self::Number {
                    let number: f32 = value.trim().parse().ok()?;
                    if !number.is_finite() {
                        return None;
                    }
                    body.push(1);
                    body.extend(number.to_le_bytes());
                } else {
                    body.push(2);
                    put(&mut body, value);
                }
                body.extend(id.to_le_bytes());
                INPUT
            }
        };
        Some((kind, body))
    }
}

pub fn decode_prompt(kind: u16, mut bytes: &[u8]) -> Option<(u32, Prompt, Value)> {
    let (id, prompt, message) = match kind {
        ALERT => {
            let id = word(&mut bytes)?;
            let message = string(&mut bytes)?;
            let title = string(&mut bytes)?;
            let (size, rest) = bytes.split_at_checked(2)?;
            let count = u16::from_le_bytes(size.try_into().ok()?);
            if !(1..=3).contains(&count) {
                return None;
            }
            bytes = rest;
            let buttons = (0..count)
                .map(|_| string(&mut bytes))
                .collect::<Option<Vec<_>>>()?;
            let msg = json!({"t":"prompt", "kind":"alert", "id":id, "title":title, "message":message, "choices":buttons});
            (id, Prompt::Buttons(buttons), msg)
        }
        INPUT => {
            let title = string(&mut bytes)?;
            let default = string(&mut bytes)?;
            let message = string(&mut bytes)?;
            let mask = word(&mut bytes)?;
            let (prompt, name) = match mask & !0x80 {
                0x40000000 => (Prompt::List(Vec::new()), "list"),
                0 if bytes.len() == 6 && bytes.starts_with(&[0, 64]) => {
                    bytes = &bytes[2..];
                    (Prompt::List(Vec::new()), "list")
                }
                4 => (Prompt::Text, "text"),
                8 => (Prompt::Number, "num"),
                2048 => (Prompt::Message, "message"),
                _ => return None,
            };
            if bytes.len() == 6 {
                bytes = bytes.strip_prefix(&[0, 0])?;
            }
            let id = word(&mut bytes)?;
            (
                id,
                prompt,
                json!({"t":"prompt", "kind":name, "id":id, "title":title, "message":message, "default":default, "choices":[]}),
            )
        }
        _ => return None,
    };
    bytes.is_empty().then_some((id, prompt, message))
}

pub fn list_choices(mut bytes: &[u8]) -> Option<Vec<String>> {
    let (count, rest) = bytes.split_at_checked(2)?;
    let count = u16::from_le_bytes(count.try_into().ok()?) as usize;
    if count > rest.len() {
        return None;
    }
    bytes = rest;
    let choices = (0..count)
        .map(|_| string(&mut bytes))
        .collect::<Option<Vec<_>>>()?;
    bytes.is_empty().then_some(choices)
}

pub fn list_query(id: u32) -> Vec<u8> {
    let mut body = vec![0];
    body.extend(id.to_le_bytes());
    body.extend([0; 4]);
    body
}

pub fn decode_display(kind: u16, mut bytes: &[u8]) -> Option<Value> {
    if kind == WORLD_REBOOT {
        return bytes.is_empty().then(|| json!({"t":"reboot"}));
    }
    if kind == SEND_PAGE {
        let id = word(&mut bytes)?;
        let msg = string(&mut bytes)?;
        let (count_bytes, rest) = bytes.split_at_checked(2)?;
        let count = u16::from_le_bytes(count_bytes.try_into().ok()?) as usize;
        bytes = rest;
        let mut recipients = Vec::with_capacity(count.min(64));
        for _ in 0..count {
            recipients.push(string(&mut bytes)?);
        }
        let options = string(&mut bytes)?;
        return bytes.is_empty().then(|| {
            json!({"t": "send_page", "id": id, "msg": msg, "recipients": recipients, "options": options})
        });
    }
    let first = string(&mut bytes)?;
    let text = first.strip_suffix('\n').unwrap_or(&first);
    let msg = match kind {
        MSG => json!({"t":"msg", "text":text}),
        LINK => json!({"t":"link", "url":first}),
        OUTPUT => json!({"t":"output", "control":string(&mut bytes)?, "text":text}),
        WINSET => json!({"t":"winset", "control":first, "params":string(&mut bytes)?}),
        WINCLONE => json!({"t":"winclone", "src":first, "id":string(&mut bytes)?}),
        WINSHOW => {
            let [show] = bytes else { return None };
            let visible = if *show != 0 { "true" } else { "false" };
            return Some(json!({"t":"winset", "control":first, "params":format!("is-visible={visible}")}));
        }
        BROWSE => {
            let options = string(&mut bytes)?;
            let html = match bytes {
                [] | [0] => first,
                [1] => String::new(),
                _ => return None,
            };
            return Some(json!({"t":"browse", "options":options, "html":html}));
        }
        _ => return None,
    };
    bytes.is_empty().then_some(msg)
}

pub fn encode_display(msg: &Value) -> Option<(u16, Vec<u8>)> {
    let text = |name: &str| msg[name].as_str().unwrap_or("");
    let id = || u32::try_from(msg["id"].as_u64()?).ok();
    let mut body = Vec::new();
    let kind = match msg["t"].as_str()? {
        "reboot" => WORLD_REBOOT,
        name @ ("msg" | "output" | "denied") => {
            let line = if name == "denied" && text("reason") == "world_ban" {
                msg["message"].as_str().filter(|s| !s.is_empty()).unwrap_or("The game server denied this connection.")
            } else {
                text(if name == "denied" { "reason" } else { "text" })
            };
            put_line(&mut body, line);
            if name == "output" {
                put(&mut body, text("control"));
                OUTPUT
            } else {
                MSG
            }
        }
        "link" => {
            put(&mut body, text("url"));
            LINK
        }
        "send_page" => {
            let recipients = msg["recipients"].as_array()?;
            let count = u16::try_from(recipients.len()).ok()?;
            let req_id = msg["id"].as_u64().and_then(|v| u32::try_from(v).ok()).unwrap_or(0);
            body.extend(req_id.to_le_bytes());
            put(&mut body, text("msg"));
            body.extend(count.to_le_bytes());
            for recipient in recipients {
                put(&mut body, recipient.as_str()?);
            }
            put(&mut body, text("options"));
            SEND_PAGE
        }
        "winset" => {
            put(&mut body, text("control"));
            put(&mut body, text("params"));
            WINSET
        }
        "winclone" => {
            put(&mut body, text("src"));
            put(&mut body, text("id"));
            WINCLONE
        }
        "browse" => {
            put(&mut body, text("html"));
            put(&mut body, text("options"));
            body.push(text("html").is_empty() as u8);
            BROWSE
        }
        "winget" => {
            for field in ["controls", "props"] {
                let fields = msg[field]
                    .as_array()?
                    .iter()
                    .map(Value::as_str)
                    .collect::<Option<Vec<_>>>()?;
                put(&mut body, &fields.join(";"));
            }
            body.extend(id()?.to_le_bytes());
            WINGET
        }
        "measure" => {
            put(&mut body, text("text"));
            put(&mut body, text("style"));
            body.extend((msg["width"].as_f64().unwrap_or(0.0) as u16).to_le_bytes());
            body.extend(id()?.to_le_bytes());
            MEASURE_TEXT
        }
        "prompt" if text("kind") == "alert" => {
            let buttons = msg["choices"].as_array()?;
            if !(1..=3).contains(&buttons.len()) {
                return None;
            }
            body.extend(id()?.to_le_bytes());
            put(&mut body, text("message"));
            put(&mut body, text("title"));
            body.extend((buttons.len() as u16).to_le_bytes());
            for button in buttons {
                put(&mut body, button.as_str()?);
            }
            ALERT
        }
        "prompt" => {
            let (mask, tail): (u32, u16) = match text("kind") {
                "text" => (0x0000_0004, 0),
                "num" => (0x0000_0008, 0),
                "file" => (0x0000_0010, 0),
                "icon" => (0x0000_0200, 0),
                "sound" => (0x0000_0400, 0),
                "message" => (0x0000_0800, 0),
                "color" => (0x0002_0000, 0),
                "list" => (0, 0x4000),
                _ => return None,
            };
            let mask = if msg["cancelable"] == true { mask | 0x80 } else { mask };
            for field in ["title", "default", "message"] {
                put(&mut body, text(field));
            }
            body.extend(mask.to_le_bytes());
            body.extend(tail.to_le_bytes());
            body.extend(id()?.to_le_bytes());
            INPUT
        }
        _ => return None,
    };
    Some((kind, body))
}

pub fn decode_reply(kind: u16, mut bytes: &[u8]) -> Option<Value> {
    let (id, value) = match kind {
        ALERT => (word(&mut bytes)?, string(&mut bytes)?),
        INPUT => {
            let (&tag, rest) = bytes.split_first()?;
            bytes = rest;
            let value = match tag {
                1 => {
                    let number = f32::from_bits(word(&mut bytes)?);
                    if !number.is_finite() {
                        return None;
                    }
                    number.to_string()
                }
                2 => string(&mut bytes)?,
                0 => {
                    if let Some(mut rest) = bytes.strip_prefix(&CANCELLED) {
                        let id = word(&mut rest)?;
                        return rest
                            .is_empty()
                            .then(|| json!({"t":"prompt_reply", "id":id, "value":null}));
                    }
                    // Uploaded file/icon/sound reference: [0x05][resource_id u32 LE][prompt_id u32 LE].
                    // resource_id == 0xffff indicates a denied/null upload (stock 516.1689).
                    if let Some(mut rest) = bytes.strip_prefix(&[5]) {
                        let resource_id = word(&mut rest)?;
                        let id = word(&mut rest)?;
                        return rest.is_empty().then(|| {
                            if resource_id == 0xffff {
                                json!({"t":"prompt_reply", "id":id, "value":null, "denied":true})
                            } else {
                                json!({"t":"prompt_reply", "id":id, "native_resource_id":resource_id})
                            }
                        });
                    }
                    return None;
                }
                _ => return None,
            };
            (word(&mut bytes)?, value)
        }
        WINGET => {
            let value = string(&mut bytes)?;
            let id = word(&mut bytes)?;
            return bytes
                .is_empty()
                .then(|| json!({"t":"winget_reply", "id":id, "values":{"native_result":value}}));
        }
        MEASURE_TEXT => {
            let size = word(&mut bytes)?;
            let id = word(&mut bytes)?;
            let size = format!("{}x{}", size & 0xffff, size >> 16);
            return bytes
                .is_empty()
                .then(|| json!({"t":"winget_reply", "id":id, "values":{"size":size}}));
        }
        _ => return None,
    };
    bytes
        .is_empty()
        .then(|| json!({"t":"prompt_reply", "id":id, "value":value}))
}

/// DreamSeeker writes the spaces of a name as dashes. True when `asked` is the whole name, false when it is the start.
pub fn name_like(name: &str, asked: &str) -> Option<bool> {
    let plain = |c: char| if c == '-' { ' ' } else { c };
    let mut rest = name.chars().flat_map(char::to_lowercase).map(plain);
    let same = asked.chars().flat_map(char::to_lowercase).map(plain).all(|c| rest.next() == Some(c));
    same.then(|| rest.next().is_none())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_carry_the_list_tail_and_cancel_answers_null() {
        let ask = |kind: &str, cancelable: bool| {
            let msg = json!({"t":"prompt", "id":7, "kind":kind, "title":"", "message":"", "default":"", "cancelable":cancelable, "choices":["a"]});
            let body = encode_display(&msg).unwrap().1;
            body[body.len() - 10..].to_vec()
        };
        assert_eq!(ask("text", false), [4, 0, 0, 0, 0, 0, 7, 0, 0, 0]);
        assert_eq!(ask("num", true), [0x88, 0, 0, 0, 0, 0, 7, 0, 0, 0]);
        assert_eq!(ask("list", false), [0, 0, 0, 0, 0, 0x40, 7, 0, 0, 0]);
        assert_eq!(ask("list", true), [0x80, 0, 0, 0, 0, 0x40, 7, 0, 0, 0]);
        assert_eq!(ask("file", false), [0x10, 0, 0, 0, 0, 0, 7, 0, 0, 0]);
        assert_eq!(ask("file", true), [0x90, 0, 0, 0, 0, 0, 7, 0, 0, 0]);
        assert_eq!(ask("icon", true), [0x80, 0x02, 0, 0, 0, 0, 7, 0, 0, 0]);
        assert_eq!(ask("sound", true), [0x80, 0x04, 0, 0, 0, 0, 7, 0, 0, 0]);
        assert_eq!(ask("color", true), [0x80, 0, 0x02, 0, 0, 0, 7, 0, 0, 0]);
        assert_eq!(decode_reply(98, &[0, 0, 0, 0xff, 0xff, 0, 0, 7, 0, 0, 0]), None);
        assert_eq!(decode_reply(98, &[0, 0, 0xff, 0xff, 0, 0, 7, 0, 0, 0]), Some(json!({"t":"prompt_reply", "id":7, "value":null})));
        assert_eq!(decode_reply(98, &[0, 5, 1, 0, 0, 0, 7, 0, 0, 0]), Some(json!({"t":"prompt_reply", "id":7, "native_resource_id":1})));
        assert_eq!(decode_reply(98, &[0, 5, 0xff, 0xff, 0, 0, 7, 0, 0, 0]), Some(json!({"t":"prompt_reply", "id":7, "value":null, "denied":true})));
        assert_eq!(decode_reply(98, b"\x02#112233\x00\x07\x00\x00\x00"), Some(json!({"t":"prompt_reply", "id":7, "value":"#112233"})));
    }

    #[test]
    fn stock_measure_text_request_and_reply() {
        let request = b"Bridge fixture\0\0\x70\0\x09\0\0\0";
        let (id, message) = decode_measure_text(request).unwrap();
        assert_eq!(message, json!({"t":"measure", "id":9, "text":"Bridge fixture", "style":"", "width":112}));
        assert_eq!(encode_measure_text_reply(id, "112x20"), Some(*b"\x70\0\x14\0\x09\0\0\0"));
        assert!(decode_measure_text(&request[..request.len() - 1]).is_none());
        assert!(encode_measure_text_reply(id, "112x65536").is_none());
    }

    #[test]
    fn stock_world_reboot_has_an_empty_body() {
        let reboot = json!({"t":"reboot"});
        assert_eq!(encode_display(&reboot), Some((0x001e, vec![])));
        assert_eq!(decode_display(0x001e, &[]), Some(reboot));
        assert_eq!(decode_display(0x001e, &[0]), None);
    }

    #[test]
    fn stock_list_prompt_lookup_and_pick() {
        let (id, dialog, msg) = decode_prompt(
            INPUT,
            b"Select\0Two\0Pick something\0\0\0\0\0\0\x40\x01\0\0\0",
        )
        .unwrap();
        assert_eq!(id, 1);
        assert!(matches!(dialog, Prompt::List(_)));
        assert_eq!(msg["default"], "Two");
        let choices = list_choices(b"\x03\0One\0Two\0Three\0").unwrap();
        assert_eq!(choices, ["One", "Two", "Three"]);
        assert!(list_choices(b"\x03\0One\0Two\0Three").is_none());
        let dialog = Prompt::List(choices);
        assert!(dialog.reply(id, "Four").is_none());
        assert_eq!(
            dialog.reply(id, "Three"),
            Some((99, b"Three \0\x01\0\0\0\0\0\0\0".to_vec()))
        );
    }

    #[test]
    fn stock_display_vectors() {
        for (kind, bytes, message) in [
            (
                MSG,
                &b"A+B %20 punctuation!\n\0"[..],
                json!({"t":"msg","text":"A+B %20 punctuation!"}),
            ),
            (
                OUTPUT,
                &b"a+b%20!\n\0output\0"[..],
                json!({"t":"output","control":"output","text":"a+b%20!"}),
            ),
            (
                WINSET,
                &b"mainwindow\0title=WireTest\0"[..],
                json!({"t":"winset","control":"mainwindow","params":"title=WireTest"}),
            ),
            (
                BROWSE,
                &b"<b>sample</b>\0window=testpage\0\0"[..],
                json!({"t":"browse","options":"window=testpage","html":"<b>sample</b>"}),
            ),
            (
                BROWSE,
                &b"\0window=testpage\0\x01"[..],
                json!({"t":"browse","options":"window=testpage","html":""}),
            ),
            (
                LINK,
                &b"https://example.com\0"[..],
                json!({"t":"link","url":"https://example.com"}),
            ),
            (
                WINCLONE,
                &b"tplwin\0cloned1\0"[..],
                json!({"t":"winclone","src":"tplwin","id":"cloned1"}),
            ),
        ] {
            assert_eq!(decode_display(kind, bytes), Some(message.clone()));
            assert_eq!(encode_display(&message), Some((kind, bytes.to_vec())));
        }
        assert!(decode_display(BROWSE, b"page\0window\0\x02").is_none());
    }

    #[test]
    fn stock_prompt_dialogs_and_typed_responses() {
        for (kind, request, value, response, id) in [
            (
                INPUT,
                &b"Parallel\0initial\0First question\0\x04\0\0\0\0\0\x01\0\0\0"[..],
                "initial",
                &b"\x02initial\0\x01\0\0\0"[..],
                1,
            ),
            (
                INPUT,
                &b"Number\x0042\0Enter number\0\x08\0\0\0\0\0\0\0\0\0"[..],
                "42",
                &b"\x01\0\0\x28\x42\0\0\0\0"[..],
                0,
            ),
            (
                ALERT,
                &b"\0\0\0\0Pick a button\0Choose\0\x03\0First\0Second\0Third\0"[..],
                "Second",
                &b"\0\0\0\0Second\0"[..],
                0,
            ),
        ] {
            let (request_id, dialog, message) = decode_prompt(kind, request).unwrap();
            assert_eq!(request_id, id);
            let (out_kind, out_body) = encode_display(&message).unwrap();
            assert_eq!(out_kind, kind);
            assert_eq!(out_body, request);
            assert_eq!(dialog.reply(id, value), Some((kind, response.to_vec())));
            assert_eq!(
                decode_reply(kind, response),
                Some(json!({"t":"prompt_reply", "id":id, "value":value}))
            );
            assert!(decode_prompt(kind, &request[..request.len() - 1]).is_none());
            assert!(decode_reply(kind, &response[..response.len() - 1]).is_none());
            if kind == ALERT {
                assert!(dialog.reply(id, "not offered").is_none());
            }
        }
        assert!(Prompt::Number.reply(1, "NaN").is_none());
        assert!(decode_reply(INPUT, b"\x07test\0\0\0\0\0").is_none());
    }

    #[test]
    fn winget_uses_the_actual_control_result() {
        let msg = json!({"t":"winget", "id":7, "controls":["mainwindow"], "props":["title"]});
        assert_eq!(
            encode_display(&msg),
            Some((WINGET, b"mainwindow\0title\0\x07\0\0\0".to_vec()))
        );
        assert_eq!(
            decode_reply(WINGET, b"WireTest\0\x07\0\0\0").unwrap()["values"]["native_result"],
            "WireTest"
        );
    }

    #[test]
    fn measure_text_matches_stock_516_1689_capture() {
        let msg = json!({"t":"measure", "id":2, "text":"three", "style":"font: 7px Arial", "width":33.7});
        assert_eq!(encode_display(&msg), Some((MEASURE_TEXT, b"three\0font: 7px Arial\0\x21\0\x02\0\0\0".to_vec())));
        let reply = b"\x61\0\x21\0\x02\0\0\0";
        assert_eq!(decode_reply(MEASURE_TEXT, reply), Some(json!({"t":"winget_reply", "id":2, "values":{"size":"97x33"}})));
        assert_eq!(decode_reply(MEASURE_TEXT, &reply[..7]), None);
        assert_eq!(decode_reply(MEASURE_TEXT, b"\x61\0\x21\0\x02\0\0\0\0"), None);
    }

    #[test]
    fn send_page_matches_stock_516_1689_capture() {
        let raw = b"\x00\x00\x00\x00hello\0\x01\x00Nobody\0\0";
        let msg = json!({"t": "send_page", "id": 0, "msg": "hello", "recipients": ["Nobody"], "options": ""});
        assert_eq!(decode_display(SEND_PAGE, raw), Some(msg.clone()));
        assert_eq!(encode_display(&msg), Some((SEND_PAGE, raw.to_vec())));
        assert!(decode_display(SEND_PAGE, &raw[..raw.len() - 1]).is_none());
    }

    #[test]
    fn decode_reply_decodes_cp1252_and_utf8_text() {
        // CP1252 bytes: 0x80='€', 0x93='“', 0xe9='é', 0x94='”', 0x97='—'
        let mut input_body = vec![2, 0x80, 0x93, b'c', b'a', b'f', 0xe9, 0x94, 0x97, 0];
        input_body.extend_from_slice(&5u32.to_le_bytes());
        assert_eq!(
            decode_reply(INPUT, &input_body),
            Some(json!({"t": "prompt_reply", "id": 5, "value": "€“café”—"}))
        );

        let mut alert_body = 9u32.to_le_bytes().to_vec();
        alert_body.extend_from_slice(&[b'O', b'K', b' ', 0x80, 0]);
        assert_eq!(
            decode_reply(ALERT, &alert_body),
            Some(json!({"t": "prompt_reply", "id": 9, "value": "OK €"}))
        );

        let mut winget_body = vec![b't', b'i', b't', b'l', b'e', b'=', 0xe9, 0xa7, 0];
        winget_body.extend_from_slice(&12u32.to_le_bytes());
        assert_eq!(
            decode_reply(WINGET, &winget_body),
            Some(json!({"t": "winget_reply", "id": 12, "values": {"native_result": "title=é§"}}))
        );

        // Valid UTF-8 continues to pass through untouched.
        let mut utf8_body = vec![2];
        utf8_body.extend_from_slice("天宫 café ☃\0".as_bytes());
        utf8_body.extend_from_slice(&6u32.to_le_bytes());
        assert_eq!(
            decode_reply(INPUT, &utf8_body),
            Some(json!({"t": "prompt_reply", "id": 6, "value": "天宫 café ☃"}))
        );
    }

    #[test]
    fn winshow_translates_to_winset_is_visible() {
        assert_eq!(
            decode_display(WINSHOW, b"mainwindow.authfailed\0\x01"),
            Some(json!({"t": "winset", "control": "mainwindow.authfailed", "params": "is-visible=true"}))
        );
        assert_eq!(
            decode_display(WINSHOW, b"mainwindow.authfailed\0\x00"),
            Some(json!({"t": "winset", "control": "mainwindow.authfailed", "params": "is-visible=false"}))
        );
        assert_eq!(decode_display(WINSHOW, b"mainwindow.authfailed\0"), None);
        assert_eq!(decode_display(WINSHOW, b"mainwindow.authfailed\0\x01\x00"), None);
    }

    #[test]
    fn direct_body_encoders_match_encode_display_bit_for_bit() {
        let samples = [
            "Hello world",
            "穿梭机起飞!\0ignored-nul",
            "",
        ];
        for text in samples {
            assert_eq!(
                encode_display(&json!({"t": "msg", "text": text})),
                Some((MSG, encode_msg_body(text)))
            );
            assert_eq!(
                encode_display(&json!({"t": "output", "text": text, "control": "browseroutput:update"})),
                Some((OUTPUT, encode_output_body(text, "browseroutput:update")))
            );
            assert_eq!(
                encode_display(&json!({"t": "link", "url": text})),
                Some((LINK, encode_link_body(text)))
            );
            assert_eq!(
                encode_display(&json!({"t": "browse", "html": text, "options": "window=tgui;size=400x300"})),
                Some((BROWSE, encode_browse_body(text, "window=tgui;size=400x300")))
            );
        }
    }

    #[test]
    fn storage_iframe_req_avoids_key_property_collision() {
        // Outbound __dmrunStorageReq messages must never include a `key` property,
        // or TGUI's IFrameIndexedDbBackend.get(k) mistakes the request for a reply
        // and resolves storage.get(k) to undefined.
        for line in TGUI_STORAGE_IFRAME_HTML.lines() {
            if line.contains("__dmrunStorageReq: true") {
                assert!(
                    !line.contains("key:"),
                    "outbound __dmrunStorageReq must not set `key:` property: {line}"
                );
            }
        }
        assert!(TGUI_STORAGE_IFRAME_HTML.contains("storageKey: reqKey"));
    }
}
