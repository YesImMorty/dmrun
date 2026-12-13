//! Loopback active-active state relay for BYOND and dmrun worlds.
//!
//! This is deliberately a small, explicitly keyed state channel, not a fake
//! shared DM heap. A single HTTP event loop serializes mutations, CAS detects
//! stale writes, and clients replay the same ordered event stream.

use std::collections::VecDeque;
use std::io::Read;

use serde::Serialize;
use serde_json::{json, Value as J};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use dmrun_core::fast::HashMap;

const MAX_EVENTS: usize = 4096;
const MAX_FORM: u64 = 1 << 20;

#[derive(Clone, Debug, Serialize)]
struct Entry {
    revision: u64,
    value: J,
}

#[derive(Clone, Debug, Serialize)]
struct Event {
    revision: u64,
    key: String,
    op: &'static str,
    value: J,
    writer: String,
    id: String,
}

#[derive(Default)]
struct Store {
    revision: u64,
    entries: HashMap<String, Entry>,
    events: VecDeque<Event>,
}

struct Write {
    key: String,
    op: String,
    value: Option<J>,
    expected: Option<u64>,
    writer: String,
    id: String,
}

#[derive(Debug)]
struct Conflict {
    revision: u64,
    value: Option<J>,
}

impl Store {
    fn write(&mut self, write: Write) -> Result<Event, Conflict> {
        if !write.writer.is_empty() && !write.id.is_empty() {
            if let Some(previous) = self.events.iter().find(|event| event.writer == write.writer && event.id == write.id) {
                return Ok(previous.clone());
            }
        }
        let current = self.entries.get(&write.key);
        let current_revision = current.map_or(0, |entry| entry.revision);
        if write.expected.is_some_and(|expected| expected != current_revision) {
            return Err(Conflict {
                revision: current_revision,
                value: current.map(|entry| entry.value.clone()),
            });
        }
        let value = match write.op.as_str() {
            "set" => write.value.unwrap_or(J::Null),
            "remove" => J::Null,
            "add" => {
                let amount = write.value.as_ref().and_then(J::as_f64).unwrap_or(0.0);
                let old = match current {
                    None => 0.0,
                    Some(entry) => match entry.value.as_f64() {
                        Some(value) => value,
                        None => {
                            return Err(Conflict { revision: current_revision, value: Some(entry.value.clone()) });
                        }
                    },
                };
                let Some(number) = serde_json::Number::from_f64(old + amount) else {
                    return Err(Conflict { revision: current_revision, value: current.map(|entry| entry.value.clone()) });
                };
                J::Number(number)
            }
            _ => return Err(Conflict { revision: current_revision, value: current.map(|entry| entry.value.clone()) }),
        };
        self.revision += 1;
        let event = Event {
            revision: self.revision,
            key: write.key,
            op: match write.op.as_str() {
                "remove" => "remove",
                "add" => "add",
                _ => "set",
            },
            value: value.clone(),
            writer: write.writer,
            id: write.id,
        };
        if event.op == "remove" {
            self.entries.remove(&event.key);
        } else {
            self.entries.insert(event.key.clone(), Entry { revision: event.revision, value });
        }
        self.events.push_back(event.clone());
        while self.events.len() > MAX_EVENTS {
            self.events.pop_front();
        }
        Ok(event)
    }

    fn events(&self, since: u64) -> (bool, Vec<Event>) {
        let oldest = self.events.front().map_or(self.revision + 1, |event| event.revision);
        let reset = since < oldest.saturating_sub(1);
        let events = self.events.iter().filter(|event| event.revision > since).cloned().collect();
        (reset, events)
    }

    fn snapshot(&self) -> serde_json::Map<String, J> {
        self.entries.iter().map(|(key, entry)| (key.clone(), entry.value.clone())).collect()
    }

    fn revision_snapshot(&self) -> serde_json::Map<String, J> {
        self.entries.iter().map(|(key, entry)| (key.clone(), J::from(entry.revision))).collect()
    }
}

