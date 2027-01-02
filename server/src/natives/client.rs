use crate::interp::*;
use crate::value::*;
use serde_json::{Map, Value as Json};
use super::util::arg;
use super::state::Flick;

pub(crate) const MAX_CLIENT_PROMPTS: usize = 8;

const ICON_STATES_CACHE_MAX_ENTRIES: usize = 512;

struct IconStatesCache {
    epoch: u64,
    entries: crate::fast::HashMap<String, Vec<Value>>,
}

impl Default for IconStatesCache {
    fn default() -> Self {
        Self { epoch: u64::MAX, entries: crate::fast::HashMap::default() }
    }
}

thread_local! {
    static ICON_STATES_CACHE: std::cell::RefCell<IconStatesCache> =
        std::cell::RefCell::new(IconStatesCache::default());
}

pub(crate) fn input_prompt_kind(input_type: Option<dm::ast::InputType>) -> &'static str {
    use dm::ast::InputType;
    match input_type {
        Some(t) if t.contains(InputType::NUM) => "num",
        Some(t) if t.contains(InputType::MESSAGE) => "message",
        Some(t) if t.contains(InputType::SOUND) => "sound",
        Some(t) if t.contains(InputType::ICON) => "icon",
        Some(t) if t.contains(InputType::FILE) => "file",
        Some(t) if t.contains(InputType::COLOR) => "color",
        _ => "text",
    }
}

/// Strictly validate and normalize an `input() as color` reply on the server.
/// Accepts `#rrggbb` (6 hex digits) or `#rgb` (3 hex digits, expanded to `#rrggbb`)
/// and returns lowercase `#rrggbb`. Rejects all other inputs with `None`.
pub(crate) fn normalize_prompt_hex_color(raw: &str) -> Option<String> {
    let s = raw.trim();
    let hex = s.strip_prefix('#')?;
    match hex.as_bytes() {
        [r, g, b] if hex.bytes().all(|b| b.is_ascii_hexdigit()) => {
            let r = r.to_ascii_lowercase() as char;
            let g = g.to_ascii_lowercase() as char;
            let b = b.to_ascii_lowercase() as char;
            Some(format!("#{r}{r}{g}{g}{b}{b}"))
        }
        bytes if bytes.len() == 6 && bytes.iter().all(|b| b.is_ascii_hexdigit()) => {
            Some(format!("#{}", hex.to_ascii_lowercase()))
        }
        _ => None,
    }
}

impl Vm {
    pub(crate) fn client_pending_prompts(&self, client: ObjId) -> usize {
        self.prompts.values().filter(|prompt| prompt.client == client).count()
    }

    pub(crate) fn cancel_client_prompts(&mut self, client: ObjId) {
        for (&id, prompt) in &self.prompts {
            if prompt.client == client {
                if let Some(tok) = prompt.upload_token.as_deref() {
                    crate::prompt_upload::unregister_token(id, tok);
                }
            }
        }
        self.prompts.retain(|_, prompt| prompt.client != client);
    }

    /// Ask the target's client and suspend this task until it answers.
    /// Returns `Ok(None)` on cancellation, disconnect, eviction, or cap exhaustion,
    /// distinguishing an explicit cancel from a submitted `Value::Null`.
    pub(crate) fn prompt_optional(
        &mut self,
        target: &Value,
        kind: &str,
        message: &Value,
        title: &Value,
        choices: &[String],
        default: Option<String>,
        cancelable: bool,
    ) -> RtResult<Option<Value>> {
        let mut clients = Vec::new();
        self.collect_recipients(target, &mut clients, 0);
        let Some(client) = clients.first().copied() else { return Ok(None) };
        if self.client_pending_prompts(client) >= MAX_CLIENT_PROMPTS {
            return Ok(None);
        }
        let native = self.clients.get(&client).is_some_and(|conn| conn.native.is_some());
        if kind == "list" && native
            && (choices.is_empty() || choices.len() > u16::MAX as usize || choices.iter().any(|choice| choice.contains('\0'))
                || choices.iter().map(|choice| choice.len() + 1).sum::<usize>() > (16 << 20) - 3) {
            return Ok(None);
        }
        self.prompt_seq += 1;
        let id = self.prompt_seq;
        let (upload_token, max_bytes) = if matches!(kind, "file" | "sound" | "icon") {
            let limit = crate::prompt_upload::configured_max_bytes();
            let token = crate::prompt_upload::register(id, kind, limit);
            (Some(token), Some(limit))
        } else {
            (None, None)
        };
        struct UploadCleanupGuard {
            id: u64,
            token: Option<String>,
        }
        impl Drop for UploadCleanupGuard {
            fn drop(&mut self) {
                if let Some(tok) = self.token.as_deref() {
                    crate::prompt_upload::unregister_token(self.id, tok);
                }
            }
        }
        let _upload_guard = UploadCleanupGuard {
            id,
            token: upload_token.clone(),
        };
        self.prompts.insert(
            id,
            PromptState {
                client,
                choices: choices.to_vec(),
                cancelable,
                is_color: kind == "color",
                upload_token: upload_token.clone(),
                answer: None,
            },
        );
        // Rendered in this player's language (rich text keeps its template).
        let (msg, title) = (self.render_for(client, message), self.render_for(client, title));
        // Choices are values the proc compares against: they stay as-is; each
        // gets a display label in the player's language.
        let labels: Vec<String> = choices.iter().map(|c| self.render_for(client, &Value::str(c))).collect();
        let mut payload = serde_json::json!({
            "t": "prompt",
            "id": id,
            "kind": kind,
            "message": msg,
            "title": title,
            "choices": choices,
            "labels": labels,
            "default": default,
            "cancelable": cancelable,
        });
        if let (Some(tok), Some(limit)) = (&upload_token, max_bytes) {
            payload["upload_token"] = serde_json::Value::String(tok.clone());
            payload["max_bytes"] = serde_json::json!(limit);
        }
        self.send(client, payload);
        loop {
            if !self.clients.contains_key(&client) {
                self.prompts.remove(&id);
                return Ok(None);
            }
            let Some(prompt) = self.prompts.get_mut(&id) else {
                return Ok(None);
            };
            if let Some(answer) = prompt.answer.take() {
                self.prompts.remove(&id);
                if matches!(answer, Value::Null) {
                    return Ok(None);
                }
                return Ok(Some(match (kind, answer) {
                    ("num", Value::Text(text)) => text
                        .flat()
                        .trim()
                        .parse::<f32>()
                        .ok()
                        .filter(|n| n.is_finite())
                        .map(Value::Num)
                        .unwrap_or(Value::Null),
                    ("color", Value::Text(text)) => normalize_prompt_hex_color(&text.flat())
                        .map(|hex| Value::str(&hex))
                        .unwrap_or(Value::Null),
                    ("color", _) => Value::Null,
                    ("icon", Value::Resource(res)) => {
                        if self.can_decode_icon_file(&res) {
                            self.native_icon(&[Value::Resource(res)]).unwrap_or(Value::Null)
                        } else {
                            let rel = res.as_ref();
                            if crate::prompt_upload::is_safe_prompt_rel_path(rel)
                                && std::path::Path::new(rel).components().count() >= 5
                            {
                                let disk_path = self.resolve_prompt_fs_path(rel);
                                crate::prompt_upload::cleanup_unconsumed_file(&disk_path);
                            }
                            Value::Null
                        }
                    }
                    (_, answer) => answer,
                }));
            }
            if !self.sleep_task(1.0) {
                // Not in a task (cannot wait): behave like an immediate cancel.
                self.prompts.remove(&id);
                return Ok(None);
            }
        }
    }

