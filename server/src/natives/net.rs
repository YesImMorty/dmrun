use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::Duration;

use crate::byond::{self, ExportFile, TopicResult, WorldExport, MAX_TOPIC_FILE};
use crate::interp::{err, Kind, RtResult, Vm};
use crate::value::{ResourceFile, Value};
use super::http::HttpResponse;
use super::util::arg;

const MAX_RAW_HTTP_BODY: u64 = 16 << 20;

struct RawHttpResponse {
    status: String,
    headers: Vec<(String, String)>,
    content: Vec<u8>,
}

enum ExportResult {
    Topic(TopicResult),
    Http(HttpResponse),
    RawHttp(RawHttpResponse),
    HttpError,
}

fn content_type_for_name(name: &str) -> &'static str {
    match Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("txt" | "dm" | "dme" | "dmf" | "dmm" | "log" | "csv") => "text/plain",
        Some("html" | "htm") => "text/html",
        Some("json") => "application/json",
        Some("xml" | "svg") => "application/xml",
        Some("png" | "dmi") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        _ => "application/octet-stream",
    }
}

fn execute_raw_http(
    method: &str,
    url: &str,
    body: Vec<u8>,
    content_type: &str,
) -> Option<RawHttpResponse> {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(10))
        .build();
    let req = agent.request(method, url);
    let response = if body.is_empty() {
        req.call()
    } else {
        req.set("Content-Type", content_type).send_bytes(&body)
    };
    let response = match response {
        Ok(response) => response,
        Err(ureq::Error::Status(_, response)) => response,
        Err(_) => return None,
    };
    let status = format!("{} ({})", response.status(), response.status_text());
    let headers = response
        .headers_names()
        .into_iter()
        .map(|name| {
            let value = response.header(&name).unwrap_or("").to_string();
            (name, value)
        })
        .collect();
    let mut content = Vec::new();
    response
        .into_reader()
        .take(MAX_RAW_HTTP_BODY + 1)
        .read_to_end(&mut content)
        .ok()?;
    if content.len() as u64 > MAX_RAW_HTTP_BODY {
        return None;
    }
    Some(RawHttpResponse {
        status,
        headers,
        content,
    })
}