fn response(req: tiny_http::Request, status: u16, value: J) {
    let response = tiny_http::Response::from_data(value.to_string().into_bytes())
        .with_header(tiny_http::Header::from_bytes("Content-Type", "application/json").unwrap())
        .with_header(tiny_http::Header::from_bytes("Cache-Control", "no-store").unwrap())
        .with_status_code(status);
    let _ = req.respond(response);
}

fn form(raw: &str) -> HashMap<String, String> {
    raw.split('&').filter_map(|pair| {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        Some((dmrun_core::encoding::url_decode(key), dmrun_core::encoding::url_decode(value)))
    }).collect()
}

fn authorized(params: &HashMap<String, String>, digest: &[u8; 32]) -> bool {
    params.get("token").is_some_and(|candidate| {
        bool::from(digest.ct_eq(&Sha256::digest(candidate.as_bytes())))
    })
}

fn read_form(reader: &mut impl Read) -> std::io::Result<String> {
    let mut body = String::new();
    reader.take(MAX_FORM + 1).read_to_string(&mut body)?;
    if body.len() as u64 > MAX_FORM {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "form body exceeds limit"));
    }
    Ok(body)
}

fn parse_write(params: HashMap<String, String>) -> Result<Write, String> {
    let key = params.get("key").cloned().unwrap_or_default();
    let writer = params.get("writer").cloned().unwrap_or_default();
    let id = params.get("id").cloned().unwrap_or_default();
    let op = params.get("op").cloned().unwrap_or_else(|| "set".into());
    if key.is_empty() || key.len() > 256 || writer.is_empty() || writer.len() > 64 || id.len() > 128 {
        return Err("invalid key, writer or mutation id".into());
    }
    if !matches!(op.as_str(), "set" | "add" | "remove") {
        return Err("unsupported operation".into());
    }
    let value = match params.get("value") {
        Some(raw) => Some(serde_json::from_str(raw).map_err(|_| "value must be valid JSON".to_string())?),
        None => None,
    };
    if op == "add" && !value.as_ref().is_some_and(J::is_number) {
        return Err("add requires a numeric JSON value".into());
    }
    if op == "set" && value.is_none() {
        return Err("set requires a value".into());
    }
    let expected = match params.get("expected").map(String::as_str).unwrap_or("") {
        "" => None,
        raw => Some(raw.parse::<u64>().map_err(|_| "expected must be a revision".to_string())?),
    };
    Ok(Write { key, op, value, expected, writer, id })
}

