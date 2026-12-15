//! Tick-budgeted admission and input dispatch. Never hold the input queue
//! lock while calling into the VM or writing a reply.
use super::*;

type Pending = HashMap<u64, (net::Login, net::WsOut, String, bool)>;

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
    let mut batch = smallvec::SmallVec::<[net::NetEvent; 8]>::new();
    while !shutdown::requested() {
        if batch.is_empty() {
            let mut pending = queue.lock().unwrap();
            let now = Instant::now();
            while batch.len() < 8 {
                let Some(ev) = pending.pop(slice, now) else {
                    break;
                };
                // Control events can change lane ownership. Process them
                // before selecting more events, especially NativeReady.
                let input = matches!(ev, net::NetEvent::Input { .. });
                batch.push(ev);
                if !input {
                    break;
                }
            }
            batch.reverse();
        }
        let Some(ev) = batch.pop() else { break };
        match ev {
            net::NetEvent::Connect {
                conn,
                mut login,
                out,
            } => {
                let verified = out.auth_verified();
                if accounts.is_some() && !verified {
                    login.key = world::clean_key(&login.key);
                }
                let ckey = world::ckey(&login.key);
                if !verified && !accounts::valid_token(&login.token) {
                    let _ = out.send(
                        serde_json::json!({"t":"denied","reason":"invalid_login"}).to_string(),
                    );
                    let _ = out.send(net::CLOSE.to_owned());
                    continue;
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
                        || auth::http_service().is_some_and(|a| a.owns_ckey(&ckey)))
                {
                    let _ =
                        out.send(serde_json::json!({"t":"denied","reason":"taken"}).to_string());
                    let _ = out.send(net::CLOSE.to_owned());
                    continue;
                }
                login.prepare_identity();
                pending.insert(conn, (login, out, ckey, local));
                vm.check_admission(conn, &pending[&conn].0, tx.clone());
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
            }
            net::NetEvent::Admission { conn, denial } => {
                // A sleeping IsBanned can finish after the socket has closed.
                let Some((login, out, ckey, local)) = pending.remove(&conn) else {
                    continue;
                };
                if let Some(message) = denial {
                    let _ = out.send(
                        serde_json::json!({"t":"denied","reason":"world_ban","message":message})
                            .to_string(),
                    );
                    let _ = out.send(net::CLOSE.to_owned());
                    continue;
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
                                let _ = out.send(net::CLOSE.to_string());
                                continue;
                            }
                            Ok(accounts::Claim::Taken) if local => {}
                            Ok(accounts::Claim::Taken) => {
                                let _ = out.send(
                                    serde_json::json!({ "t": "denied", "reason": "taken" })
                                        .to_string(),
                                );
                                let _ = out.send(net::CLOSE.to_string());
                                continue;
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
                    continue;
                }
                // Logging in again (a page reload) replaces the old connection, as in BYOND.
                if let Some(old) = vm.client_by_key(&login.key) {
                    if login.key.starts_with("Guest-") {
                        let _ = out.send(net::CLOSE.to_owned());
                        continue;
                    }
                    vm.send(old, serde_json::json!({ "t": "replaced" }));
                    vm.send_raw(old, net::CLOSE);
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
            }
            net::NetEvent::Input { conn, text } => {
                if let Some(c) = conns.get(&conn) {
                    vm.handle_input(*c, &text);
                }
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
            }
            net::NetEvent::Topic {
                query,
                address,
                reply,
            } => {
                if replay::is_recording() {
                    replay::record_world_topic(vm, &query.query, &address);
                }
                vm.world_topic(query, address, reply);
            }
            net::NetEvent::Mapping { cmd, reply } => {
                let mctx = mapping_context(cmd.needs_fingerprint());
                let resp = world::mapping_mode::handle_mapping_cmd(vm, mapping, conns, &mctx, cmd);
                let _ = reply.send(resp);
            }
        }
    }
}