    /// alert()/input(): ask the target's client and suspend this task until it
    /// answers (BYOND semantics). Returns null if the player is gone.
    pub fn prompt(
        &mut self,
        target: &Value,
        kind: &str,
        message: &Value,
        title: &Value,
        choices: &[String],
        default: Option<String>,
        cancelable: bool,
    ) -> RtResult<Value> {
        Ok(self.prompt_optional(target, kind, message, title, choices, default, cancelable)?.unwrap_or(Value::Null))
    }

    pub fn client_query(&mut self, client: ObjId, msg: Json) -> Map<String, Json> {
        self.await_client_reply(client, msg, Some(51.0)).unwrap_or_default()
    }

    /// Wait for this connection's reply or cancel on departure. Queries with
    /// a patience in deciseconds retain their fallback when the transport cannot answer.
    /// An empty reply is distinct from a cancelled request.
    fn await_client_reply(&mut self, client: ObjId, mut msg: Json, patience: Option<f32>) -> Option<Map<String, Json>> {
        if !self.in_task() {
            return None;
        }
        let has_mob = self.client_mob(client).is_some();
        let connection = self.clients.get_mut(&client)?;
        // DreamSeeker does not answer WINGET (169) or MEASURE_TEXT (252) until it
        // receives the initial view frames; stop deferring the first view so the
        // reply does not stall behind CLIENT_NEW_FIRST_VIEW_DEFER_DS.
        if connection.native.is_some() && has_mob && connection.client_new_pending {
            connection.client_new_pending = false;
        }
        self.prompt_seq += 1;
        let id = self.prompt_seq;
        msg["id"] = serde_json::json!(id);
        connection.out.send(msg.to_string()).ok()?;
        self.wingets.insert(id, (client, None));
        let asked = self.time;
        let answer = loop {
            if !self.clients.contains_key(&client) {
                break None;
            }
            match self.wingets.get_mut(&id) {
                Some((_, reply @ Some(_))) => break reply.take(),
                Some((_, None)) => {}
                None => break None,
            }
            // Checks on every scheduler pass, even if less than a decisecond has
            // elapsed: the answer is used at once and a departing client releases its caller.
            if patience.is_some_and(|limit| self.time - asked >= limit) || !self.sleep_task(0.0) {
                break None;
            }
        };
        self.wingets.remove(&id);
        answer
    }


    /// Resolve connected client recipient(s) for `winset`, `winclone`, `winshow`,
    /// and `winget`, raising BYOND's `"bad client"` error for null, `world`,
    /// non-clients, disconnected mobs, or lists with no connected clients.
    pub(crate) fn resolve_win_clients(&self, target: &Value) -> RtResult<Vec<ObjId>> {
        let mut out = Vec::new();
        let mut seen: Option<crate::fast::HashSet<ObjId>> = None;
        let resolve_one = |value: &Value| -> Option<ObjId> {
            let id = value.as_ref()?;
            let obj = self.obj(id)?;
            let client = match obj.kind {
                Kind::Client => Some(id),
                Kind::Mob => obj.vars.get_sym(sym::CLIENT).and_then(Value::as_ref),
                _ => None,
            };
            client.filter(|c| self.clients.contains_key(c))
        };
        match target {
            Value::List(list) => {
                let borrowed = list.borrow();
                if borrowed.items.len() > 16 {
                    seen = Some(crate::fast::HashSet::with_capacity_and_hasher(
                        borrowed.items.len().min(self.clients.len().max(16)),
                        Default::default(),
                    ));
                }
                for item in &borrowed.items {
                    if let Some(cid) = resolve_one(item) {
                        let fresh = match seen.as_mut() {
                            Some(set) => set.insert(cid),
                            None => !out.contains(&cid),
                        };
                        if fresh {
                            out.push(cid);
                        }
                    }
                }
            }
            other => {
                if let Some(cid) = resolve_one(other) {
                    out.push(cid);
                }
            }
        }
        if out.is_empty() {
            err("bad client")
        } else {
            Ok(out)
        }
    }

    pub(crate) fn template_skin_tree(&self) -> crate::skin::SkinTree {
        if let Some(tree) = &self.ext.skin_tree {
            return tree.clone();
        }
        crate::skin::lookup_cached_tree(&self.ext.skin_controls)
            .unwrap_or_else(|| crate::skin::SkinTree::from_control_types(&self.ext.skin_controls))
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn install_skin_dmf(&mut self, dmf: &str) -> Result<(), &'static str> {
        let parsed = crate::skin::parse(dmf)?;
        self.ext.skin_controls = crate::skin::collect_controls(&parsed);
        self.ext.skin_tree = Some(crate::skin::SkinTree::from_json(&parsed));
        self.ext.client_skins.clear();
        Ok(())
    }

    pub(crate) fn ensure_client_skin(&mut self, client: ObjId) {
        if self.ext.client_skins.len() > self.clients.len() {
            self.ext.client_skins.retain(|id, _| self.clients.contains_key(id));
        }
        if !self.ext.client_skins.contains_key(&client) {
            let template = self.template_skin_tree();
            self.ext.client_skins.insert(client, template);
        }
    }

    pub(crate) fn apply_client_winset(
        &mut self,
        client: ObjId,
        control: &str,
        params: &str,
        decode_url: bool,
    ) {
        self.ensure_client_skin(client);
        let template = self.template_skin_tree();
        let delta = self
            .ext
            .client_skins
            .get_mut(&client)
            .unwrap()
            .apply_winset(&template, control, params, decode_url);
        if delta.reset {
            self.ext.client_controls.remove(&client);
        }
        if !delta.removed.is_empty() {
            if let Some(map) = self.ext.client_controls.get_mut(&client) {
                for removed in &delta.removed {
                    let prefix = format!("{removed}.");
                    map.retain(|id, _| id != removed && !id.starts_with(&prefix));
                }
            }
        }
        if !delta.added.is_empty() {
            let map = self.ext.client_controls.entry(client).or_default();
            for (id, ty) in delta.added {
                map.insert(id, ty);
            }
        }
    }

    fn client_export_scope(&mut self, client: ObjId) -> String {
        let hub = match self.get_var(&Value::Ref(self.world), "hub") {
            Ok(Value::Text(t)) => t.flat().to_ascii_lowercase(),
            _ => String::new(),
        };
        let ckey = self
            .obj(client)
            .and_then(|o| o.vars.get_sym(sym::CKEY))
            .map(|v| self.flat(v).to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("client#{}", client.0));
        format!("{hub}:{ckey}")
    }

