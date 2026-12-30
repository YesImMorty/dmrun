use crate::byond::hub;
use crate::interp::*;
use crate::value::*;
use super::keys::ckey;
use crate::net::{ByondVersion, Login, NetEvent, WsOut};
use std::{net::IpAddr, sync::mpsc::Sender};

/// A one-use decision bound to the socket and the identity seen by IsBanned.
pub(crate) struct AdmittedGuest {
    conn: u64,
    login: Login,
    version: ByondVersion,
}

/// Server authentication configuration evaluated once per login attempt.
#[derive(Clone, Debug)]
pub(crate) struct NativeAuthPolicy {
    pub authenticate: bool,
    pub world_hub: String,
    pub world_hub_password: String,
}

impl AdmittedGuest {
    pub(crate) fn address(&self) -> &str {
        &self.login.address
    }

    pub(crate) fn enter(self, vm: &mut Vm, out: WsOut) -> Option<(u64, ObjId, Option<ObjId>)> {
        let mut replaced = None;
        if let Some(old) = vm.client_by_key(&self.login.key) {
            if self.login.key.starts_with("Guest-") {
                out.close_with_reason("replaced");
                return None;
            }
            vm.send(old, serde_json::json!({ "t": "replaced" }));
            vm.close_client(old, "replaced");
            vm.disconnect(old);
            replaced = Some(old);
        }
        Some((self.conn, vm.connect_with_version(&self.login, out, self.version), replaced))
    }
}

impl Login {
    fn admission_args(&self) -> Vec<(Option<String>, Value)> {
        [&self.key[..], &self.address, &self.cid, "seeker"]
            .into_iter().map(|arg| (None, Value::str(arg))).collect()
    }

    /// Normalize once so admission and client/New see the same identity.
    pub(crate) fn prepare_identity(&mut self) {
        if self.key.is_empty() {
            self.key = format!("Guest-{}", rand::random::<u32>());
        }
        self.address = match self.address.as_str() {
            "" | "::1" => "127.0.0.1".into(),
            a => a.trim_start_matches("::ffff:").to_owned(),
        };
        if self.cid.is_empty() {
            // dmrun's existing local identifier for clients without a device ID.
            let hash = ckey(&self.key).bytes().fold(0u64, |h, b| h.wrapping_mul(31).wrapping_add(u64::from(b)));
            self.cid = (hash % 9_000_000_000 + 1_000_000_000).to_string();
        }
    }
}

/// Maximum world time (in deciseconds; 20.0 = 2.0s) to defer a client's very
/// first view frame while `/client/New()` is suspended, so an indefinite sleep
/// (e.g. an interactive modal inside `New()`) still opens cleanly.
const CLIENT_NEW_FIRST_VIEW_DEFER_DS: f32 = 20.0;

/// None allows this connection. An empty denial uses the client's default message.
fn admission_denial(result: &Value, message_fields: &[&str]) -> Option<String> {
    if !result.truthy() { return None; }
    let Value::List(list) = result else { return Some(String::new()) };
    let list = list.borrow();
    if list.assoc.get(&Value::str("Login").key()).is_some_and(|v| match v {
        Value::Text(s) => s.as_str() == "1",
        v => v.truthy(),
    }) { return None; }
    let message = message_fields.iter().find_map(|name| {
        match list.assoc.get(&Value::str(name).key()) {
            Some(Value::Text(s)) if !s.is_empty() => Some(s.as_str().to_owned()),
            _ => None,
        }
    });
    Some(message.unwrap_or_default())
}

impl Vm {
    // -----------------------------------------------------------------------
    // Clients

    /// The disconnected mob eligible to return to this admitted client.
    fn returning_mob(&self, client: ObjId) -> Option<ObjId> {
        let Value::Text(key) = self.obj(client)?.vars.get_sym(sym::CKEY)? else { return None };
        if key.is_empty() { return None; }
        self.world_by_kind[Kind::Mob as usize].iter().find(|&id| {
            self.obj(id).is_some_and(|mob| {
                matches!(mob.vars.get_sym(sym::CLIENT), None | Some(Value::Null))
                    && matches!(mob.vars.get_sym(sym::CKEY), Some(Value::Text(ckey)) if ckey.dm_eq(key))
            })
        })
    }

    pub fn client_default_new(&mut self, client: ObjId) -> RtResult<Value> {
        let mob_ty = match self.obj(self.world).and_then(|w| w.vars.get_sym(sym::MOB)) {
            Some(Value::Path(p)) => *p,
            _ => self.find_type("/mob").unwrap(),
        };
        let key = self.obj(client).unwrap().vars.get_sym(sym::KEY).cloned().unwrap_or(Value::Null);
        let ckey = self.obj(client).unwrap().vars.get_sym(sym::CKEY).cloned().unwrap_or(Value::Null);
        if let Some(mob) = self.returning_mob(client) {
            self.gc_assign_own_sym(mob, sym::CLIENT, Value::Ref(client));
            self.gc_assign_own_sym(client, sym::MOB, Value::Ref(mob));
            self.gc_assign_own_sym(client, sym::EYE, Value::Ref(mob));
            self.gc_queue_candidate(mob);
            self.call_proc(Value::Ref(mob), "Login", Vec::new(), Value::Ref(mob))?;
            return Ok(Value::Ref(mob));
        }
        let mob = self.instantiate(mob_ty)?;
        let keyed = !self.flat(&key).is_empty();
        self.gc_assign_own_sym(mob, sym::KEY, key.clone());
        self.gc_assign_own_sym(mob, sym::CKEY, ckey);
        self.gc_assign_own_sym(mob, sym::NAME, key);
        self.gc_assign_own_sym(mob, sym::CLIENT, Value::Ref(client));
        self.gc_assign_own_sym(client, sym::MOB, Value::Ref(mob));
        self.gc_assign_own_sym(client, sym::EYE, Value::Ref(mob));
        self.gc_sync_mob_key(mob, false, keyed);
        self.gc_queue_candidate(mob);
        self.call_proc(Value::Ref(mob), "New", Vec::new(), Value::Null)?;
        self.call_proc(Value::Ref(mob), "Login", Vec::new(), Value::Ref(mob))?;
        Ok(Value::Ref(mob))
    }

    pub(crate) fn client_authenticate(&mut self) -> bool {
        let Some(cty) = self.find_type("/client") else {
            return true;
        };
        let auth_sym = self.intern("authenticate");
        let (_, defaults) = self.var_inits(cty);
        defaults.get(auth_sym).is_none_or(Value::truthy)
    }

    pub(crate) fn world_string_var(&mut self, name: &str) -> String {
        if name == "hub_password" {
            return self.hub_password().runtime();
        }
        match self.get_var(&Value::Ref(self.world), name) {
            Ok(Value::Text(text)) => text.flat().to_string(),
            _ => String::new(),
        }
    }