pub fn run(port: u16, token: String) -> anyhow::Result<()> {
    if token.is_empty() {
        anyhow::bail!("DMRUN_SYNC_TOKEN must be set for the sync relay");
    }
    let digest = Sha256::digest(token.as_bytes()).into();
    let listener = dmrun_core::http_listener::http_listener(("127.0.0.1", port))?;
    let server = tiny_http::Server::from_listener(listener, None).map_err(|e| anyhow::anyhow!("{e}"))?;
    eprintln!("[sync] loopback relay on 127.0.0.1:{port}");
    let mut store = Store::default();
    for mut req in server.incoming_requests() {
        let url = req.url().split('?').next().unwrap_or("").to_string();
        if url == "/sync/health" {
            response(req, 200, json!({ "ok": true, "revision": store.revision }));
            continue;
        }
        let mut params = form(req.url().split_once('?').map(|(_, query)| query).unwrap_or(""));
        if req.method() == &tiny_http::Method::Post {
            let Ok(body) = read_form(&mut req.as_reader()) else {
                response(req, 400, json!({ "error": "invalid form body" }));
                continue;
            };
            params.extend(form(&body));
        }
        if !authorized(&params, &digest) {
            response(req, 403, json!({ "error": "unauthorized" }));
            continue;
        }
        match (req.method(), url.as_str()) {
            (&tiny_http::Method::Post, "/sync/write") => match parse_write(params) {
                Err(error) => response(req, 400, json!({ "error": error })),
                Ok(write) => match store.write(write) {
                    Ok(event) => response(req, 200, json!({ "ok": true, "event": event })),
                    Err(conflict) => response(req, 409, json!({
                        "error": "conflict",
                        "revision": conflict.revision,
                        "value": conflict.value,
                    })),
                },
            },
            (&tiny_http::Method::Get, "/sync/events") => {
                let since = params.get("since").and_then(|value| value.parse::<u64>().ok()).unwrap_or(0);
                let (reset, events) = store.events(since);
                let mut body = json!({ "revision": store.revision, "reset": reset, "events": events });
                if reset {
                    body["values"] = J::Object(store.snapshot());
                    body["revisions"] = J::Object(store.revision_snapshot());
                }
                response(req, 200, body);
            }
            _ => response(req, 404, json!({ "error": "not found" })),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(key: &str, op: &str, value: J, expected: Option<u64>, writer: &str, id: &str) -> Write {
        Write { key: key.into(), op: op.into(), value: Some(value), expected, writer: writer.into(), id: id.into() }
    }


    #[test]
    fn form_body_rejects_oversized_and_invalid_utf8() {
        assert_eq!(read_form(&mut std::io::repeat(b'a').take(MAX_FORM)).unwrap().len(), MAX_FORM as usize);
        assert!(read_form(&mut std::io::repeat(b'a')).is_err());
        assert!(read_form(&mut b"x=\xff".as_slice()).is_err());
        let digest = Sha256::digest(b"token-value").into();
        assert!(authorized(&form("token=token-value"), &digest));
        assert!(!authorized(&form("token=token-ValuE"), &digest));
        assert!(!authorized(&form("token=token-value%00"), &digest));
        assert!(!authorized(&form("key=token-value"), &digest));
    }

    #[test]
    fn independent_and_additive_writes_share_one_ordered_log() {
        let mut store = Store::default();
        let a = store.write(write("player:a", "set", json!({ "name": "Ann", "health": 100 }), None, "a", "1")).unwrap();
        let b = store.write(write("player:b", "set", json!({ "name": "Ben", "health": 90 }), None, "b", "1")).unwrap();
        store.write(write("counter", "add", json!(2), None, "a", "2")).unwrap();
        let last = store.write(write("counter", "add", json!(3), None, "b", "2")).unwrap();
        assert_eq!((a.revision, b.revision, last.revision), (1, 2, 4));
        assert_eq!(last.value.as_f64(), Some(5.0));
        let (_, events) = store.events(0);
        assert_eq!(events.len(), 4);
        assert_eq!(store.snapshot()["player:a"]["name"], "Ann");
    }

    #[test]
    fn cas_rejects_stale_writes_without_losing_current_state() {
        let mut store = Store::default();
        let first = store.write(write("player:a", "set", json!({ "health": 100 }), None, "a", "1")).unwrap();
        let conflict = store.write(write("player:a", "set", json!({ "health": 1 }), Some(0), "b", "1")).unwrap_err();
        assert_eq!(conflict.revision, first.revision);
        assert_eq!(conflict.value.unwrap()["health"], 100);
        assert_eq!(store.revision, 1);
        assert!(store.write(write("player:a", "set", json!({ "health": 80 }), Some(1), "b", "2")).is_ok());
    }

    #[test]
    fn duplicate_mutations_are_idempotent_and_old_clients_reset() {
        let mut store = Store::default();
        let first = store.write(write("key", "set", json!(1), None, "a", "same")).unwrap();
        let duplicate = store.write(write("key", "set", json!(1), None, "a", "same")).unwrap();
        assert_eq!(first.revision, duplicate.revision);
        assert_eq!(store.revision, 1);
        for i in 0..MAX_EVENTS + 1 {
            store.write(write("key", "add", json!(1), None, "a", &format!("{i}"))).unwrap();
        }
        let (reset, events) = store.events(0);
        assert!(reset);
        assert_eq!(events.len(), MAX_EVENTS);
    }
}