    /// `client.Export(file)` or `client.Export("##action=load_rsc", file)`:
    /// - Single-arg `client.Export(file)`: store or clear this client's hub-scoped
    ///   exported file and notify browser clients.
    /// - Two-arg `client.Export("##action=load_rsc", file)`: BYOND resource-cache
    ///   preload directive (used by e.g. `SetRoundEndSound` and `preload_vox`) that
    ///   pushes a resource preload hint to `client`.
    /// Returns `null` as in BYOND 516.1689.
    pub(crate) fn client_export(&mut self, client: ObjId, args: &[Value]) -> RtResult<Value> {
        if args.len() >= 2 && is_load_rsc_export_topic(&args[0]) {
            if let Some(file) = self.resolve_preload_resource(&args[1]) {
                let runtime_file = matches!(&file, ResourceFile::Filesystem(_));
                let resolved = self.resolve_browser_sound_file(file.as_ref(), runtime_file);
                let preload_file = if resolved.as_ref() != file.as_ref() {
                    ResourceFile::Cached(resolved.into_owned().into())
                } else {
                    file
                };
                self.emit_preload(&[client], &[(preload_file, 0)]);
            }
            return Ok(Value::Null);
        }
        let scope_key = self.client_export_scope(client);
        if args.is_empty() || matches!(args.first(), Some(Value::Null)) {
            self.ext.client_exports.remove(&scope_key);
            if self.clients.get(&client).is_some_and(|c| c.native.is_none()) {
                self.send(client, serde_json::json!({ "t": "client_export", "clear": true }));
            }
            return Ok(Value::Null);
        }
        if let Some(exported) = self.topic_export_file(&args[0])? {
            let name = if exported.name.is_empty() {
                "export.dat".to_string()
            } else {
                exported.name.clone()
            };
            self.ext
                .client_exports
                .insert(scope_key, (name.clone(), exported.bytes.clone()));
            if let Some(conn) = self.clients.get(&client).filter(|c| c.native.is_none()) {
                let cache_scope = conn.cache_scope.clone();
                let digest = super::encoding::hash("sha1", &exported.bytes).unwrap_or_default();
                let key = format!("export-{digest}/{name}");
                let cached = crate::net::CachedFile::from(std::sync::Arc::<[u8]>::from(exported.bytes));
                self.ext
                    .rsc_cache
                    .lock()
                    .unwrap()
                    .entry(cache_scope.clone())
                    .or_default()
                    .insert(key.clone(), cached);
                self.send(
                    client,
                    serde_json::json!({
                        "t": "client_export",
                        "url": format!("/cache/{cache_scope}/{key}"),
                        "name": name,
                    }),
                );
            }
        }
        Ok(Value::Null)
    }

    /// `client.Import()`: retrieve the file previously stored by `client.Export(file)`,
    /// or `null` when none exists.
    pub(crate) fn client_import(&mut self, client: ObjId) -> Value {
        let scope_key = self.client_export_scope(client);
        let Some((name, bytes)) = self.ext.client_exports.get(&scope_key).cloned() else {
            return Value::Null;
        };
        let digest = super::encoding::hash("sha1", &bytes).unwrap_or_default();
        let safe_name: String = name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
            .take(64)
            .collect();
        let safe_name = if safe_name.is_empty() {
            "import.dat".to_string()
        } else {
            safe_name
        };
        let path = format!("data/dmrun-rsc/client-import-{digest}-{safe_name}");
        if let Some(parent) = std::path::Path::new(&path).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if !std::path::Path::new(&path).is_file() && std::fs::write(&path, &bytes).is_err() {
            return Value::Null;
        }
        Value::Resource(path.into())
    }

    /// `client.SendPage(msg, recipient, options)`: send native `0x005f` pager prompt /
    /// browser pager notification and deliver directly to any matched local connected clients.
    pub(crate) fn client_send_page(&mut self, client: ObjId, args: &[Value]) -> Value {
        let msg = self.flat(&arg(args, 0)).to_string();
        let options = self.flat(&arg(args, 2)).to_string();
        let mut recipients = Vec::new();
        match args.get(1) {
            Some(Value::List(list)) => {
                let borrowed = list.borrow();
                let mut seen: Option<crate::fast::HashSet<String>> = (borrowed.items.len() > 16)
                    .then(|| crate::fast::HashSet::with_capacity_and_hasher(borrowed.items.len(), Default::default()));
                for item in &borrowed.items {
                    let s = self.flat(item);
                    if s.is_empty() {
                        continue;
                    }
                    let fresh = match seen.as_mut() {
                        Some(set) => !set.contains(s.as_ref()),
                        None => !recipients.iter().any(|r| r == s.as_ref()),
                    };
                    if fresh {
                        let owned = s.to_string();
                        if let Some(set) = seen.as_mut() {
                            set.insert(owned.clone());
                        }
                        recipients.push(owned);
                    }
                }
            }
            None | Some(Value::Null) => {}
            Some(other) => {
                let s = self.flat(other);
                if !s.is_empty() {
                    recipients.push(s.to_string());
                }
            }
        }
        if self.clients.contains_key(&client) {
            self.send(
                client,
                serde_json::json!({
                    "t": "send_page",
                    "id": 0,
                    "msg": msg,
                    "recipients": recipients,
                    "options": options,
                }),
            );
        }
        let sender_key = self
            .obj(client)
            .and_then(|o| o.vars.get_sym(sym::KEY))
            .map(|v| self.flat(v).to_string())
            .unwrap_or_default();
        let mut delivered = 0usize;
        for target_key in &recipients {
            if let Some(target_client) = self.client_by_key(target_key) {
                self.send(
                    target_client,
                    serde_json::json!({
                        "t": "page",
                        "from": sender_key,
                        "msg": msg,
                        "options": options,
                    }),
                );
                delivered += 1;
            }
        }
        if delivered > 0 {
            Value::Num(delivered as f32)
        } else {
            Value::Null
        }
    }

    /// winget(player, "a;b", "x;y"): answer known skin properties directly from
    /// the server-side per-client SkinTree, falling back to client round-trip for
    /// live viewport metrics, unknown controls, and live native DreamSeeker queries.
    pub fn winget(&mut self, target: &Value, control: &str, params: &str) -> RtResult<Value> {
        let clients = self.resolve_win_clients(target)?;
        let client = clients[0];
        let controls: Vec<String> = control.split(';').map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect();
        let props: Vec<String> = params.split([';', ',']).map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
        if props.is_empty() {
            return Ok(Value::Null);
        }
        let controls = if controls.is_empty() { vec![String::new()] } else { controls };
        let native = self.clients[&client].native.is_some();
        if native
            && self.client_mob(client).is_none()
            && self.clients[&client].native.as_ref().is_none_or(|n| !n.has_view())
        {
            // Stock DreamDaemon 516.1689 returns "" without blocking when winget()
            // runs inside /client/New() before ..() attaches client.mob and before
            // the client has received its initial view.
            return Ok(Value::str(""));
        }
        if !native {
            self.ensure_client_skin(client);
            if let Some(answer) = self
                .ext
                .client_skins
                .get(&client)
                .and_then(|tree| tree.query(&controls, &props, false))
            {
                return Ok(Value::str(&answer));
            }
        }
        let Some(values) = self.await_client_reply(client, serde_json::json!({ "t": "winget", "controls": controls, "props": props }), None) else {
            if native {
                self.ensure_client_skin(client);
                if let Some(answer) = self
                    .ext
                    .client_skins
                    .get(&client)
                    .and_then(|tree| tree.query(&controls, &props, false))
                {
                    return Ok(Value::str(&answer));
                }
            }
            return Ok(Value::Null);
        };
        if native {
            return Ok(values.get("native_result").and_then(|v| v.as_str()).map(Value::str).unwrap_or(Value::Null));
        }
        let get = |c: &str, p: &str| values.get(&format!("{c}.{p}")).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let text = if controls.len() == 1 && props.len() == 1 {
            get(&controls[0], &props[0])
        } else if controls.len() == 1 {
            props.iter().map(|p| format!("{p}={}", get(&controls[0], p))).collect::<Vec<_>>().join(";")
        } else {
            controls.iter().flat_map(|c| props.iter().map(move |p| (c, p))).map(|(c, p)| format!("{c}.{p}={}", get(c, p))).collect::<Vec<_>>().join(";")
        };
        Ok(Value::str(&text))
    }

    pub(crate) fn native_icon(&mut self, a: &[Value]) -> RtResult<Value> {
        let r = self.new_builtin("/icon", &[])?;
        self.icon_init(r.as_ref().unwrap(), a)?;
        Ok(r)
    }

