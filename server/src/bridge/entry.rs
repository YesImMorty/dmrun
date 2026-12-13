use super::{json, le_u16, notify, WsOut};

#[derive(Default)]
pub(super) struct Entry {
    entered: bool,
    notice: Option<String>,
}

impl Entry {
    pub(super) fn entered(&self) -> bool {
        self.entered
    }

    /// Stock type 182 carries one NUL-terminated login message. It is not a
    /// verdict by itself. Keep at most one bounded string until QUIT or entry.
    pub(super) fn notice(&mut self, body: &[u8]) {
        if self.entered {
            return;
        }
        self.notice = None;
        let Some(bytes) = body.strip_suffix(&[0]) else { return };
        if bytes.len() > 16_384 || bytes.contains(&0) {
            return;
        }
        let text = String::from_utf8_lossy(bytes);
        let text = text.trim();
        if !text.is_empty() {
            self.notice = Some(text.to_owned());
        }
    }

    /// A self-mob assignment confirms world entry, once per upstream socket.
    pub(super) fn enter(&mut self, out: &WsOut) -> bool {
        if self.entered {
            return false;
        }
        self.entered = true;
        self.notice = None;
        let _ = out.send(json!({"t":"bridge_entered"}).to_string());
        true
    }

    pub(super) fn quit(&self, body: &[u8], out: &WsOut) {
        if !self.entered && body == [10, 0] {
            let mut denial = json!({"t":"denied","reason":"world_ban"});
            if let Some(message) = &self.notice {
                denial["message"] = json!(message);
            }
            let _ = out.send(denial.to_string());
        } else {
            let reason = le_u16(body).unwrap_or(0);
            notify(out, &format!("the native upstream ended the session (reason {reason})"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::sync::mpsc::channel;

    #[test]
    fn stock_banned_quit_delivers_login_notice_as_text() {
        let (tx, rx) = channel();
        let out = WsOut::from_channel(tx);
        let mut entry = Entry::default();
        entry.notice("Banned by host: <img onerror='x'> 房间已关闭。\n\0".as_bytes());
        assert!(rx.try_recv().is_err());
        entry.quit(&[10, 0], &out);
        let msg: Value = serde_json::from_str(&rx.try_recv().unwrap()).unwrap();
        assert_eq!(msg, json!({"t":"denied","reason":"world_ban",
            "message":"Banned by host: <img onerror='x'> 房间已关闭。"}));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn bare_or_malformed_notice_uses_generic_world_denial() {
        let (tx, rx) = channel();
        let out = WsOut::from_channel(tx);
        let oversized = [vec![b'a'; 16_385], vec![0]].concat();
        for body in [None, Some(&b"\n\0"[..]), Some(b"missing terminator"),
            Some(b"first\0tail\0"), Some(oversized.as_slice())] {
            let mut entry = Entry::default();
            if let Some(body) = body {
                entry.notice(b"earlier\0");
                entry.notice(body);
            }
            entry.quit(&[10, 0], &out);
            let msg: Value = serde_json::from_str(&rx.try_recv().unwrap()).unwrap();
            assert_eq!(msg, json!({"t":"denied","reason":"world_ban"}));
        }
    }

    #[test]
    fn other_quit_and_in_world_disconnect_keep_their_original_behavior() {
        let (tx, rx) = channel();
        let out = WsOut::from_channel(tx);
        let mut entry = Entry::default();
        entry.notice(b"login notice\0");
        for quit in [&[6, 0][..], &[10], &[10, 0, 0]] {
            entry.quit(quit, &out);
            assert_eq!(serde_json::from_str::<Value>(&rx.try_recv().unwrap()).unwrap()["t"], "msg");
        }
        let mut entry = Entry::default();
        assert!(entry.enter(&out));
        assert_eq!(rx.try_recv().unwrap(), r#"{"t":"bridge_entered"}"#);
        assert!(!entry.enter(&out));
        entry.notice(b"late notice\0");
        entry.quit(&[10, 0], &out);
        assert_eq!(serde_json::from_str::<Value>(&rx.try_recv().unwrap()).unwrap()["t"], "msg");
        assert!(rx.try_recv().is_err());
    }
}
