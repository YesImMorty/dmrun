//! Tick-budgeted admission and input dispatch. Never hold the input queue
//! lock while calling into the VM or writing a reply.
use super::*;

type Pending = HashMap<u64, (net::Login, net::WsOut, String, bool)>;

#[cold]
fn sanitize_label_prefix(raw: &str, max_chars: usize) -> String {
    raw.chars()
        .take(max_chars)
        .map(|c| match c {
            '\r' | '\n' | '\t' | ';' => '_',
            c => c,
        })
        .collect()
}

#[cold]
fn input_event_label(text: &str) -> String {
    let Ok(msg) = serde_json::from_str::<serde_json::Value>(text) else {
        return "input:invalid_json".to_owned();
    };
    match msg["t"].as_str() {
        Some("topic") => {
            let href = msg["href"].as_str().unwrap_or("");
            let q = href.trim_start_matches("byond://").trim_start_matches('?');
            let body = q
                .strip_prefix("src=")
                .and_then(|rest| rest.split_once('&').map(|(_, tail)| tail))
                .unwrap_or(q);
            let prefix = sanitize_label_prefix(body, 48);
            if prefix.is_empty() {
                "input:topic".to_owned()
            } else {
                format!("input:topic:{prefix}")
            }
        }
        Some("cmd") => {
            let verb = sanitize_label_prefix(msg["verb"].as_str().unwrap_or(""), 48);
            if verb.is_empty() {
                "input:cmd".to_owned()
            } else {
                format!("input:cmd:{verb}")
            }
        }
        Some("command") => {
            let line = msg["text"].as_str().unwrap_or("").trim();
            let verb = line.split_whitespace().next().unwrap_or("");
            let prefix = sanitize_label_prefix(verb, 48);
            if prefix.is_empty() {
                "input:command".to_owned()
            } else {
                format!("input:command:{prefix}")
            }
        }
        Some(kind) => {
            let prefix = sanitize_label_prefix(kind, 32);
            format!("input:{prefix}")
        }
        None => "input:unknown".to_owned(),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn dispatch<'a>(
    queue: &Mutex<InputQueue>,
    slice: &mut InputSlice,
    vm: &mut interp::Vm,
    pending: &mut Pending,
    conns: &mut HashMap<u64, value::ObjId>,
    tx: &std::sync::mpsc::Sender<net::NetEvent>,
    accounts: &mut Option<accounts::Accounts>,
    reload: &mut Option<hot_reload::Runtime>,
    mapping: &mut world::mapping_mode::MappingState,
    mut mapping_context: impl FnMut(bool) -> world::mapping_mode::MappingContext<'a>,
) {
    let track_slow = flight_recorder::enabled();
    while !shutdown::requested() {
        let Some(ev) = queue.lock().unwrap().pop(slice, Instant::now()) else {
            break;
        };
        let ev_start = track_slow.then(Instant::now);
        let label: Option<&'static str> = match ev {
            net::NetEvent::Connect {
                conn,
                mut login,
                out,
            } => 'arm: {
                let verified = out.auth_verified();
                if accounts.is_some() && !verified {
                    login.key = world::clean_key(&login.key);
                }
                let ckey = world::ckey(&login.key);
                if !verified && !accounts::valid_token(&login.token) {
                    let _ = out.send(
                        serde_json::json!({"t":"denied","reason":"invalid_login"}).to_string(),
                    );
                    out.close_with_reason("invalid_login");
                    break 'arm Some("input:connect");
                }
                // The server's own machine is trusted (it is tg's localhost admin anyway).
                let local = login
                    .address
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback());
                if !verified
                    && !local
                    && (accounts
                        .as_ref()
                        .and_then(|a| a.matches_existing(&ckey, &login.token))
                        == Some(false)
                        || out.ckey_owned_by_http_auth())
                {
                    let _ =
                        out.send(serde_json::json!({"t":"denied","reason":"taken"}).to_string());
                    out.close_with_reason("taken");
                    break 'arm Some("input:connect");
                }
                login.prepare_identity();
                pending.insert(conn, (login, out, ckey, local));
                vm.check_admission(conn, &pending[&conn].0, tx.clone());
                Some("input:connect")
            }
            net::NetEvent::CheckNativeLogin {
                conn,
                key,
                cid,
                peer,
                version,
                reply,
            } => {
                vm.check_native_login(conn, key, cid, peer, version, reply);
                Some("input:check_native_login")
            }
            net::NetEvent::NativeReady { guest, out } => {
                if let Some((conn, client, replaced)) = guest.enter(vm, out.clone()) {
                    queue.lock().unwrap().register_native(conn, out);
                    if let Some(old) = replaced {
                        conns.retain(|_, c| *c != old);
                    }
                    if replay::is_recording() {
                        replay::record_native_connect(vm, client);
                    }
                    conns.insert(conn, client);
                }
                Some("input:native_ready")
            }
            net::NetEvent::CheckNativeUpload {
                conn,
                filename,
                file_len,
                on_decision,
            } => {
                if let Some(&client) = conns.get(&conn) {
                    vm.top_level(move |vm| {
                        let allowed = match vm.call_proc(
                            value::Value::Ref(client),
                            "AllowUpload",
                            vec![
                                (None, value::Value::str(&filename)),
                                (None, value::Value::Num(file_len as f32)),
                            ],
                            value::Value::Null,
                        ) {
                            Ok(val) => val.truthy(),
                            Err(err) => {
                                vm.report(&err);
                                false
                            }
                        };
                        on_decision(allowed);
                        Ok(value::Value::Null)
                    });
                } else {
                    on_decision(false);
                }
                Some("input:check_native_upload")
            }
            net::NetEvent::Admission { conn, denial } => 'arm: {
                // A sleeping IsBanned can finish after the socket has closed.
                let Some((login, out, ckey, local)) = pending.remove(&conn) else {
                    break 'arm Some("input:admission");
                };
                if let Some(message) = denial {
                    let _ = out.send(
                        serde_json::json!({"t":"denied","reason":"world_ban","message":message})
                            .to_string(),
                    );
                    out.close_with_reason("world_ban");
                    break 'arm Some("input:admission");
                }
                if !out.auth_verified() {
                    if let Some(accounts) = accounts.as_mut().filter(|_| !ckey.is_empty()) {
                        match accounts.claim(&ckey, &login.token) {
                            Err(error) => {
                                eprintln!(
                                    "[accounts] cannot save {}: {error}",
                                    accounts.path().display()
                                );
                                let _ = out.send(
                                    serde_json::json!({ "t": "denied", "reason": "storage" })
                                        .to_string(),
                                );
                                out.close_with_reason("account_claim_failed");
                                break 'arm Some("input:admission");
                            }
                            Ok(accounts::Claim::Taken) if local => {}
                            Ok(accounts::Claim::Taken) => {
                                let _ = out.send(
                                    serde_json::json!({ "t": "denied", "reason": "taken" })
                                        .to_string(),
                                );
                                out.close_with_reason("taken");
                                break 'arm Some("input:admission");
                            }
                            Ok(accounts::Claim::New(token)) => {
                                let _ = out.send(serde_json::json!({ "t": "token", "key": login.key, "token": token }).to_string());
                            }
                            Ok(accounts::Claim::Known) => {}
                        }
                    }
                }
                if let Some(id) = reload.as_mut().and_then(|r| r.resume(vm, &login, &out)) {
                    conns.retain(|_, c| *c != id);
                    conns.insert(conn, id);
                    break 'arm Some("input:admission");
                }
                // Logging in again (a page reload) replaces the old connection, as in BYOND.
                if let Some(old) = vm.client_by_key(&login.key) {
                    if login.key.starts_with("Guest-") {
                        out.close_with_reason("replaced");
                        break 'arm Some("input:admission");
                    }
                    vm.send(old, serde_json::json!({ "t": "replaced" }));
                    vm.close_client(old, "replaced");
                    conns.retain(|_, c| *c != old);
                    if replay::is_recording() {
                        replay::record_disconnect(vm, old);
                    }
                    vm.disconnect(old);
                }
                if replay::is_recording() {
                    replay::record_connect(vm, &login);
                }
                let c = vm.connect(&login, out);
                if let Some(reload) = reload.as_ref() {
                    reload.sync_assets(vm, c);
                }
                conns.insert(conn, c);
                Some("input:admission")
            }
            net::NetEvent::Input { conn, text } => {
                if let Some(c) = conns.get(&conn) {
                    vm.handle_input(*c, &text);
                }
                if let Some(start) = ev_start {
                    let elapsed = start.elapsed();
                    if elapsed >= flight_recorder::SLOW_SPAN_THRESHOLD {
                        flight_recorder::record_slow_span(input_event_label(&text), elapsed);
                    }
                }
                None
            }
            net::NetEvent::Disconnect { conn } => {
                pending.remove(&conn);
                if let Some(c) = conns.remove(&conn) {
                    if reload.as_ref().is_some_and(|r| r.held(c)) {
                        vm.clear_move_trace(c);
                    } else {
                        if replay::is_recording() {
                            replay::record_disconnect(vm, c);
                        }
                        vm.disconnect(c);
                    }
                }
                Some("input:disconnect")
            }
            #[cfg(unix)]
            net::NetEvent::Turn(reply) => {
                let _ = reply.send(());
                None
            }
            net::NetEvent::Topic {
                query,
                address,
                reply,
            } => {
                let mut topic_buf = [0u8; 48];
                let mut topic_len = 0usize;
                if ev_start.is_some() {
                    for b in query.query.bytes().take(topic_buf.len()) {
                        topic_buf[topic_len] = b;
                        topic_len += 1;
                    }
                }
                if replay::is_recording() {
                    replay::record_world_topic(vm, &query.query, &address);
                }
                vm.world_topic(query, address, reply);
                if let Some(start) = ev_start {
                    let elapsed = start.elapsed();
                    if elapsed >= flight_recorder::SLOW_SPAN_THRESHOLD {
                        let raw = String::from_utf8_lossy(&topic_buf[..topic_len]);
                        let prefix = sanitize_label_prefix(raw.trim_start_matches('?'), 48);
                        let label = if prefix.is_empty() {
                            "input:world_topic".to_owned()
                        } else {
                            format!("input:world_topic:{prefix}")
                        };
                        flight_recorder::record_slow_span(label, elapsed);
                    }
                }
                None
            }
            net::NetEvent::Mapping { cmd, reply } => {
                let mctx = mapping_context(cmd.needs_fingerprint());
                let resp = world::mapping_mode::handle_mapping_cmd(vm, mapping, conns, &mctx, cmd);
                let _ = reply.send(resp);
                Some("input:mapping")
            }
        };
        if let (Some(start), Some(kind)) = (ev_start, label) {
            let elapsed = start.elapsed();
            if elapsed >= flight_recorder::SLOW_SPAN_THRESHOLD {
                flight_recorder::record_slow_span(kind, elapsed);
            }
        }
    }
}