    pub(crate) fn native_icon_named(&mut self, args: Vec<(Option<String>, Value)>) -> RtResult<Value> {
        let ordered = super::util::order_named_args(&["icon", "icon_state", "dir", "frame", "moving"], args);
        self.native_icon(&ordered)
    }

    /// Resolve a static filesystem `.dmi` resource key for `icon_states(...)` caching.
    /// Mutable `/icon` instances and per-VM cached resources return `None` and bypass caching.
    fn static_icon_states_disk_key(&self, v: &Value) -> Option<String> {
        let res = match v {
            Value::Resource(r) => r,
            Value::Ref(id) if self.is_icon_obj(v).is_none() => {
                match self.obj(*id)?.vars.get_sym(sym::ICON)? {
                    Value::Resource(r) => r,
                    _ => return None,
                }
            }
            _ => return None,
        };
        match res.normalized() {
            ResourceFile::Filesystem(rel) => {
                Some(self.resolve_prompt_fs_path(rel.as_ref()).to_string_lossy().into_owned())
            }
            ResourceFile::Cached(_) => None,
        }
    }

    pub(crate) fn ext_ui(&mut self, f: &mut Frame, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        let s = |vm: &Vm, i: usize| vm.flat(&arg(a, i));
        Ok(Some(match name {
            "icon_states" => {
                let target = a.first().unwrap_or(&Value::Null);
                if let Some(disk_key) = self.static_icon_states_disk_key(target) {
                    let epoch = crate::icons::icon_cache_epoch();
                    let hit = ICON_STATES_CACHE.with(|cell| {
                        let mut cache = cell.borrow_mut();
                        if cache.epoch != epoch {
                            cache.entries.clear();
                            cache.epoch = epoch;
                            return None;
                        }
                        cache.entries.get(&disk_key).cloned()
                    });
                    if let Some(values) = hit {
                        Value::list(values)
                    } else {
                        let values: Vec<Value> = match self.icon_state_names(target) {
                            Some(names) => names.iter().map(|n| Value::str(n)).collect(),
                            None => Vec::new(),
                        };
                        if !values.is_empty() {
                            ICON_STATES_CACHE.with(|cell| {
                                let mut cache = cell.borrow_mut();
                                if cache.epoch != epoch {
                                    cache.entries.clear();
                                    cache.epoch = epoch;
                                }
                                if cache.entries.len() >= ICON_STATES_CACHE_MAX_ENTRIES {
                                    cache.entries.clear();
                                }
                                cache.entries.insert(disk_key, values.clone());
                            });
                        }
                        Value::list(values)
                    }
                } else {
                    match self.icon_state_names(target) {
                        Some(names) => Value::list(names.iter().map(|n| Value::str(n)).collect()),
                        None => Value::list(Vec::new()),
                    }
                }
            }
            "alert" => {
                // alert(target?, message, title, button1, button2, button3)
                let (target, rest) = match a.first() {
                    Some(v @ Value::Ref(_)) if a.len() >= 2 => (v.clone(), &a[1..]),
                    _ => (f.usr.clone(), a),
                };
                let msg = rest.first().cloned().unwrap_or(Value::Null);
                let title = rest.get(1).cloned().unwrap_or(Value::Null);
                let mut buttons: Vec<String> =
                    rest.iter().skip(2).filter(|v| !matches!(v, Value::Null)).map(|v| self.flat(v).to_string()).collect();
                if buttons.is_empty() {
                    buttons.push("Ok".into());
                }
                self.prompt(&target, "alert", &msg, &title, &buttons, None, false)?
            }
            "winget" => {
                let (control, params) = (s(self, 1).to_string(), s(self, 2).to_string());
                self.winget(&arg(a, 0), &control, &params)?
            }
            // winclone(player, window, clone): deep-clone a template window (and all descendants).
            "winclone" => {
                let clients = self.resolve_win_clients(&arg(a, 0))?;
                let (src, id) = (s(self, 1).to_string(), s(self, 2).to_string());
                let template = self.template_skin_tree();
                for client in clients {
                    self.ensure_client_skin(client);
                    let cloned = self
                        .ext
                        .client_skins
                        .get_mut(&client)
                        .unwrap()
                        .winclone(&template, &src, &id);
                    let entry = self.ext.client_controls.entry(client).or_default();
                    for (k, ty) in cloned {
                        entry.insert(k, ty);
                    }
                    self.send(client, serde_json::json!({ "t": "winclone", "src": src, "id": id }));
                }
                Value::Null
            }
            "winshow" => {
                let target = arg(a, 0);
                let clients = self.resolve_win_clients(&target)?;
                let control = s(self, 1).to_string();
                let show = a.get(2).map(Value::truthy).unwrap_or(true);
                let params = if show { "is-visible=true" } else { "is-visible=false" };
                for client in clients {
                    self.apply_client_winset(client, &control, params, false);
                    self.send(client, serde_json::json!({ "t": "winset", "control": control, "params": params }));
                }
                Value::Null
            }
            "flick" => {
                // Flick is visual only. Deliver it after this tick's views so
                // an object created and flicked together is already visible.
                if !self.clients.is_empty() {
                    if let Some(id) = arg(a, 1).as_ref() {
                        let icon = match arg(a, 0) {
                            Value::Text(t) => {
                                let state = t.flat();
                                let icon_res = match self.obj(id).and_then(|o| o.vars.get_sym(sym::ICON)) {
                                    Some(Value::Resource(path)) => Some(path.clone()),
                                    Some(&Value::Icon(ic)) | Some(&Value::Ref(ic)) => match self.icon_resource(ic) {
                                        Value::Resource(path) => Some(path),
                                        _ => None,
                                    },
                                    _ => None,
                                };
                                // BYOND ignores state flicks whose state is absent from the target's DMI
                                // (e.g. ghost DNR's MouseEntered calling `flick("dnr_anim", src)` when
                                // screen_ghost.dmi has no "dnr_anim" state). Suppress them server-side
                                // so clients do not waste wire traffic or hide the sprite on a missing state.
                                let missing = icon_res
                                    .as_ref()
                                    .is_some_and(|res| self.dmi_has_state(res, state.as_ref()) == Some(false));
                                (!missing).then(|| Flick::State {
                                    state: state.to_string(),
                                    icon: icon_res.map(|p| p.to_string()),
                                })
                            }
                            v @ (Value::Resource(_) | Value::Icon(_) | Value::Ref(_)) => {
                                match self.icon_var_value(v) {
                                    Value::Resource(path) => Some(Flick::Icon(path.to_string())),
                                    _ => None,
                                }
                            }
                            _ => None,
                        };
                        if let Some(flick) = icon {
                            self.ext.flicks.push((id, flick));
                        }
                    }
                }
                Value::Null
            }
            _ => return Ok(None),
        }))
    }

}