    /// In get_var_sym's world branch: if self.sym_str(sym) == "hub_password" { return Ok(Value::str(&self.hub_password().runtime())); }
    /// Read storage directly so Hub messages can still use the publishing credential.
    pub(crate) fn hub_password(&self) -> hub::Password<'_> {
        let Some(sym) = self.sym_opt("hub_password") else { return hub::Password::Unset };
        let vars = &self.obj(self.world).expect("world").vars;
        match vars.get_sym(sym) {
            Some(Value::Text(text)) => hub::Password::Text(text.as_str()),
            _ if self.hub_password_written || vars.get_own_sym(sym).is_some() => hub::Password::Null,
            _ => hub::Password::Unset,
        }
    }

    pub(crate) fn check_native_login(
        &mut self,
        conn: u64,
        key: String,
        cid: String,
        peer: IpAddr,
        version: ByondVersion,
        reply: Sender<Result<(AdmittedGuest, NativeAuthPolicy), String>>,
    ) {
        let mut login = Login {
            key,
            locale: "en".into(),
            token: String::new(),
            cid,
            address: peer.to_string(),
            view_delta: false,
        };
        login.prepare_identity();
        let policy = NativeAuthPolicy {
            authenticate: self.client_authenticate(),
            world_hub: self.world_string_var("hub"),
            // The stock certificate verifier sends the same credential as a listing.
            world_hub_password: self.hub_password().wire(),
        };
        self.run_admission(login.admission_args(), &["message", "desc"], move |denial| {
            let decision = match denial {
                Some(message) => Err(message),
                None => Ok((AdmittedGuest { conn, login, version }, policy)),
            };
            let _ = reply.send(decision);
        });
    }

    pub(crate) fn check_admission(&mut self, conn: u64, login: &Login, tx: Sender<NetEvent>) {
        self.run_admission(login.admission_args(), &["message", "desc", "reason"], move |denial| {
            let _ = tx.send(NetEvent::Admission { conn, denial });
        });
    }

    fn run_admission(&mut self, args: Vec<(Option<String>, Value)>, message_fields: &'static [&'static str], done: impl FnOnce(Option<String>) + 'static) {
        let world = Value::Ref(self.world);
        self.top_level(move |vm| {
            let denial = match vm.call_proc(world, "IsBanned", args, Value::Null) {
                Ok(result) => admission_denial(&result, message_fields),
                Err(error) => { vm.report(&error); Some(String::new()) }
            };
            done(denial);
            Ok(Value::Null)
        });
    }

    pub fn connect(&mut self, login: &Login, out: crate::net::WsOut) -> ObjId {
        self.connect_with_version(login, out, ByondVersion {
            major: dm::builtins::DM_VERSION as u32,
            build: dm::builtins::DM_BUILD as u16,
        })
    }

    /// DreamDaemon keeps client.fps as whole milliseconds per frame. Zero means the client follows the world.
    pub(crate) fn set_client_tick(&mut self, client: ObjId, name: Sym, value: &Value) {
        let n = value.as_num().unwrap_or(0.0);
        let ms = if n > 0.0 { if name == sym::FPS { 1000.0 / n } else { n * 100.0 } } else { 0.0 };
        let ms = if ms < i32::MAX as f32 { ms.trunc() } else { 0.0 };
        let fps = if ms > 0.0 { (1000.0 / ms).round() } else { 0.0 };
        let Some(o) = self.obj_mut(client) else { return };
        o.vars.insert_sym(sym::FPS, Value::Num(fps));
        o.vars.insert_sym(sym::TICK_LAG, Value::Num(ms / 100.0));
    }

    /// World tick and client frame in milliseconds.
    pub(crate) fn tick_ms(&self, client: ObjId) -> [u32; 2] {
        let world = (self.tick_lag() * 100.0).round().clamp(1.0, u32::MAX as f32) as u32;
        let lag = self.obj(client).and_then(|o| o.vars.get_sym(sym::TICK_LAG)).and_then(Value::as_num).unwrap_or(0.0);
        [world, Some((lag * 100.0).round() as u32).filter(|&ms| ms != 0).unwrap_or(world)]
    }

    fn connect_with_version(&mut self, login: &Login, out: WsOut, version: ByondVersion) -> ObjId {
        let cty = self.find_type("/client").unwrap();
        let client = self.instantiate(cty).expect("client");
        let k = login.key.as_str();
        let address = Value::str(&login.address);
        let cid = login.cid.as_str();
        let locale = login.locale.as_str();
        {
            let o = self.obj_mut(client).unwrap();
            o.vars.insert_sym(sym::KEY, Value::str(k));
            o.vars.insert_sym(sym::CKEY, Value::str(&ckey(k)));
            // What BYOND fills in for a connecting client.
            o.vars.insert_sym(sym::CONNECTION, Value::str("seeker"));
            o.vars.insert_sym(sym::ADDRESS, address);
            o.vars.insert_sym(sym::COMPUTER_ID, Value::str(cid));
            o.vars.insert_sym(sym::BYOND_VERSION, Value::Num(version.major as f32));
            o.vars.insert_sym(sym::BYOND_BUILD, Value::Num(f32::from(version.build)));
            o.vars.insert_sym(sym::GENDER, Value::str("neuter"));
            o.vars.insert_sym(sym::INACTIVITY, Value::Num(0.0));
        }
        let declared = [sym::FPS, sym::TICK_LAG].map(|s| (s, self.obj(client).and_then(|o| o.vars.get_sym(s)).cloned().unwrap_or(Value::Null)));
        let (name, value) = declared.iter().find(|(_, v)| v.as_num().is_some_and(|n| n > 0.0)).unwrap_or(&declared[0]);
        self.set_client_tick(client, *name, value);
        // client.view starts as world.view; perspective defaults to MOB_PERSPECTIVE.
        let wview = self.obj(self.world).and_then(|w| w.vars.get_sym(sym::VIEW)).cloned().unwrap_or(Value::Num(5.0));
        {
            let o = self.obj_mut(client).unwrap();
            if !matches!(o.vars.get_sym(sym::VIEW), Some(Value::Text(_)) | Some(Value::Num(_))) || matches!(o.vars.get_sym(sym::VIEW), Some(Value::Null)) {
                o.vars.insert_sym(sym::VIEW, wview);
            }
            if matches!(o.vars.get_sym(sym::PERSPECTIVE), None | Some(Value::Null)) {
                o.vars.insert_sym(sym::PERSPECTIVE, Value::Num(0.0));
            }
        }
        let native = out.is_native();
        let cache_scope = uuid::Uuid::new_v4().to_string();
        let mut last_map_format = 0;
        if !native {
            self.ext.rsc_cache.lock().unwrap().entry(cache_scope.clone()).or_default();
            let _ = out.send(serde_json::json!({"t": "world_cache_scope", "id": cache_scope}).to_string());
            let _ = out.send(serde_json::json!({"t": "clock", "wt": self.time, "tl": self.tick_lag()}).to_string());
            let map_format = self.world_map_format();
            last_map_format = map_format;
            if map_format != 0 {
                let _ = out.send(serde_json::json!({"t": "map_format", "format": map_format}).to_string());
            }
        }
        let initial_native = native.then(|| {
            crate::world::native_view::NativeView::for_compiled_package(
                self.native_compiled_resource_package(),
            )
        });
        self.clients.insert(client, ClientConn { extent_cache:Default::default(),last_input_seq:None,last_action:self.time,force_full:false, cache_scope, out, locale: locale.to_string(), last_view: String::new(), last_map_format, last_stat: String::new(), sent_verbs: Default::default(), stat_ids: Default::default(), stat_tabs: Vec::new(), delta_enabled: login.view_delta, binary_seq: 0, last_snapshot: None, spare_snapshot: None, early_observer_view_tick: None, early_observer_sent_tick: None, early_observer_view_order: None, input_observer_view_cost: None, move_trace_seq: 0, move_trace: None, client_new_pending: true, client_new_deadline: self.time + CLIENT_NEW_FIRST_VIEW_DEFER_DS, native: initial_native });
        // New sees the returning mob as usr before its parent attaches client.mob.
        self.top_level(move |vm| {
            let usr = vm.returning_mob(client).map(Value::Ref).unwrap_or(Value::Null);
            let result = vm.call_proc(Value::Ref(client), "New", Vec::new(), usr);
            if let Some(c) = vm.clients.get_mut(&client) {
                c.client_new_pending = false;
            }
            // DreamDaemon tests the attached mob when New finishes, including
            // after a sleep. Returning null still admits a client with a mob.
            if vm.client_mob(client).is_none() {
                if !native {
                    vm.send(client, serde_json::json!({"t":"denied", "reason":"client_new"}));
                }
                // Both transports report Disconnect and run the usual Del path.
                vm.close_client(client, "client_new_no_mob");
            } else if let Some(boot) = vm.clients.get(&client).and_then(|c| c.out.rejoin_from()) {
                crate::net::admission::joined_from(boot);
            }
            result
        });
        if !self.popup_menus_enabled(client) {
            self.send(client, serde_json::json!({"t":"popup_mode","enabled":false}));
        }
        self.send_verbs(client);
        if crate::replay_visual::recording(){
            let mob=self.client_mob(client);
            crate::replay_visual::event("markers",serde_json::json!({"kind":"join","label":"Join","mob_id":mob.map(|m|m.0),"vis":"public"}));
        }
        client
    }

    /// Shown on the login page: `world.name` and the number of connected players.
    pub fn server_status(&mut self) -> serde_json::Value {
        let world = Value::Ref(self.world);
        let name = match self.get_var(&world, "name") {
            Ok(Value::Text(t)) => t.flat().to_string(),
            _ => String::new(),
        };
        if !self.standby_mode {
            crate::byond_native::set_world_name(&crate::text::strip_markers(&name));
        }
        // native_resources is installed after the native listener is configured.
        // The regular network status tick also catches changes made by sleeping DM procs.
        if !self.standby_mode && self.ext.native_resources.is_some() {
            let hub_path = self.world_string_var("hub");
            let visible = self.get_var(&world, "visibility").is_ok_and(|v| v.truthy());
            let publish = visible && !hub_path.is_empty() && crate::net::admission::can_advertise();
            hub::update(publish.then(|| {
                let password = self.hub_password().wire();
                hub::Listing {
                    hub: hub_path, password, name: crate::text::strip_markers(&name).to_string(),
                    status: self.world_string_var("status"),
                    port: self.ext.world_port, players: self.clients.len() as u32,
                    version: self.get_var(&world, "version").ok().and_then(|v| v.as_num()).unwrap_or_default() as u32,
                    game_state: self.get_var(&world, "game_state").ok().and_then(|v| v.as_num()).unwrap_or_default() as u32,
                }
            }));
        }
        serde_json::json!({
            "name": crate::text::strip_markers(&name),
            "players": self.clients.len(),
            "boot": crate::BOOT_TIME.load(std::sync::atomic::Ordering::Acquire),
            "warm_standby": crate::standby::status_json(),
        })
    }

    /// The connected client for this key, compared as a ckey.
    pub fn client_by_key(&self, key: &str) -> Option<ObjId> {
        let want = ckey(key);
        if want.is_empty() {
            return None;
        }
        self.clients.keys().copied().find(|c| {
            self.obj(*c).and_then(|o| o.vars.get_sym(sym::CKEY)).is_some_and(|k| *self.flat(k) == *want)
        })
    }

    pub fn disconnect(&mut self, client: ObjId) {
        self.top_level(move |vm| {
            vm.delete(client)?;
            Ok(Value::Null)
        });
        // If client/Del() suspended before calling ..(), detach the dead
        // transport/mob immediately so stale sockets and client_by_key lookups
        // never linger across ticks while Del() finishes asynchronously.
        if self.clients.contains_key(&client) {
            self.detach_client(client);
        }
    }

    /// Disconnect a client while destroying its mob inside `del()`. Uses
    /// `run_task` directly instead of `top_level` so the caller's instruction
    /// budget is preserved and GC does not run mid-statement.
    pub(crate) fn disconnect_in_del(&mut self, client: ObjId) {
        let saved_budget = self.budget;
        let result = self.run_task(move |vm| {
            vm.delete(client)?;
            Ok(Value::Null)
        });
        self.budget = saved_budget;
        if let Some(Err(e)) = result {
            self.report(&e);
        }
        if self.clients.contains_key(&client) {
            self.detach_client(client);
        }
    }

    /// Deleting a client again in its own Del(), or its mob, does not run Del() twice
    pub(crate) fn call_client_del(&mut self, client: ObjId) -> RtResult<Value> {
        if self.deleting_clients.contains(&client) {
            return Ok(Value::Null);
        }
        struct ClientDelGuard(*mut Vm, ObjId);
        impl Drop for ClientDelGuard {
            fn drop(&mut self) {
                unsafe {
                    (*self.0).deleting_clients.retain(|&c| c != self.1);
                }
            }
        }
        self.deleting_clients.push(client);
        let _guard = ClientDelGuard(self, client);
        let usr = self.client_mob(client).map(Value::Ref).unwrap_or(Value::Null);
        self.call_proc(Value::Ref(client), "Del", Vec::new(), usr)
    }

    pub(crate) fn close_client(&self, client: ObjId, reason: &'static str) {
        if let Some(c) = self.clients.get(&client) {
            c.out.close_with_reason(reason);
        }
    }

    pub(crate) fn detach_client(&mut self, client: ObjId) {
        let mob = self.client_mob(client).filter(|&m| self.mob_client(m) == Some(client));
        let Some(connection) = self.clients.remove(&client) else { return };
        if connection.native.is_some() && !self.clients.values().any(|c| c.native.is_some()) {
            self.caches.native_mirror.clear();
            Changed::stop();
        }
        self.cancel_client_prompts(client);
        self.ext.rsc_cache.lock().unwrap().remove(&connection.cache_scope);
        connection.out.close_with_reason("dm_delete_client");
        if let Some(m) = mob {
            self.clear_player_step(m);
            self.gc_assign_own_sym(m, sym::CLIENT, Value::Null);
            self.gc_queue_candidate(m);
            self.top_level(move |vm| vm.call_proc(Value::Ref(m), "Logout", Vec::new(), Value::Ref(m)));
        }
        if let Some((a, b, c)) = self.mouse_down.remove(&client) {
            self.gc_release(&a);
            self.gc_release(&b);
            self.gc_release(&c);
        }
    }

    /// BYOND allows at most one mob to hold a given non-empty `ckey` at a time,
    /// even when no `/client` is connected. Clear `key`/`ckey` and release the
    /// keyed-mob GC root from any other disconnected mob holding `want_ckey`.
    fn clear_other_disconnected_keyed_mobs(&mut self, keep: ObjId, want_ckey: &str) {
        if want_ckey.is_empty() {
            return;
        }
        let want_lower = want_ckey.to_lowercase();
        let stale: Vec<ObjId> = self.world_by_kind[Kind::Mob as usize]
            .iter()
            .filter(|&other| {
                other != keep
                    && self.obj(other).is_some_and(|mob| {
                        matches!(mob.vars.get_sym(sym::CLIENT), None | Some(Value::Null))
                            && matches!(
                                mob.vars.get_sym(sym::CKEY),
                                Some(Value::Text(ck)) if ck.flat().to_lowercase() == want_lower
                            )
                    })
            })
            .collect();
        for other in stale {
            let old_keyed = self.obj(other).is_some_and(|o| {
                o.kind == Kind::Mob
                    && o.vars
                        .get_sym(sym::KEY)
                        .is_some_and(|key| matches!(key, Value::Text(text) if !text.flat().is_empty()))
            });
            self.gc_assign_own_sym(other, sym::KEY, Value::Null);
            self.gc_assign_own_sym(other, sym::CKEY, Value::Null);
            self.gc_sync_mob_key(other, old_keyed, false);
            self.gc_queue_candidate(other);
        }
    }

    /// BYOND's player transfer: the client moves to another mob, the old mob
    /// gets Logout() and the new one Login().
    pub fn transfer_client(&mut self, id: ObjId, name: &str, v: Value) -> RtResult<()> {
        self.gc_queue_candidate(id);
        let (client, new_mob) = if self.obj(id).unwrap().kind == Kind::Client {
            (Some(id), v.as_ref())
        } else {
            // M.key = "x": the client whose ckey matches, if one is connected.
            // key and ckey stay linked: either sets both, "" or null clears both.
            // Another mob holding this ckey loses it even when offline.
            let text = match &v {
                Value::Null => String::new(),
                v => self.flat(v).to_string(),
            };
            let want = ckey(&text);
            let c = self.clients.keys().copied().find(|c| {
                self.obj(*c).and_then(|o| o.vars.get_sym(sym::CKEY)).is_some_and(|k| self.flat(k).to_lowercase() == want)
            });
            if !want.is_empty() {
                self.clear_other_disconnected_keyed_mobs(id, &want);
            }
            let (key, ck) = if want.is_empty() && text.trim().is_empty() { (Value::Null, Value::Null) } else { (Value::str(&text), Value::str(&want)) };
            let old_keyed = self.obj(id).and_then(|o| o.vars.get_sym(sym::KEY)).is_some_and(|key| matches!(key, Value::Text(text) if !text.flat().is_empty()));
            let new_keyed = matches!(&key, Value::Text(text) if !text.flat().is_empty());
            self.gc_assign_own_sym(id, sym::KEY, key);
            self.gc_assign_own_sym(id, sym::CKEY, ck);
            self.gc_sync_mob_key(id, old_keyed, new_keyed);
            (c.filter(|_| !want.is_empty()), Some(id))
        };
        let Some(client) = client else { return Ok(()) };
        let old = self.client_mob(client);
        let linked_old = old.filter(|&m| self.mob_client(m) == Some(client));
        let Some(new_mob) = new_mob else {
            // `client.mob = null` logs the player out, but client.mob still reads the old mob
            let Some(old) = linked_old.filter(|_| matches!(v, Value::Null)) else { return Ok(()) };
            self.unlink_mob(old);
            self.gc_queue_candidate(old);
            return self.call_proc(Value::Ref(old), "Logout", Vec::new(), Value::Ref(old)).map(|_| ());
        };
        if crate::interp::trace_write_active() {
            eprintln!("[transfer] client#{} from {:?} to #{} via {name}", client.0, old.map(|o| o.0), new_mob.0);
        }
        if old == Some(new_mob) && linked_old == Some(new_mob) {
            return Ok(());
        }
        let old = linked_old.filter(|&old| old != new_mob);
        let key = self.obj(client).and_then(|c| c.vars.get_sym(sym::KEY)).cloned().unwrap_or(Value::Null);
        let ckey = self.obj(client).and_then(|c| c.vars.get_sym(sym::CKEY)).cloned().unwrap_or(Value::Null);
        if let Value::Text(ck) = &ckey {
            let ck_flat = ck.flat().to_string();
            if !ck_flat.is_empty() {
                self.clear_other_disconnected_keyed_mobs(new_mob, &ck_flat);
            }
        }
        if let Some(old) = old {
            self.unlink_mob(old);
        }
        self.clear_player_step(new_mob);
        // Another mob that held this key loses it.
        {
            let new_keyed = self.obj(new_mob).is_some_and(|o| o.kind == Kind::Mob && o.vars.get_sym(sym::KEY).is_some_and(|key| matches!(key, Value::Text(text) if !text.flat().is_empty())));
            let has_key = matches!(&key, Value::Text(text) if !text.flat().is_empty());
            self.gc_assign_own_sym(new_mob, sym::CLIENT, Value::Ref(client));
            self.gc_assign_own_sym(new_mob, sym::KEY, key);
            self.gc_assign_own_sym(new_mob, sym::CKEY, ckey);
            self.gc_sync_mob_key(new_mob, new_keyed, has_key);
        }
        self.gc_assign_own_sym(client, sym::MOB, Value::Ref(new_mob));
        self.gc_assign_own_sym(client, sym::EYE, Value::Ref(new_mob));
        if let Some(old) = old {
            self.call_proc(Value::Ref(old), "Logout", Vec::new(), Value::Ref(old))?;
        }
        self.call_proc(Value::Ref(new_mob), "Login", Vec::new(), Value::Ref(new_mob))?;
        if let Some(c) = self.clients.get_mut(&client) {
            c.last_view.clear();
            if let Some(native) = &mut c.native { native.forget_reach(); }
            c.last_snapshot = None;
            c.spare_snapshot = None;
        }
        self.send_verbs(client);
        self.gc_queue_candidate(new_mob);
        if let Some(old) = old {
            self.gc_queue_candidate(old);
        }
        Ok(())
    }

    pub(crate) fn unlink_mob(&mut self, mob: ObjId) {
        self.clear_player_step(mob);
        let keyed = self.obj(mob).is_some_and(|o| o.kind == Kind::Mob && o.vars.get_sym(sym::KEY).is_some_and(|key| matches!(key, Value::Text(text) if !text.is_empty())));
        self.gc_assign_own_sym(mob, sym::CLIENT, Value::Null);
        self.gc_assign_own_sym(mob, sym::KEY, Value::Null);
        self.gc_assign_own_sym(mob, sym::CKEY, Value::Null);
        self.gc_sync_mob_key(mob, keyed, false);
    }

    /// Objects in client.screen (HUD).
    pub(super) fn client_screen(&self, client: ObjId) -> Vec<ObjId> {
        match self.obj(client).and_then(|c| c.vars.get_sym(sym::SCREEN)) {
            Some(Value::List(l)) => l.borrow().items.iter().filter_map(|v| v.as_ref()).filter(|id| self.obj(*id).is_some()).collect(),
            _ => Vec::new(),
        }
    }

    pub(crate) fn client_mob(&self, client: ObjId) -> Option<ObjId> {
        self.obj(client).and_then(|c| c.vars.get_sym(sym::MOB)).and_then(|v| v.as_ref()).filter(|m| self.obj(*m).is_some())
    }

    /// The connected client playing this mob
    pub(crate) fn mob_client(&self, mob: ObjId) -> Option<ObjId> {
        let mob = self.obj(mob).filter(|o| o.kind == Kind::Mob)?;
        mob.vars.get_sym(sym::CLIENT).and_then(|v| v.as_ref()).filter(|c| self.clients.contains_key(c))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_new_receives_the_disconnected_keyed_mob() {
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/native/client-new/room.dme");
        let (ctx, tree, _) = crate::load(&fixture, false, None).unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        // Exercise the post-admission session with the same test identity each time.
        let login = Login {
            key: "Guest-101".into(), locale: "en".into(), token: String::new(),
            cid: String::new(), address: "127.0.0.1".into(), view_delta: false,
        };
        let connect = |vm: &mut Vm| {
            let (tx, _rx) = std::sync::mpsc::channel();
            let client = Value::Ref(vm.connect(&login, WsOut::from_native_channel(tx)));
            assert!(matches!(vm.get_var(&client, "entry_mob").unwrap(), Value::Null));
            client
        };
        let first = connect(&mut vm);
        let body = vm.client_mob(first.as_ref().unwrap()).unwrap();
        assert!(matches!(vm.get_var(&first, "entry_usr").unwrap(), Value::Null));
        assert_eq!(vm.get_var(&first, "parent_result").unwrap().as_ref(), Some(body));
        vm.disconnect(first.as_ref().unwrap());

        let second = connect(&mut vm);
        assert_eq!(vm.get_var(&second, "entry_usr").unwrap().as_ref(), Some(body));
        assert_eq!(vm.get_var(&second, "parent_result").unwrap().as_ref(), Some(body));
        let ghost = vm.client_mob(second.as_ref().unwrap()).unwrap();
        assert_ne!(ghost, body);
        vm.disconnect(second.as_ref().unwrap());

        let third = connect(&mut vm);
        assert_eq!(vm.get_var(&third, "entry_usr").unwrap().as_ref(), Some(ghost));
        assert_eq!(vm.get_var(&third, "parent_result").unwrap().as_ref(), Some(ghost));
        assert_eq!(vm.client_mob(third.as_ref().unwrap()), Some(ghost));
    }

    #[test]
    fn offline_key_transfer_clears_previous_mob_and_redirects_reconnect() {
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/native/client-new/room.dme");
        let (ctx, tree, _) = crate::load(&fixture, false, None).unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        let login = Login {
            key: "Confront".into(), locale: "en".into(), token: String::new(),
            cid: String::new(), address: "127.0.0.1".into(), view_delta: false,
        };
        let connect = |vm: &mut Vm| {
            let (tx, _rx) = std::sync::mpsc::channel();
            vm.connect(&login, WsOut::from_native_channel(tx))
        };

        // 1. Connect, get initial mob, then disconnect (leaving mob offline with key="Confront").
        let first_client = connect(&mut vm);
        let old_mob = vm.client_mob(first_client).unwrap();
        vm.disconnect(first_client);
        let old_ckey = vm.get_var(&Value::Ref(old_mob), "ckey").unwrap();
        assert_eq!(vm.flat(&old_ckey).as_ref(), "confront");

        // 2. While offline, transfer key to a brand-new mob (exact ssd.dm send_to_lobby() pattern).
        let mob_ty = vm.find_type("/mob").unwrap();
        let lobby_mob = vm.instantiate(mob_ty).unwrap();
        vm.transfer_client(lobby_mob, "key", Value::str("Confront")).unwrap();

        // Previous offline mob must immediately lose key/ckey (allowing GC and preventing nullspace traps).
        assert!(matches!(vm.get_var(&Value::Ref(old_mob), "key").unwrap(), Value::Null));
        assert!(matches!(vm.get_var(&Value::Ref(old_mob), "ckey").unwrap(), Value::Null));
        let new_key = vm.get_var(&Value::Ref(lobby_mob), "key").unwrap();
        let new_ckey = vm.get_var(&Value::Ref(lobby_mob), "ckey").unwrap();
        assert_eq!(vm.flat(&new_key).as_ref(), "Confront");
        assert_eq!(vm.flat(&new_ckey).as_ref(), "confront");

        // 3. Even if old_mob is still alive in nullspace, reconnecting client must attach to lobby_mob.
        let second_client = connect(&mut vm);
        assert_eq!(vm.get_var(&Value::Ref(second_client), "entry_usr").unwrap().as_ref(), Some(lobby_mob));
        assert_eq!(vm.get_var(&Value::Ref(second_client), "parent_result").unwrap().as_ref(), Some(lobby_mob));
    }

    #[test]
    fn world_map_format_sent_on_connect_for_side_map() {
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/native/client-new/room.dme");
        let (ctx, tree, _) = crate::load(&fixture, false, None).unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        let login = Login {
            key: "MapFmtTester".into(), locale: "en".into(), token: String::new(),
            cid: String::new(), address: "127.0.0.1".into(), view_delta: false,
        };

        // Default TOPDOWN_MAP (0): world_map_format() is 0 and connect does not emit map_format.
        assert_eq!(vm.world_map_format(), 0);
        let (tx0, rx0) = std::sync::mpsc::channel();
        let c0 = vm.connect(&login, WsOut::from_channel(tx0));
        let msgs0: Vec<String> = rx0.try_iter().collect();
        assert!(
            !msgs0.iter().any(|m| m.contains("\"t\":\"map_format\"")),
            "default TOPDOWN_MAP should not emit redundant map_format packet"
        );
        vm.disconnect(c0);

        // SIDE_MAP (2): world_map_format() returns 2 and connect sends {"t":"map_format","format":2}.
        vm.gc_assign_own_sym(vm.world, sym::MAP_FORMAT, Value::Num(2.0));
        assert_eq!(vm.world_map_format(), 2);
        let (tx2, rx2) = std::sync::mpsc::channel();
        let c2 = vm.connect(&login, WsOut::from_channel(tx2));
        let msgs2: Vec<String> = rx2.try_iter().collect();
        assert!(
            msgs2.iter().any(|m| {
                serde_json::from_str::<serde_json::Value>(m)
                    .ok()
                    .is_some_and(|v| v["t"] == "map_format" && v["format"] == 2)
            }),
            "SIDE_MAP world must send {{\"t\":\"map_format\",\"format\":2}} on connect, got: {msgs2:?}"
        );

        // Runtime world.map_format mutation must sync on the next send_views() pass.
        vm.gc_assign_own_sym(vm.world, sym::MAP_FORMAT, Value::Num(0.0));
        vm.send_views();
        let msgs_back: Vec<String> = rx2.try_iter().collect();
        assert!(
            msgs_back.iter().any(|m| {
                serde_json::from_str::<serde_json::Value>(m)
                    .ok()
                    .is_some_and(|v| v["t"] == "map_format" && v["format"] == 0)
            }),
            "runtime change back to TOPDOWN_MAP must emit map_format=0, got: {msgs_back:?}"
        );
        vm.gc_assign_own_sym(vm.world, sym::MAP_FORMAT, Value::Num(2.0));
        vm.send_views();
        let msgs_side: Vec<String> = rx2.try_iter().collect();
        assert!(
            msgs_side.iter().any(|m| {
                serde_json::from_str::<serde_json::Value>(m)
                    .ok()
                    .is_some_and(|v| v["t"] == "map_format" && v["format"] == 2)
            }),
            "runtime change to SIDE_MAP must emit map_format=2, got: {msgs_side:?}"
        );
        vm.disconnect(c2);
    }

    #[test]
    fn a_deleted_mob_disconnects_its_client() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("world.dme");
        std::fs::write(&dme, r#"
/client/Del()
    world.log << "client Del, mob [isnull(mob) ? "null" : mob.name], usr [isnull(usr) ? "null" : usr.name]"
    if(mob && mob.name == "leaving")
        var/mob/M = mob
        del(M)
        del(src)
    ..()
/mob/Login()
    world.log << "Login [name]"
/mob/Logout()
    world.log << "Logout [name], client [isnull(client) ? "null" : "set"]"
/mob/Del()
    world.log << "Del [name], client [isnull(client) ? "null" : "set"]"
    if(name == "swapped")
        client.mob = new /mob/fresh
    ..()
/mob/fresh/name = "fresh"
/world/proc/play(client/C, scene)
    C.mob.name = scene
    var/mob/M = C.mob
    switch(scene)
        if("deleted", "swapped")
            del(M)
        if("through client")
            del(C.mob)
            world.log << "client [isnull(C) ? "gone" : "stays"], mob [isnull(M) ? "null" : M.name]"
            C.mob = new /mob/fresh
        if("logged out")
            C.mob = null
            world.log << "client.mob [C.mob], client [isnull(M.client) ? "null" : "set"]"
            C.mob = M
        if("leaving")
            del(C)
    world.log << "client [isnull(C) ? "gone" : "stays"]"
"#).unwrap();
        let login = Login {
            key: "Alice".into(), locale: "en".into(), token: String::new(),
            cid: String::new(), address: "127.0.0.1".into(), view_delta: false,
        };
        for compiled in [false, true] {
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.headless = true;
            vm.vm_enabled = compiled;
            vm.gc_verify_override = Some((1, true));
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();
            let mut play = |scene: &'static str| {
                let (tx, rx) = std::sync::mpsc::channel();
                let client = vm.connect(&login, WsOut::from_channel(tx));
                vm.log_sink = Some(Default::default());
                vm.top_level(move |vm| {
                    let args = vec![(None, Value::Ref(client)), (None, Value::str(scene))];
                    vm.call_proc(Value::Ref(vm.world), "play", args, Value::Null)
                });
                let connected = vm.clients.contains_key(&client);
                assert_eq!(connected, vm.obj(client).is_some(), "{scene}");
                let log = vm.log_sink.take().unwrap().into_inner();
                let closed = rx.try_iter().filter(|message| message == crate::net::CLOSE).count();
                assert_eq!(closed, usize::from(!connected), "{scene}");
                if connected {
                    vm.disconnect(client);
                }
                log
            };
            assert_eq!(play("deleted"), ["Del deleted, client set", "client Del, mob null, usr null", "client gone"]);
            assert_eq!(play("swapped"), ["Del swapped, client set", "Logout swapped, client null", "Login fresh", "client stays"]);
            assert_eq!(play("through client"), [
                "Logout through client, client null", "Del through client, client null",
                "client stays, mob null", "Login fresh", "client stays",
            ]);
            assert_eq!(play("logged out"), [
                "Logout logged out, client null", "client.mob the logged out, client null", "Login logged out", "client stays",
            ]);
            assert_eq!(play("leaving"), ["client Del, mob leaving, usr leaving", "Del leaving, client set", "client gone"]);
        }
    }

    #[test]
    fn transfer_client_respects_mob_ownership_after_null_logout() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("ownership.dme");
        std::fs::write(&dme, r#"
/mob/Login()
    world.log << "Login [name] by [client.key]"
/mob/Logout()
    world.log << "Logout [name]"
/mob/Del()
    world.log << "Del [name]"
    ..()
/mob/fresh/name = "M2"

/world/proc/double_null(client/C)
    C.mob.name = "M1"
    C.mob = null
    C.mob = null

/world/proc/null_then_m2(client/C)
    C.mob.name = "M1"
    C.mob = null
    C.mob = new /mob/fresh

/world/proc/null_then_del_cmob(client/C)
    C.mob.name = "M1"
    C.mob = null
    del(C.mob)
    world.log << "client [isnull(C) ? "gone" : "stays"]"

/world/proc/no_hijack_other_client(client/C1, client/C2)
    var/mob/M1 = C1.mob
    M1.name = "M1"
    C2.mob.name = "M2_orig"
    C1.mob = null
    C2.mob = M1
    var/mob/M3 = new /mob/fresh
    M3.name = "M3"
    C1.mob = M3
    world.log << "C2.mob=[C2.mob.name] M1.client=[M1.client ? M1.client.key : "null"] C1.mob=[C1.mob.name]"
"#).unwrap();
        let alice = Login {
            key: "Alice".into(), locale: "en".into(), token: String::new(),
            cid: String::new(), address: "127.0.0.1".into(), view_delta: false,
        };
        let bob = Login {
            key: "Bob".into(), locale: "en".into(), token: String::new(),
            cid: String::new(), address: "127.0.0.1".into(), view_delta: false,
        };
        for compiled in [false, true] {
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.headless = true;
            vm.vm_enabled = compiled;
            vm.gc_verify_override = Some((1, true));
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();

            // 1. C.mob = null; C.mob = null -> single Logout
            let (tx, _rx) = std::sync::mpsc::channel();
            let c = vm.connect(&alice, WsOut::from_channel(tx));
            vm.log_sink = Some(Default::default());
            vm.top_level(move |vm| vm.call_proc(Value::Ref(vm.world), "double_null", vec![(None, Value::Ref(c))], Value::Null));
            assert_eq!(vm.log_sink.take().unwrap().into_inner(), ["Logout M1"]);
            vm.disconnect(c);

            // 2. C.mob = null; C.mob = M2 -> single Logout, M2.Login
            let (tx, _rx) = std::sync::mpsc::channel();
            let c = vm.connect(&alice, WsOut::from_channel(tx));
            vm.log_sink = Some(Default::default());
            vm.top_level(move |vm| vm.call_proc(Value::Ref(vm.world), "null_then_m2", vec![(None, Value::Ref(c))], Value::Null));
            assert_eq!(vm.log_sink.take().unwrap().into_inner(), ["Logout M1", "Login M2 by Alice", "Del M1"]);
            vm.disconnect(c);

            // 3. C.mob = null; del(C.mob) -> single Logout, Del, client stays
            let (tx, _rx) = std::sync::mpsc::channel();
            let c = vm.connect(&alice, WsOut::from_channel(tx));
            vm.log_sink = Some(Default::default());
            vm.top_level(move |vm| vm.call_proc(Value::Ref(vm.world), "null_then_del_cmob", vec![(None, Value::Ref(c))], Value::Null));
            assert_eq!(vm.log_sink.take().unwrap().into_inner(), ["Logout M1", "Del M1", "client stays"]);
            assert!(vm.clients.contains_key(&c));
            vm.disconnect(c);

            // 4. C1.mob = null; C2.mob = M1; C1.mob = M3 -> C2 keeps M1, M1.Logout NOT called twice
            let (tx1, _rx1) = std::sync::mpsc::channel();
            let (tx2, _rx2) = std::sync::mpsc::channel();
            let c1 = vm.connect(&alice, WsOut::from_channel(tx1));
            let c2 = vm.connect(&bob, WsOut::from_channel(tx2));
            vm.log_sink = Some(Default::default());
            vm.top_level(move |vm| {
                vm.call_proc(Value::Ref(vm.world), "no_hijack_other_client", vec![(None, Value::Ref(c1)), (None, Value::Ref(c2))], Value::Null)
            });
            assert_eq!(
                vm.log_sink.take().unwrap().into_inner(),
                [
                    "Logout M1",
                    "Logout M2_orig",
                    "Login M1 by Bob",
                    "Del M2_orig",
                    "Login M3 by Alice",
                    "C2.mob=M1 M1.client=Bob C1.mob=M3",
                ]
            );
            vm.disconnect(c1);
            vm.disconnect(c2);
        }
    }

    #[test]
    fn a_deleted_container_disconnects_contained_mob_client() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("container_mob.dme");
        std::fs::write(&dme, r#"
/obj/box
    name = "box"
    Del()
        world.log << "Del box"
        ..()
/mob/Del()
    world.log << "Del mob [name], loc [isnull(loc) ? "null" : loc.name], client [isnull(client) ? "null" : "set"]"
    ..()
/client/Del()
    world.log << "client Del, mob [isnull(mob) ? "null" : mob.name]"
    ..()
/world/proc/delete_box(client/C)
    C.mob.name = "passenger"
    var/obj/box/B = new
    var/mob/M = C.mob
    M.loc = B
    del(B)
    world.log << "after del box: client=[isnull(C) ? "gone" : "stays"] mob=[isnull(M) ? "gone" : "stays"]"
"#).unwrap();
        let login = Login {
            key: "Alice".into(), locale: "en".into(), token: String::new(),
            cid: String::new(), address: "127.0.0.1".into(), view_delta: false,
        };
        for compiled in [false, true] {
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.headless = true;
            vm.vm_enabled = compiled;
            vm.gc_verify_override = Some((1, true));
            vm.log_sink = Some(Default::default());
            vm.boot(&[]).unwrap();

            let (tx, rx) = std::sync::mpsc::channel();
            let client = vm.connect(&login, WsOut::from_channel(tx));
            vm.log_sink = Some(Default::default());
            let budget_preserved = std::rc::Rc::new(std::cell::Cell::new(false));
            let bp = budget_preserved.clone();
            vm.top_level(move |vm| {
                vm.budget = 777;
                let res = vm.call_proc(Value::Ref(vm.world), "delete_box", vec![(None, Value::Ref(client))], Value::Null);
                bp.set(vm.budget >= 777);
                res
            });
            assert!(budget_preserved.get(), "disconnect_in_del must preserve caller budget (compiled={compiled})");
            assert!(!vm.clients.contains_key(&client), "client should be disconnected (compiled={compiled})");
            assert!(vm.obj(client).is_none(), "client obj should be deleted (compiled={compiled})");
            let closed = rx.try_iter().filter(|m| m == crate::net::CLOSE).count();
            assert_eq!(closed, 1, "transport must close once (compiled={compiled})");
            assert_eq!(
                vm.log_sink.take().unwrap().into_inner(),
                [
                    "Del box",
                    "Del mob passenger, loc null, client set",
                    "client Del, mob null",
                    "after del box: client=gone mob=gone",
                ]
            );
        }
    }

    #[test]
    fn new_client_defaults_dir_to_north() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("world.dme");
        std::fs::write(&dme, r#"
/client/New()
    world.log << "client dir=[dir] initial=[initial(dir)]"
    ..()
"#).unwrap();
        let login = Login {
            key: "NorthCheck".into(), locale: "en".into(), token: String::new(),
            cid: String::new(), address: "127.0.0.1".into(), view_delta: false,
        };
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.headless = true;
        vm.log_sink = Some(Default::default());
        vm.boot(&[]).unwrap();
        let (tx, _rx) = std::sync::mpsc::channel();
        let client = vm.connect(&login, WsOut::from_channel(tx));
        assert_eq!(vm.get_var(&Value::Ref(client), "dir").unwrap().as_num(), Some(1.0));
        assert_eq!(vm.log_sink.take().unwrap().into_inner(), ["client dir=1 initial=1"]);
    }

    fn drain_json_views(rx: &std::sync::mpsc::Receiver<String>) -> Vec<serde_json::Value> {
        rx.try_iter()
            .filter_map(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
            .filter(|v| matches!(v["t"].as_str(), Some("view" | "view_delta")))
            .collect()
    }

    #[test]
    fn sync_client_new_sends_first_view_immediately_with_configured_view() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("sync_view.dme");
        std::fs::write(&dme, r#"
/world
    maxx = 25
    maxy = 25
    maxz = 1
    view = 5
/obj/hud
    name = "status_hud"
    screen_loc = "1,1"
    maptext = "HUD"
    mouse_opacity = 2
/obj/cam
    name = "camera_eye"
/world/New()
    ..()
    new /obj/cam(locate(15, 15, 1))
/mob/Login()
    ..()
    loc = locate(10, 10, 1)
/client/New()
    ..()
    view = "19x15"
    screen += new /obj/hud
    eye = locate(/obj/cam)
"#).unwrap();
        let login = Login {
            key: "SyncViewer".into(), locale: "en".into(), token: String::new(),
            cid: String::new(), address: "127.0.0.1".into(), view_delta: false,
        };
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        let (tx, rx) = std::sync::mpsc::channel();
        let client = vm.connect(&login, WsOut::from_channel(tx));
        assert!(!vm.clients[&client].client_new_pending, "sync /client/New() must clear deferral before connect() returns");

        vm.send_views();
        let views = drain_json_views(&rx);
        assert_eq!(views.len(), 1, "expected immediate first view on send_views()");
        assert_eq!(views[0]["t"], "view");
        assert_eq!(views[0]["rx"], 9);
        assert_eq!(views[0]["ry"], 7);
        assert_eq!(views[0]["cx"], 15);
        assert_eq!(views[0]["cy"], 15);
        assert!(!views[0]["screen"].as_array().unwrap().is_empty(), "expected configured screen HUD on first view");
    }

    #[test]
    fn sleeping_client_new_defers_first_view_until_configured() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("sleep_view.dme");
        std::fs::write(&dme, r#"
/world
    maxx = 25
    maxy = 25
    maxz = 1
    fps = 10
    view = 5
/obj/hud
    name = "prefs_hud"
    screen_loc = "1,1"
    maptext = "HUD"
    mouse_opacity = 2
/mob/Login()
    ..()
    loc = locate(12, 12, 1)
/client/New()
    ..()
    sleep(1)
    view = "19x15"
    screen += new /obj/hud
"#).unwrap();
        for compiled in [false, true] {
            for view_delta in [false, true] {
                let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
                let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
                vm.headless = true;
                vm.vm_enabled = compiled;
                vm.boot(&[]).unwrap();

                let login = Login {
                    key: "SleepViewer".into(), locale: "en".into(), token: String::new(),
                    cid: String::new(), address: "127.0.0.1".into(), view_delta,
                };
                let (tx, rx) = std::sync::mpsc::channel();
                let client = vm.connect(&login, WsOut::from_channel(tx));
                assert!(vm.clients[&client].client_new_pending, "compiled={compiled} delta={view_delta}");

                // Direct send_views() and the tick while New() is still sleeping must NOT emit a premature default view.
                vm.send_views();
                assert!(drain_json_views(&rx).is_empty(), "no premature view before first tick (compiled={compiled} delta={view_delta})");
                vm.tick();
                assert!(vm.clients[&client].client_new_pending, "still sleeping after tick 1");
                assert!(drain_json_views(&rx).is_empty(), "no premature default-view flash while New() sleeps (compiled={compiled} delta={view_delta})");

                // Next tick resumes sleep(1), finishes New(), and emits the VERY FIRST view with 19x15 + HUD.
                vm.tick();
                assert!(!vm.clients[&client].client_new_pending, "deferral must clear when New() finishes");
                let views = drain_json_views(&rx);
                assert_eq!(views.len(), 1, "expected exactly one first view after New() completes (compiled={compiled} delta={view_delta})");
                assert_eq!(views[0]["t"], "view");
                assert_eq!(views[0]["rx"], 9);
                assert_eq!(views[0]["ry"], 7);
                assert!(!views[0]["screen"].as_array().unwrap().is_empty(), "expected HUD on first view");
            }
        }

        // Native clients must also defer their first view until sleeping /client/New() finishes.
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();
        let login = Login {
            key: "NativeSleeper".into(), locale: "en".into(), token: String::new(),
            cid: String::new(), address: "127.0.0.1".into(), view_delta: false,
        };
        let (ntx, nrx) = std::sync::mpsc::channel();
        let client = vm.connect(&login, WsOut::from_native_channel(ntx));
        assert!(vm.clients[&client].client_new_pending);
        vm.tick();
        assert!(!vm.clients[&client].native.as_ref().unwrap().has_view());
        assert!(
            nrx.try_iter().all(|p| !matches!(p, crate::net::WsPayload::Native(62, _))),
            "native client must not receive premature T_VIEW_RESIZE while /client/New() sleeps"
        );
        vm.tick();
        assert!(!vm.clients[&client].client_new_pending);
        assert!(vm.clients[&client].native.as_ref().unwrap().has_view());
        let resize = nrx
            .try_iter()
            .find_map(|p| match p {
                crate::net::WsPayload::Native(62, body) => Some(body),
                _ => None,
            })
            .expect("expected native T_VIEW_RESIZE after /client/New() completes");
        let w = u16::from_le_bytes([resize[12], resize[13]]);
        let h = u16::from_le_bytes([resize[14], resize[15]]);
        assert_eq!((w, h), (19, 15), "native first T_VIEW_RESIZE must match configured 19x15 view");
    }

    #[test]
    fn reconnecting_returning_mob_with_sleeping_client_new_has_no_premature_view() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("reconnect_sleep_view.dme");
        std::fs::write(&dme, r#"
/world
    maxx = 25
    maxy = 25
    maxz = 1
    fps = 10
    view = 5
/mob/Login()
    ..()
    if(!loc)
        loc = locate(12, 12, 1)
/client/New()
    ..()
    sleep(1)
    view = "19x15"
"#).unwrap();
        let login = Login {
            key: "ReturningPlayer".into(), locale: "en".into(), token: String::new(),
            cid: String::new(), address: "127.0.0.1".into(), view_delta: false,
        };
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        // First join: complete New(), get mob placed in world, then disconnect leaving mob offline.
        let (tx1, rx1) = std::sync::mpsc::channel();
        let c1 = vm.connect(&login, WsOut::from_channel(tx1));
        vm.tick();
        vm.tick();
        let body = vm.client_mob(c1).unwrap();
        assert_eq!(drain_json_views(&rx1).len(), 1);
        vm.disconnect(c1);

        // Reconnect: ..() immediately re-attaches returning mob, then sleeps before setting view = "19x15".
        let (tx2, rx2) = std::sync::mpsc::channel();
        let c2 = vm.connect(&login, WsOut::from_channel(tx2));
        assert_eq!(vm.client_mob(c2), Some(body), "reconnect must re-attach returning mob");
        assert!(vm.clients[&c2].client_new_pending);

        // Tick while New() is sleeping must NOT emit a premature default world.view frame.
        vm.tick();
        assert!(drain_json_views(&rx2).is_empty(), "reconnecting client must not flash default world.view while New() sleeps");

        // Tick after sleep(1): VERY FIRST view sent must have configured 19x15 extent and returning mob.
        vm.tick();
        assert!(!vm.clients[&c2].client_new_pending);
        let views = drain_json_views(&rx2);
        assert_eq!(views.len(), 1);
        assert_eq!(views[0]["t"], "view");
        assert_eq!(views[0]["rx"], 9);
        assert_eq!(views[0]["ry"], 7);
        assert_eq!(views[0]["mobId"], body.0);
    }

    #[test]
    fn sleeping_client_new_unblocks_after_safety_deadline() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("deadline_sleep_view.dme");
        std::fs::write(&dme, r#"
/world
    maxx = 25
    maxy = 25
    maxz = 1
    fps = 10
    view = 5
/mob/Login()
    ..()
    loc = locate(12, 12, 1)
/client/New()
    ..()
    sleep(50)
    view = "19x15"
"#).unwrap();
        let login = Login {
            key: "LongSleeper".into(), locale: "en".into(), token: String::new(),
            cid: String::new(), address: "127.0.0.1".into(), view_delta: false,
        };
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        let (tx, rx) = std::sync::mpsc::channel();
        let client = vm.connect(&login, WsOut::from_channel(tx));
        let deadline = vm.clients[&client].client_new_deadline;
        assert!(vm.clients[&client].client_new_pending);

        // Stay deferred while world.time < safety deadline (19 ticks at 10 FPS = 19.0 ds < 20.0 ds).
        for tick in 1..20 {
            vm.tick();
            assert!(vm.time < deadline, "tick {tick}: expected vm.time={} < deadline={deadline}", vm.time);
            assert!(drain_json_views(&rx).is_empty(), "tick {tick}: must stay deferred before safety deadline");
        }

        // At 20.0 ds (deadline reached), view MUST unblock even though /client/New() is still sleeping.
        vm.tick();
        assert!(vm.time >= deadline);
        assert!(vm.clients[&client].client_new_pending, "/client/New() is still sleeping on sleep(50)");
        let unblocked = drain_json_views(&rx);
        assert_eq!(unblocked.len(), 1, "safety deadline must unblock first view");
        assert_eq!(unblocked[0]["t"], "view");
        assert_eq!(unblocked[0]["rx"], 5);
        assert_eq!(unblocked[0]["ry"], 5);

        // Once sleep(50) eventually completes, New() clears the flag and updates the view to 19x15.
        for _ in 0..32 {
            vm.tick();
        }
        assert!(!vm.clients[&client].client_new_pending);
        let later = drain_json_views(&rx);
        let last = later.last().expect("expected updated view after sleep(50) completes");
        assert_eq!(last["rx"], 9);
        assert_eq!(last["ry"], 7);
    }

    #[test]
    fn sleeping_client_new_error_still_clears_first_view_deferral() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("error_sleep_view.dme");
        std::fs::write(&dme, r#"
/world
    maxx = 25
    maxy = 25
    maxz = 1
    fps = 10
    view = 5
/mob/Login()
    ..()
    loc = locate(12, 12, 1)
/client/New()
    ..()
    sleep(1)
    view = "19x15"
    throw "prefs_failed"
"#).unwrap();
        let login = Login {
            key: "ErrViewer".into(), locale: "en".into(), token: String::new(),
            cid: String::new(), address: "127.0.0.1".into(), view_delta: false,
        };
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        let (tx, rx) = std::sync::mpsc::channel();
        let client = vm.connect(&login, WsOut::from_channel(tx));
        assert!(vm.clients[&client].client_new_pending);

        vm.tick();
        assert!(drain_json_views(&rx).is_empty(), "must still defer while sleeping");

        // Tick 2 resumes, sets view = "19x15", throws an error, and still clears client_new_pending immediately.
        vm.tick();
        assert!(!vm.clients[&client].client_new_pending);
        let views = drain_json_views(&rx);
        assert_eq!(views.len(), 1, "first view must emit immediately even when /client/New() errors");
        assert_eq!(views[0]["rx"], 9);
        assert_eq!(views[0]["ry"], 7);
    }
}