impl Vm {
    fn wait_export(&mut self, rx: Receiver<ExportResult>) -> ExportResult {
        loop {
            let poll = if self.headless && self.in_task() {
                // In `--headless --fast`, ticks run back-to-back without wall-clock
                // sleeps; wait briefly for the OS I/O thread so fast-tick budgets
                // don't spin out before loopback connect/ECONNREFUSED completes.
                match rx.recv_timeout(Duration::from_millis(5)) {
                    Ok(result) => Ok(result),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(TryRecvError::Empty),
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                        Err(TryRecvError::Disconnected)
                    }
                }
            } else {
                rx.try_recv()
            };
            match poll {
                Ok(result) => return result,
                Err(TryRecvError::Disconnected) => return ExportResult::Topic(TopicResult::Null),
                Err(TryRecvError::Empty) if self.in_task() => {
                    self.sleep_task(1.0);
                }
                Err(TryRecvError::Empty) => {
                    return rx.recv().unwrap_or(ExportResult::Topic(TopicResult::Null));
                }
            }
        }
    }

    pub(crate) fn topic_export_file(&mut self, file: &Value) -> RtResult<Option<ExportFile>> {
        let (name, bytes) = if self.is_savefile(file) {
            let id = file.as_ref().unwrap();
            let name = self
                .savefile_var(id, "name")
                .map(|name| self.flat(&name).to_string())
                .unwrap_or_default();
            (name, self.savefile_resource_bytes(id)?)
        } else {
            let converted = match file {
                Value::Icon(_) => self.icon_var_value(file.clone()),
                Value::Ref(id) if self.obj(*id).is_some_and(|o| Some(o.ty) == self.ty_icon) => {
                    self.icon_var_value(file.clone())
                }
                other => other.clone(),
            };
            let file = match &converted {
                Value::Resource(resource) => resource.normalized(),
                Value::Text(text) => ResourceFile::from(text.flat().to_string()).normalized(),
                _ => return Ok(None),
            };
            if file.is_empty() {
                return Ok(None);
            }
            let file_source = match self.compiled_browser_resource(&file) {
                Ok(Some((compiled, _))) => compiled,
                Ok(None) => {
                    let direct = PathBuf::from(file.as_ref());
                    if direct.is_file() {
                        crate::net::CachedFile::from(direct)
                    } else {
                        let rooted = self.rsc_root.join(file.as_ref());
                        if rooted.is_file() {
                            crate::net::CachedFile::from(rooted)
                        } else {
                            return Ok(None);
                        }
                    }
                }
                Err(_) => return Ok(None),
            };
            let Ok(bytes) = file_source.read_vec(MAX_TOPIC_FILE) else {
                return Ok(None);
            };
            (file.to_string(), bytes)
        };
        let name = name.rsplit(['/', '\\']).next().unwrap_or_default().to_owned();
        Ok((bytes.len() <= MAX_TOPIC_FILE).then_some(ExportFile { name, bytes }))
    }

    fn topic_export_keys(&mut self, clients: &Value) -> Vec<String> {
        let entries = match clients {
            Value::List(list) => self.list_items_vec(list),
            value => vec![value.clone()],
        };
        let mut seen = crate::fast::HashSet::default();
        entries
            .iter()
            .filter_map(|value| {
                let id = value.as_ref()?;
                let client = match self.obj(id)?.kind {
                    Kind::Client => id,
                    Kind::Mob => self.get_var(value, "client").ok()?.as_ref()?,
                    _ => return None,
                };
                if !self.clients.contains_key(&client) {
                    return None;
                }
                match self.get_var(&Value::Ref(client), "key").ok()? {
                    Value::Text(key) if !key.is_empty() => {
                        let key = key.flat().to_string();
                        seen.insert(key.clone()).then_some(key)
                    }
                    _ => None,
                }
            })
            .collect()
    }

    fn http_error_value(&self) -> Value {
        let list = Value::list(Vec::new());
        if let Value::List(list_ref) = &list {
            let mut list = list_ref.borrow_mut();
            for (key, value) in [
                ("STATUS", Value::str("0 (null)")),
                ("CONTENT", Value::Null),
            ] {
                let key = Value::str(key);
                list.items.push(key.clone());
                list.assoc.insert(key.key(), value);
            }
        }
        list
    }

    fn raw_http_response_value(&self, response: RawHttpResponse, is_head: bool) -> Value {
        let content_val = if is_head && response.content.is_empty() {
            Value::Null
        } else {
            let Some(digest) = super::encoding::hash("sha1", &response.content) else {
                return Value::Null;
            };
            let path = format!("data/dmrun-rsc/http-{digest}.bin");
            if let Some(parent) = Path::new(&path).parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if !Path::new(&path).is_file() && std::fs::write(&path, &response.content).is_err() {
                return Value::Null;
            }
            Value::Resource(path.into())
        };
        let list = Value::list(Vec::new());
        if let Value::List(list_ref) = &list {
            let mut list = list_ref.borrow_mut();
            for (key, value) in response.headers {
                let key = Value::str(&key);
                list.items.push(key.clone());
                list.assoc.insert(key.key(), Value::str(&value));
            }
            for (key, value) in [
                ("STATUS", Value::str(&response.status)),
                ("CONTENT", content_val),
            ] {
                let key = Value::str(key);
                list.items.push(key.clone());
                list.assoc.insert(key.key(), value);
            }
        }
        list
    }

    /// Send one BYOND Topic or HTTP request. Socket work runs off the VM
    /// thread; only the calling DM task sleeps while it is in flight.
    pub(crate) fn world_export(&mut self, args: &[Value]) -> RtResult<Value> {
        if self.standby_mode {
            let preview: String = self.flat(&arg(args, 0)).chars().take(60).collect();
            crate::standby::abort_standby(&format!("world.Export:{preview}"));
        }
        let address = self.flat(&arg(args, 0)).to_string();
        let byond = address.starts_with("byond://");
        let http = address.starts_with("http://") || address.starts_with("https://");
        if !byond && !http {
            return Ok(Value::Null);
        }
        if crate::ops_guards::export_net_blocked() {
            let reason = crate::ops_guards::export_net_block_reason();
            self.warn_once("export-net-blocked", reason);
            return Ok(Value::Null);
        }
        let (tx, rx) = channel();
        let mut is_head = false;
        if byond {
            let file = match args.get(1) {
                None | Some(Value::Null) => None,
                Some(file) => self.topic_export_file(file)?,
            };
            let request = WorldExport {
                port: self.ext.world_port,
                persist: arg(args, 2).truthy(),
                file,
                keys: self.topic_export_keys(&arg(args, 3)),
            };
            std::thread::spawn(move || {
                let result = byond::request_encrypted(&address, request, Duration::from_secs(5))
                    .unwrap_or(TopicResult::Null);
                let _ = tx.send(ExportResult::Topic(result));
            });
        } else {
            let raw_method = match args.get(4) {
                None | Some(Value::Null) => "GET".to_string(),
                Some(value) => self.flat(value).to_string(),
            };
            let upper_method = raw_method.to_ascii_uppercase();
            is_head = upper_method == "HEAD";
            // Match BYOND 516.1689: uppercase "POST" requires a non-empty associative list.
            if raw_method == "POST" {
                let valid = matches!(
                    args.get(1),
                    Some(Value::List(list)) if !list.borrow().assoc.is_empty()
                );
                if !valid {
                    return err("POST request must send an associative list\n");
                }
            }
            let file_arg = args.get(1);
            let has_file = !matches!(file_arg, None | Some(Value::Null));
            let is_bodyless = matches!(upper_method.as_str(), "GET" | "HEAD" | "DELETE");
            let use_raw_file = has_file
                && !is_bodyless
                && !matches!(file_arg, Some(Value::List(_)));
            if use_raw_file {
                if upper_method.is_empty()
                    || !upper_method
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                {
                    return Ok(Value::Null);
                }
                let file_val = file_arg.unwrap();
                let (body, content_type) = if let Some(exported) = self.topic_export_file(file_val)? {
                    let ct = content_type_for_name(&exported.name);
                    (exported.bytes, ct)
                } else if let Value::Text(text) = file_val {
                    (text.flat().as_bytes().to_vec(), "text/plain; charset=UTF-8")
                } else {
                    (Vec::new(), "application/octet-stream")
                };
                std::thread::spawn(move || {
                    let result = execute_raw_http(&upper_method, &address, body, content_type)
                        .map(ExportResult::RawHttp)
                        .unwrap_or(ExportResult::HttpError);
                    let _ = tx.send(result);
                });
            } else {
                let effective_args;
                let req_args = if is_bodyless && has_file {
                    effective_args = [
                        arg(args, 0),
                        Value::Null,
                        arg(args, 2),
                        arg(args, 3),
                        arg(args, 4),
                    ];
                    &effective_args[..]
                } else {
                    args
                };
                let Some(request) = self.http_request(req_args)? else {
                    return Ok(Value::Null);
                };
                std::thread::spawn(move || {
                    let result = request
                        .execute()
                        .map(ExportResult::Http)
                        .unwrap_or(ExportResult::HttpError);
                    let _ = tx.send(result);
                });
            }
        }
        Ok(match self.wait_export(rx) {
            ExportResult::Topic(TopicResult::Null) => Value::Null,
            ExportResult::Topic(TopicResult::Number(n)) => Value::Num(n),
            ExportResult::Topic(TopicResult::Text(bytes)) => {
                Value::str(&String::from_utf8_lossy(&bytes))
            }
            ExportResult::Http(response) => {
                let value = self.http_response_value(response);
                if is_head {
                    if let Value::List(list_ref) = &value {
                        let mut list = list_ref.borrow_mut();
                        let key = Value::str("CONTENT").key();
                        if let Some(Value::Resource(path)) = list.assoc.get(&key) {
                            if std::fs::metadata(path.as_ref()).is_ok_and(|m| m.len() == 0) {
                                list.assoc.insert(key, Value::Null);
                            }
                        }
                    }
                }
                value
            }
            ExportResult::RawHttp(response) => self.raw_http_response_value(response, is_head),
            ExportResult::HttpError => self.http_error_value(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{serve_byond_topic, Login, NetEvent, WsOut};
    use crate::value::ObjId;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::thread;

    fn test_vm(dme_src: &str) -> (tempfile::TempDir, Vm) {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("export.dme");
        std::fs::write(&dme, dme_src).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        (dir, vm)
    }

    fn connect(vm: &mut Vm, key: &str) -> ObjId {
        let (tx, _rx) = mpsc::channel();
        let login = Login {
            key: key.into(),
            locale: "en".into(),
            address: "127.0.0.1".into(),
            token: String::new(),
            cid: String::new(),
            view_delta: false,
        };
        vm.connect(&login, WsOut::from_channel(tx))
    }

    #[test]
    fn byond_world_export_round_trips_file_and_deduplicated_clients() {
        let (dir, mut vm) = test_vm("/world\n    maxx = 1\n    maxy = 1\n    maxz = 1\n");
        std::fs::write(dir.path().join("payload.txt"), b"topic-file-data").unwrap();
        let alice = connect(&mut vm, "Alice");
        let bob = connect(&mut vm, "Bob");
        let alice_mob = vm.client_mob(alice).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (sock, _) = listener.accept().unwrap();
            let (events, rx) = mpsc::channel();
            let worker = thread::spawn(move || serve_byond_topic(sock, &[], events).unwrap());
            let NetEvent::Topic { query, reply, .. } = rx.recv().unwrap() else {
                panic!("expected Topic");
            };
            assert_eq!(query.query, "transfer");
            assert_eq!(query.keys.as_deref(), Some(&["Alice".to_string(), "Bob".to_string()][..]));
            let imported = reply.import().recv_timeout(Duration::from_secs(5)).unwrap();
            let bytes = std::fs::read(&imported).unwrap();
            assert_eq!(bytes, b"topic-file-data");
            reply.send(TopicResult::Text(b"accepted".to_vec())).unwrap();
            worker.join().unwrap();
        });

        let clients = Value::list(vec![
            Value::Ref(alice),
            Value::Ref(alice_mob), // duplicate of Alice via mob
            Value::Ref(bob),
            Value::Null,
        ]);
        let res = vm
            .world_export(&[
                Value::str(&format!("byond://{addr}?transfer")),
                Value::Resource("payload.txt".into()),
                Value::Num(0.0),
                clients,
            ])
            .unwrap();
        assert_eq!(&*vm.flat(&res), "accepted");
        server.join().unwrap();
    }

    #[test]
    fn http_world_export_supports_put_file_head_and_post_validation() {
        let (dir, mut vm) = test_vm("/world\n    maxx = 1\n    maxy = 1\n    maxz = 1\n");
        std::fs::write(dir.path().join("upload.txt"), b"put-payload-123").unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let mut captured = Vec::new();
            for _ in 0..3 {
                let (mut sock, _) = listener.accept().unwrap();
                sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                loop {
                    let n = sock.read(&mut tmp).unwrap();
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..pos]);
                        let cl = head
                            .lines()
                            .find_map(|l| {
                                let (k, v) = l.split_once(':')?;
                                k.eq_ignore_ascii_case("content-length")
                                    .then(|| v.trim().parse::<usize>().ok())
                                    .flatten()
                            })
                            .unwrap_or(0);
                        if buf.len() >= pos + 4 + cl {
                            break;
                        }
                    }
                }
                let text = String::from_utf8_lossy(&buf).into_owned();
                let is_head = text.starts_with("HEAD ");
                captured.push(text);
                if is_head {
                    sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .unwrap();
                } else {
                    sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK")
                        .unwrap();
                }
            }
            captured
        });

        // POST without associative list raises BYOND 516.1689 error.
        let post_err = vm
            .world_export(&[
                Value::str(&format!("http://{addr}/post")),
                Value::Resource("upload.txt".into()),
                Value::Num(0.0),
                Value::Null,
                Value::str("POST"),
            ])
            .unwrap_err();
        assert_eq!(post_err.msg, "POST request must send an associative list\n");

        // 1. PUT with a file resource uploads raw file bytes.
        let put_res = vm
            .world_export(&[
                Value::str(&format!("http://{addr}/put")),
                Value::Resource("upload.txt".into()),
                Value::Num(0.0),
                Value::Null,
                Value::str("PUT"),
            ])
            .unwrap();
        let Value::List(list) = put_res else { panic!("expected HTTP response list") };
        let status = list.borrow().assoc.get(&Value::str("STATUS").key()).cloned().unwrap();
        assert!(vm.flat(&status).starts_with("200"));

        // 2. POST with associative list succeeds.
        let form = Value::list(Vec::new());
        if let Value::List(l) = &form {
            let mut bm = l.borrow_mut();
            let k = Value::str("k");
            bm.items.push(k.clone());
            bm.assoc.insert(k.key(), Value::str("v"));
        }
        let post_res = vm
            .world_export(&[
                Value::str(&format!("http://{addr}/post")),
                form,
                Value::Num(0.0),
                Value::Null,
                Value::str("POST"),
            ])
            .unwrap();
        assert!(matches!(post_res, Value::List(_)));

        // 3. HEAD returns null CONTENT when empty.
        let head_res = vm
            .world_export(&[
                Value::str(&format!("http://{addr}/head")),
                Value::Null,
                Value::Num(0.0),
                Value::Null,
                Value::str("HEAD"),
            ])
            .unwrap();
        let Value::List(hlist) = head_res else { panic!("expected HEAD response list") };
        assert!(matches!(
            hlist.borrow().assoc.get(&Value::str("CONTENT").key()),
            Some(Value::Null)
        ));

        let captured = server.join().unwrap();
        assert!(captured[0].starts_with("PUT /put HTTP/1.1"));
        assert!(captured[0].ends_with("put-payload-123"));
        assert!(captured[1].starts_with("POST /post HTTP/1.1"));
        assert!(captured[1].ends_with("k=v"));
        assert!(captured[2].starts_with("HEAD /head HTTP/1.1"));
    }
}