/// Recognizes BYOND's resource-cache preload directive passed as the first
/// argument to `client.Export("##action=load_rsc", file)`.
fn is_load_rsc_export_topic(value: &Value) -> bool {
    let Value::Text(text) = value else {
        return false;
    };
    let flat = text.flat();
    let Some(rest) = flat.trim().strip_prefix("##") else {
        return false;
    };
    rest.split('&').any(|pair| {
        pair.split_once('=')
            .is_some_and(|(k, v)| k.eq_ignore_ascii_case("action") && v.eq_ignore_ascii_case("load_rsc"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{Login, WsOut};
    use serde_json::json;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::mpsc::{self, Receiver};

    fn test_world() -> (tempfile::TempDir, Vm) {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("winget.dme");
        std::fs::write(&dme, "/world\n    maxx = 1\n    maxy = 1\n    maxz = 1\n").unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        (dir, vm)
    }

    fn connect(vm: &mut Vm) -> (ObjId, Receiver<String>) {
        let (tx, rx) = mpsc::channel();
        let login = Login {
            key: "Winget".into(), locale: "en".into(), address: "127.0.0.1".into(),
            token: String::new(), cid: String::new(), view_delta: false,
        };
        (vm.connect(&login, WsOut::from_channel(tx)), rx)
    }

    fn start_winget(vm: &mut Vm, client: ObjId, rx: &Receiver<String>) -> (u64, Rc<RefCell<Option<Value>>>) {
        let result = Rc::new(RefCell::new(None));
        let task_result = result.clone();
        assert!(vm.run_task(move |vm| {
            *task_result.borrow_mut() = Some(vm.winget(&Value::Ref(client), "default.*", "command")?);
            Ok(Value::Null)
        }).is_none());
        let request = rx.try_iter().filter_map(|msg| serde_json::from_str::<Json>(&msg).ok())
            .find(|msg| msg["t"] == "winget").unwrap();
        (request["id"].as_u64().unwrap(), result)
    }

    #[test]
    fn winget_cancels_on_disconnect_and_ignores_reply_from_replacement() {
        let (_dir, mut vm) = test_world();
        let (old, old_rx) = connect(&mut vm);
        vm.global_ui("winset", &[Value::Ref(old), Value::str("dynamic"), Value::str("type=browser")]).unwrap();
        assert!(vm.ext.client_controls.contains_key(&old));
        let (id, result) = start_winget(&mut vm, old, &old_rx);
        vm.disconnect(old);
        let (replacement, _) = connect(&mut vm);
        assert_ne!(replacement, old);
        let reply = json!({"t": "winget_reply", "id": id, "values": {"default.*.command": "wrong client"}});
        vm.handle_input(replacement, &reply.to_string());
        assert!(vm.wingets[&id].1.is_none());

        vm.tick();
        assert!(matches!(*result.borrow(), Some(Value::Null)));
        assert!(!vm.wingets.contains_key(&id));
        assert!(!vm.ext.client_controls.contains_key(&old));
        assert_eq!(vm.winget(&Value::Ref(old), "default.*", "command").unwrap_err().msg, "bad client");
    }

    #[test]
    fn winget_accepts_a_reply_after_more_than_six_seconds() {
        let (_dir, mut vm) = test_world();
        let (client, rx) = connect(&mut vm);
        let (id, result) = start_winget(&mut vm, client, &rx);
        let start = vm.time;
        for _ in 0..61 {
            vm.tick();
        }
        assert!(vm.time - start > 60.0);
        assert!(result.borrow().is_none());
        assert!(vm.wingets[&id].1.is_none());

        let reply = json!({"t": "winget_reply", "id": id, "values": {"default.*.command": "delayed command"}});
        vm.handle_input(client, &reply.to_string());
        vm.tick();
        assert!(matches!(&*result.borrow(), Some(Value::Text(text)) if text.as_str() == "delayed command"));
        assert!(vm.wingets.is_empty());
    }

    fn start_measure(vm: &mut Vm, client: ObjId, text: &'static str) -> Rc<RefCell<Option<Value>>> {
        let result = Rc::new(RefCell::new(None));
        let task_result = result.clone();
        vm.run_task(move |vm| {
            let args = vec![(None, Value::str(text)), (None, Value::Null), (None, Value::Num(112.0))];
            *task_result.borrow_mut() = Some(vm.call_proc(Value::Ref(client), "MeasureText", args, Value::Null)?);
            Ok(Value::Null)
        });
        result
    }

    #[test]
    fn measure_text_resumes_on_the_tick_after_the_reply() {
        let (_dir, mut vm) = test_world();
        let world = vm.world;
        vm.set_var(&Value::Ref(world), "tick_lag", Value::Num(0.5)).unwrap();
        let (client, rx) = connect(&mut vm);
        let result = start_measure(&mut vm, client, "Hello");
        let request = rx.try_iter().filter_map(|msg| serde_json::from_str::<Json>(&msg).ok())
            .find(|msg| msg["t"] == "measure").unwrap();
        vm.tick();
        assert!(result.borrow().is_none());
        vm.handle_input(client, &json!({"t": "winget_reply", "id": request["id"], "values": {"size": "97x33"}}).to_string());
        vm.tick();
        assert!(matches!(&*result.borrow(), Some(Value::Text(size)) if size.as_str() == "97x33"));
    }

    #[test]
    fn measure_text_gives_up_on_a_silent_client_and_skips_empty_text() {
        let (_dir, mut vm) = test_world();
        let (client, rx) = connect(&mut vm);
        let silent = start_measure(&mut vm, client, "Hello");
        let start = vm.time;
        while silent.borrow().is_none() && vm.time - start < 100.0 { vm.tick(); }
        assert!(matches!(&*silent.borrow(), Some(Value::Text(size)) if size.as_str() == "0x0"));
        assert!((50.0..53.0).contains(&(vm.time - start)));
        let _ = rx.try_iter().count();
        let empty = start_measure(&mut vm, client, "");
        assert!(matches!(*empty.borrow(), Some(Value::Null)));
        assert!(rx.try_iter().all(|msg| !msg.contains("measure")));
    }

    #[test]
    fn winget_cancels_on_client_deletion() {
        let (_dir, mut vm) = test_world();
        let (client, rx) = connect(&mut vm);
        let (id, result) = start_winget(&mut vm, client, &rx);
        vm.delete(client).unwrap();
        vm.tick();
        assert!(matches!(*result.borrow(), Some(Value::Null)));
        assert!(!vm.wingets.contains_key(&id));
    }

    #[test]
    fn winget_distinguishes_empty_reply_from_requests_that_cannot_wait() {
        let (_dir, mut vm) = test_world();
        let (client, rx) = connect(&mut vm);
        let (id, replied) = start_winget(&mut vm, client, &rx);
        let reply = json!({"t": "winget_reply", "id": id, "values": {}});
        vm.handle_input(client, &reply.to_string());
        vm.tick();
        assert!(matches!(&*replied.borrow(), Some(Value::Text(text)) if text.is_empty()));
        assert!(vm.wingets.is_empty());

        let outside_task = vm.winget(&Value::Ref(client), "default.*", "command").unwrap();
        assert!(matches!(outside_task, Value::Null));
        assert!(vm.wingets.is_empty());

        drop(rx);
        let failed = vm.run_task(move |vm| vm.winget(&Value::Ref(client), "default.*", "command")).unwrap().unwrap();
        assert!(matches!(failed, Value::Null));
        assert!(vm.wingets.is_empty());
    }

    #[test]
    fn winclone_deep_tree_winset_mutations_and_multi_winget_work_per_client() {
        let (_dir, mut vm) = test_world();
        vm.install_skin_dmf(
            r#"
window "mainwindow"
    elem "mainwindow"
        type = MAIN
        pos = 0,0
        size = 800x600
    elem "map"
        type = MAP
        is-default = true
window "panel_tpl"
    elem "panel_tpl"
        type = MAIN
        pos = 16,24
        size = 320x240
        is-visible = false
        saved-params = "pos;size"
    elem "hdr"
        type = LABEL
        pos = 8,8
        size = 300x20
        text = "Initial Label"
    elem "search"
        type = INPUT
        pos = 8,32
        size = 200x24
        text = ""
    elem "go"
        type = BUTTON
        pos = 216,32
        size = 64x24
        text = "Go"
    elem "inv"
        type = GRID
        pos = 8,64
        size = 300x160
        cells = 2x2
        current-cell = 1,1
"#,
        )
        .unwrap();
        let (alice, alice_rx) = connect(&mut vm);
        let (bob_tx, _bob_rx) = mpsc::channel();
        let bob = vm.connect(
            &Login {
                key: "Bob".into(),
                locale: "en".into(),
                address: "127.0.0.1".into(),
                token: String::new(),
                cid: String::new(),
                view_delta: false,
            },
            WsOut::from_channel(bob_tx),
        );
        alice_rx.try_iter().for_each(drop);

        let mut frame = Frame::new(Value::Null, Value::Null);
        vm.ext_ui(
            &mut frame,
            "winclone",
            &[Value::Ref(alice), Value::str("panel_tpl"), Value::str("p1")],
        )
        .unwrap();

        // Cloned controls exist on Alice, not on Bob.
        let alice_inv = vm.ext_winexists("winexists", &[Value::Ref(alice), Value::str("p1.inv")]).unwrap().unwrap();
        assert_eq!(&*vm.flat(&alice_inv), "GRID");
        let bob_inv = vm.ext_winexists("winexists", &[Value::Ref(bob), Value::str("p1.inv")]).unwrap().unwrap();
        assert_eq!(&*vm.flat(&bob_inv), "");

        // Mutate Alice's cloned grid, input, label, and visibility via winset & winshow.
        vm.ext_ui(&mut frame, "winshow", &[Value::Ref(alice), Value::str("p1"), Value::Num(1.0)])
            .unwrap();
        vm.global_ui(
            "winset",
            &[Value::Ref(alice), Value::str("p1.inv"), Value::str("cells=4,5;current-cell=3,2")],
        )
        .unwrap();
        vm.global_ui(
            "winset",
            &[Value::Ref(alice), Value::str("p1.search"), Value::str("text=\"laser gun\";is-disabled=true")],
        )
        .unwrap();
        vm.global_ui(
            "winset",
            &[Value::Ref(alice), Value::str("p1.hdr"), Value::str("text=\"Inventory\"")],
        )
        .unwrap();

        // Query properties directly from server-side live SkinTree (no client round-trip needed!).
        let get = |vm: &mut Vm, client: ObjId, ctrl: &str, props: &str| {
            let v = vm.winget(&Value::Ref(client), ctrl, props).unwrap();
            vm.flat(&v).to_string()
        };
        assert_eq!(get(&mut vm, alice, "p1", "is-visible"), "true");
        assert_eq!(get(&mut vm, alice, "p1.inv", "cells;current-cell;type;parent"), "cells=4x5;current-cell=3,2;type=GRID;parent=p1");
        assert_eq!(get(&mut vm, alice, "p1.search", "text;is-disabled"), "text=laser gun;is-disabled=true");
        assert_eq!(get(&mut vm, alice, "p1.hdr", "text"), "Inventory");
        assert_eq!(get(&mut vm, bob, "panel_tpl.hdr", "text"), "Initial Label");
        assert_eq!(get(&mut vm, alice, "", "windows"), "mainwindow;panel_tpl;p1");
        assert_eq!(get(&mut vm, alice, "", "dpi;hwmode"), "dpi=1;hwmode=true");
        assert_eq!(get(&mut vm, alice, "p1", "id;saved-params"), "id=p1;saved-params=pos%3Bsize");
        assert!(get(&mut vm, alice, "p1", "children").contains("p1.inv"));

        // Verify wire messages were also forwarded to Alice.
        let sent: Vec<Json> = alice_rx
            .try_iter()
            .filter_map(|s| serde_json::from_str::<Json>(&s).ok())
            .collect();
        assert!(sent.iter().any(|m| m["t"] == "winclone" && m["src"] == "panel_tpl" && m["id"] == "p1"));
        assert!(sent.iter().any(|m| m["t"] == "winset" && m["control"] == "p1.inv"));
    }

    #[test]
    fn client_legacy_methods_allow_upload_export_import_and_send_page() {
        let (dir, mut vm) = test_world();
        std::fs::write(dir.path().join("prefs.txt"), b"client-save-bytes").unwrap();
        let (alice, alice_rx) = connect(&mut vm);
        let (bob_tx, bob_rx) = mpsc::channel();
        let bob = vm.connect(
            &Login {
                key: "Bob".into(),
                locale: "en".into(),
                address: "127.0.0.1".into(),
                token: String::new(),
                cid: String::new(),
                view_delta: false,
            },
            WsOut::from_channel(bob_tx),
        );
        alice_rx.try_iter().for_each(drop);
        bob_rx.try_iter().for_each(drop);

        // AllowUpload defaults to 1 (matching stock BYOND 516.1689).
        let allow = vm
            .native_method(&Value::Ref(alice), "AllowUpload", vec![Value::str("a.txt"), Value::Num(128.0)], Value::Null)
            .unwrap();
        assert_eq!(allow.as_num(), Some(1.0));

        // client.Export(file) stores and notifies browser; client.Import() reads it back; Export() clears it.
        assert!(matches!(vm.native_method(&Value::Ref(alice), "Import", vec![], Value::Null).unwrap(), Value::Null));
        assert!(matches!(
            vm.native_method(&Value::Ref(alice), "Export", vec![Value::Resource("prefs.txt".into())], Value::Null).unwrap(),
            Value::Null
        ));
        let imported = vm.native_method(&Value::Ref(alice), "Import", vec![], Value::Null).unwrap();
        let Value::Resource(path) = imported else { panic!("expected imported resource") };
        assert_eq!(std::fs::read(path.as_ref()).unwrap(), b"client-save-bytes");
        assert!(matches!(vm.native_method(&Value::Ref(alice), "Export", vec![], Value::Null).unwrap(), Value::Null));
        assert!(matches!(vm.native_method(&Value::Ref(alice), "Import", vec![], Value::Null).unwrap(), Value::Null));

        // SendPage returns null for uncontacted key, and count when delivering to connected recipient.
        let none = vm
            .native_method(&Value::Ref(alice), "SendPage", vec![Value::str("hi"), Value::str("Nobody")], Value::Null)
            .unwrap();
        assert!(matches!(none, Value::Null));
        let sent = vm
            .native_method(&Value::Ref(alice), "SendPage", vec![Value::str("ping"), Value::str("Bob"), Value::str("summon=1")], Value::Null)
            .unwrap();
        assert_eq!(sent.as_num(), Some(1.0));
        assert!(bob_rx.try_iter().any(|s| s.contains("\"t\":\"page\"") && s.contains("ping")));
        let _ = bob;
    }

    #[test]
    fn client_export_load_rsc_preloads_audio_for_web_and_native_and_blocks_traversal() {
        let (dir, mut vm) = test_world();
        let cached_rel = "data/dmrun-rsc/0123456789abcdef0123456789abcdef-theme.ogg";
        std::fs::create_dir_all(dir.path().join("data/dmrun-rsc")).unwrap();
        std::fs::write(dir.path().join(cached_rel), b"OggS-fake-theme-bytes").unwrap();
        std::fs::write(dir.path().join("mutable.ogg"), b"OggS-mutable-bytes").unwrap();

        let (ws_client, ws_rx) = connect(&mut vm);
        let (nat_tx, nat_rx) = mpsc::channel();
        let nat_login = Login {
            key: "NatBob".into(),
            locale: "en".into(),
            address: "127.0.0.1".into(),
            token: String::new(),
            cid: String::new(),
            view_delta: false,
        };
        let nat_client = vm.connect(&nat_login, WsOut::from_native_channel(nat_tx));
        ws_rx.try_iter().for_each(drop);
        nat_rx.try_iter().for_each(drop);

        // Typical BYOND / tgstation pattern: fcopy_rsc(file) then C.Export("##action=load_rsc", rsc).
        let copied = Value::cached_resource(cached_rel);

        assert!(matches!(
            vm.native_method(
                &Value::Ref(ws_client),
                "Export",
                vec![Value::str("##action=load_rsc"), copied.clone()],
                Value::Null,
            )
            .unwrap(),
            Value::Null
        ));
        assert!(matches!(
            vm.native_method(
                &Value::Ref(nat_client),
                "Export",
                vec![Value::str("##action=load_rsc"), copied],
                Value::Null,
            )
            .unwrap(),
            Value::Null
        ));

        let ws_preloads: Vec<serde_json::Value> = ws_rx
            .try_iter()
            .filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .filter(|m| m["t"] == "preload")
            .collect();
        assert_eq!(
            ws_preloads,
            [json!({"t": "preload", "file": cached_rel, "keep_time": 0})]
        );

        let mut saw_announced = false;
        let mut saw_load_resource = false;
        for payload in nat_rx.try_iter() {
            match payload {
                crate::net::WsPayload::BrowserResource(_) => saw_announced = true,
                crate::net::WsPayload::Native(crate::byond_media::LOAD_RESOURCE, body) => {
                    let entries = crate::byond_media::decode_load_resource(&body).unwrap();
                    assert_eq!(entries.len(), 1);
                    assert_eq!(entries[0].keep_time, 0);
                    saw_load_resource = true;
                }
                _ => {}
            }
        }
        assert!(saw_announced, "expected late sound resource announcement for native DreamSeeker");
        assert!(saw_load_resource, "expected LOAD_RESOURCE packet for native DreamSeeker");

        // Mutable runtime audio path snapshots identically to SEND_SOUND so the browser cache key matches.
        assert!(matches!(
            vm.native_method(
                &Value::Ref(ws_client),
                "Export",
                vec![Value::str("##action=load_rsc"), Value::str("mutable.ogg")],
                Value::Null,
            )
            .unwrap(),
            Value::Null
        ));
        let mutable_preloads: Vec<serde_json::Value> = ws_rx
            .try_iter()
            .filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .filter(|m| m["t"] == "preload")
            .collect();
        assert_eq!(mutable_preloads.len(), 1);
        let snap = mutable_preloads[0]["file"].as_str().unwrap();
        assert!(snap.starts_with("data/dmrun-rsc/snd-") && snap.ends_with("-mutable.ogg"), "got {snap}");

        // Must not clobber client.Import() hub export state.
        assert!(matches!(
            vm.native_method(&Value::Ref(ws_client), "Import", vec![], Value::Null).unwrap(),
            Value::Null
        ));

        // Path traversal must be rejected cleanly.
        assert!(matches!(
            vm.native_method(
                &Value::Ref(ws_client),
                "Export",
                vec![Value::str("##action=load_rsc"), Value::str("../etc/passwd")],
                Value::Null,
            )
            .unwrap(),
            Value::Null
        ));
        assert!(ws_rx.try_iter().all(|s| !s.contains("\"t\":\"preload\"")));
    }

    #[test]
    fn flick_state_resolves_runtime_icon_ref_var() {
        use crate::icons::{encode_dmi, Icon, Sprite};

        let dir = tempfile::tempdir().unwrap();
        let dmi = Icon {
            w: 4,
            h: 4,
            states: vec![
                ("idle".to_string(), Sprite::empty(4, 4)),
                ("flash".to_string(), Sprite::empty(4, 4)),
            ],
        };
        let dmi_path = dir.path().join("runtime_flick.dmi");
        std::fs::write(&dmi_path, encode_dmi(&dmi).unwrap()).unwrap();

        let dme = dir.path().join("flick_icon_ref.dme");
        std::fs::write(
            &dme,
            "/world\n    maxx = 1\n    maxy = 1\n    maxz = 1\n/obj/prop\n",
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let (_client, _rx) = connect(&mut vm);

        let mut frame = Frame::new(Value::Null, Value::Null);
        let prop_ty = vm.find_type("/obj/prop").unwrap();
        let icon_ty = vm.find_type("/icon").unwrap();

        // Case 1: target.icon is a runtime /icon Value::Ref registered in self.ext.icons.
        let icon_obj = vm.instantiate(icon_ty).unwrap();
        vm.icon_method(icon_obj, "New", &[Value::Resource(dmi_path.to_string_lossy().into_owned().into())]).unwrap();
        let prop1 = vm.instantiate(prop_ty).unwrap();
        vm.gc_assign_own_sym(prop1, sym::ICON, Value::Ref(icon_obj));
        vm.ext_ui(&mut frame, "flick", &[Value::str("flash"), Value::Ref(prop1)]).unwrap();
        vm.ext_ui(&mut frame, "flick", &[Value::str("missing_state"), Value::Ref(prop1)]).unwrap();

        // Case 2: target.icon is a /icon Value::Ref holding a Resource in its own `icon` var.
        let icon_datum = vm.instantiate(icon_ty).unwrap();
        vm.gc_assign_own_sym(icon_datum, sym::ICON, Value::Resource(dmi_path.to_string_lossy().into_owned().into()));
        let prop2 = vm.instantiate(prop_ty).unwrap();
        vm.gc_assign_own_sym(prop2, sym::ICON, Value::Ref(icon_datum));
        vm.ext_ui(&mut frame, "flick", &[Value::str("flash"), Value::Ref(prop2)]).unwrap();

        assert_eq!(vm.ext.flicks.len(), 2, "valid state flicks should resolve icon and suppress missing state");
        match &vm.ext.flicks[0] {
            (id, Flick::State { state, icon }) => {
                assert_eq!(*id, prop1);
                assert_eq!(state, "flash");
                assert!(icon.as_deref().is_some_and(|p| p.ends_with("runtime_flick.dmi")), "got {icon:?}");
            }
            _ => panic!("expected Flick::State for prop1"),
        }
        match &vm.ext.flicks[1] {
            (id, Flick::State { state, icon }) => {
                assert_eq!(*id, prop2);
                assert_eq!(state, "flash");
                assert!(icon.as_deref().is_some_and(|p| p.ends_with("runtime_flick.dmi")), "got {icon:?}");
            }
            _ => panic!("expected Flick::State for prop2"),
        }
    }

    #[test]
    fn prompt_optional_enforces_per_client_cap_and_cancel_eviction() {
        let (_dir, mut vm) = test_world();
        let (client, _rx) = connect(&mut vm);
        let outcomes: Rc<RefCell<Vec<Option<Value>>>> = Rc::new(RefCell::new(Vec::new()));

        for _ in 0..MAX_CLIENT_PROMPTS {
            let slot = outcomes.clone();
            assert!(vm.run_task(move |vm| {
                let res = vm.prompt_optional(
                    &Value::Ref(client),
                    "text",
                    &Value::str("q"),
                    &Value::str("t"),
                    &[],
                    None,
                    true,
                )?;
                slot.borrow_mut().push(res);
                Ok(Value::Null)
            }).is_none());
        }
        assert_eq!(vm.client_pending_prompts(client), MAX_CLIENT_PROMPTS);

        // One more prompt beyond MAX_CLIENT_PROMPTS immediately returns Ok(None) without suspending.
        let overflow = vm.run_task(move |vm| {
            let res = vm.prompt_optional(
                &Value::Ref(client),
                "text",
                &Value::str("overflow"),
                &Value::str("t"),
                &[],
                None,
                true,
            )?;
            Ok(match res {
                None => Value::Num(1.0),
                Some(_) => Value::Num(0.0),
            })
        }).unwrap().unwrap();
        assert_eq!(overflow.as_num(), Some(1.0));
        assert_eq!(vm.client_pending_prompts(client), MAX_CLIENT_PROMPTS);

        // Cancelling all prompts immediately empties `vm.prompts` and wakes tasks cleanly to None.
        vm.cancel_client_prompts(client);
        assert_eq!(vm.client_pending_prompts(client), 0);
        assert!(vm.prompts.is_empty());
        vm.tick();
        vm.tick();
        assert_eq!(outcomes.borrow().len(), MAX_CLIENT_PROMPTS);
        assert!(outcomes.borrow().iter().all(Option::is_none));
    }

    #[test]
    fn prompt_optional_supports_native_file_sound_icon_and_color_prompts() {
        let (_dir, mut vm) = test_world();
        let (client, rx) = connect(&mut vm);
        vm.clients.get_mut(&client).unwrap().native = Some(Default::default());

        for kind in ["file", "sound", "icon", "color"] {
            let outcome = vm.run_task(move |vm| {
                let res = vm.prompt_optional(
                    &Value::Ref(client),
                    kind,
                    &Value::str("msg"),
                    &Value::str("title"),
                    &[],
                    None,
                    true,
                )?;
                Ok(match res {
                    None => Value::Num(1.0),
                    Some(_) => Value::Num(0.0),
                })
            });
            assert!(outcome.is_none(), "native prompt kind={kind} must suspend awaiting client reply");
            let prompt_id = vm.prompt_seq;
            let state = vm.prompts.get(&prompt_id).expect("PromptState registered");
            assert_eq!(state.is_color, kind == "color");
            assert_eq!(state.upload_token.is_some(), kind != "color");
            let sent: Vec<Json> = rx
                .try_iter()
                .filter_map(|s| serde_json::from_str::<Json>(&s).ok())
                .collect();
            let prompt_msg = sent
                .iter()
                .find(|m| m["t"] == "prompt" && m["id"].as_u64() == Some(prompt_id))
                .expect("prompt message emitted");
            assert_eq!(prompt_msg["kind"], kind);
            // Cancel cleanly so the next iteration starts fresh.
            vm.handle_input(client, &json!({"t": "prompt_reply", "id": prompt_id, "value": null}).to_string());
            vm.tick();
            vm.tick();
            assert!(vm.prompts.is_empty());
        }
    }

    #[test]
    fn icon_states_preserves_order_dedups_large_dmi_caches_and_invalidates() {
        use crate::icons::{encode_dmi, Icon, Sprite};

        let dir = tempfile::tempdir().unwrap();
        let mut states = Vec::with_capacity(650);
        let mut expected = Vec::with_capacity(600);
        for i in 0..600 {
            let name = format!("state_{i:04}");
            expected.push(name.clone());
            states.push((name.clone(), Sprite::empty(4, 4)));
            // Interleave duplicate movement-state entries to verify first-seen order & O(1) dedup.
            if i % 12 == 0 {
                let mut mov = Sprite::empty(4, 4);
                mov.movement = true;
                states.push((name, mov));
            }
        }
        let dmi = Icon { w: 4, h: 4, states };
        let dmi_path = dir.path().join("many_states.dmi");
        let dmi_str = dmi_path.to_string_lossy().into_owned();
        std::fs::write(&dmi_path, encode_dmi(&dmi).unwrap()).unwrap();

        let dme = dir.path().join("icon_states_test.dme");
        std::fs::write(
            &dme,
            "/world\n    maxx = 1\n    maxy = 1\n    maxz = 1\n/obj/prop\n",
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        let mut frame = Frame::new(Value::Null, Value::Null);
        let read_names = |v: Value| -> Vec<String> {
            let Value::List(list) = v else { panic!("icon_states must return a list") };
            let out: Vec<String> = list.borrow().items.iter().map(|it| match it {
                Value::Text(t) => t.as_str().to_owned(),
                other => panic!("expected text state name, got {other:?}"),
            }).collect();
            out
        };

        // 1. Cold call populates ICON_STATES_CACHE and preserves exact order & dedup.
        let res_val = Value::Resource(dmi_str.clone().into());
        let first = vm.ext_ui(&mut frame, "icon_states", &[res_val.clone()]).unwrap().unwrap();
        assert_eq!(read_names(first.clone()), expected);

        // Mutating the returned DM list must NOT corrupt the cached entry!
        if let Value::List(list) = &first {
            list.borrow_mut().items.push(Value::str("mutated_extra"));
        }

        // 2. Warm cache hit via both Resource and atom.icon returns clean unmutated list.
        let second = vm.ext_ui(&mut frame, "icon_states", &[res_val.clone()]).unwrap().unwrap();
        assert_eq!(read_names(second), expected);
        let prop = vm.instantiate(vm.find_type("/obj/prop").unwrap()).unwrap();
        vm.gc_assign_own_sym(prop, sym::ICON, res_val.clone());
        let via_atom = vm.ext_ui(&mut frame, "icon_states", &[Value::Ref(prop)]).unwrap().unwrap();
        assert_eq!(read_names(via_atom), expected);

        // 3. Mutable /icon object bypasses static cache and reflects in-place Insert immediately.
        let icon_val = vm.native_icon(&[res_val.clone()]).unwrap();
        let icon_id = icon_val.as_ref().unwrap();
        let extra = vm.native_icon(&[Value::Resource(dmi_str.clone().into()), Value::str("state_0000")]).unwrap();
        vm.icon_method(icon_id, "Insert", &[extra, Value::str("inserted_live")]).unwrap();
        let mut expected_with_live = expected.clone();
        expected_with_live.push("inserted_live".into());
        let live_names = vm.ext_ui(&mut frame, "icon_states", &[icon_val]).unwrap().unwrap();
        assert_eq!(read_names(live_names), expected_with_live);

        // 4. Invalidating the file on disk bumps icon_cache_epoch and refreshes ICON_STATES_CACHE.
        let updated = Icon {
            w: 4,
            h: 4,
            states: vec![("alpha".into(), Sprite::empty(4, 4)), ("beta".into(), Sprite::empty(4, 4))],
        };
        std::fs::write(&dmi_path, encode_dmi(&updated).unwrap()).unwrap();
        crate::icons::invalidate(&dmi_str);
        let refreshed = vm.ext_ui(&mut frame, "icon_states", &[res_val]).unwrap().unwrap();
        assert_eq!(read_names(refreshed), vec!["alpha".to_string(), "beta".to_string()]);
    }

    #[test]
    fn resolve_win_clients_dedups_large_client_list_in_order() {
        let (_dir, mut vm) = test_world();
        let mut clients = Vec::new();
        for i in 0..24 {
            let (tx, _rx) = mpsc::channel();
            let login = Login {
                key: format!("Player{i}"),
                locale: "en".into(),
                address: "127.0.0.1".into(),
                token: String::new(),
                cid: String::new(),
                view_delta: false,
            };
            clients.push(vm.connect(&login, WsOut::from_channel(tx)));
        }
        // Build a list with 48 entries (each client repeated twice out of order).
        let mut list_vals: Vec<Value> = clients.iter().copied().map(Value::Ref).collect();
        list_vals.extend(clients.iter().rev().copied().map(Value::Ref));
        let resolved = vm.resolve_win_clients(&Value::list(list_vals)).unwrap();
        assert_eq!(resolved, clients);
    }
}
