use serde_json::json;
use crate::interp::*;
use crate::value::*;
use super::context_menu::{accepts_null, has_prompt, is_pure_num, must_be_listed};
use super::native_questions::NativeCall;

impl Vm {
    pub(super) fn resolve_native_ref(&self, client: ObjId, mob: ObjId, spec: &serde_json::Value) -> Option<(Option<ObjId>, Value, Option<String>)> {
        match spec["kind"].as_str()? {
            "null" => Some((None, Value::Null, None)),
            "text" => {
                let s = spec["v"].as_str()?;
                Some((None, Value::str(s), Some(s.to_string())))
            }
            "ref" => {
                let wire = u32::try_from(spec["id"].as_u64()?).ok()?;
                let id = self.clients.get(&client)?.native.as_ref()?.wire_object(wire)?;
                if self.obj(id).is_none() { return None; }
                // Check mob and HUD screen before `view_contains` so HUD hovers/clicks
                // never trigger a full LOS `client_map()` scan or `client_screen()` alloc.
                if !(id == mob
                    || self.client_screen_contains(client, id)
                    || (self.view_contains(client, id) && self.visible_to(mob, id)))
                {
                    return None;
                }
                Some((Some(id), Value::Ref(id), None))
            }
            "area" => {
                let id = ObjId(u32::try_from(spec["id"].as_u64()?).ok()?);
                let seen = self.obj(id).is_some_and(|o| o.kind == Kind::Area)
                    && self.view_contains(client, id)
                    && self.visible_to(mob, id);
                seen.then_some((Some(id), Value::Ref(id), None))
            }
            "turf" => {
                let raw_x = spec["x"].as_i64()?;
                let raw_y = spec["y"].as_i64()?;
                let place = self
                    .clients
                    .get(&client)
                    .and_then(|c| c.native.as_ref())
                    .and_then(|native| native.turf_place(raw_x, raw_y))
                    .or_else(|| {
                        let eye = self
                            .obj(client)
                            .and_then(|c| c.vars.get_sym(sym::EYE))
                            .and_then(Value::as_ref)
                            .unwrap_or(mob);
                        let (_, _, z) = self.coords(eye).or_else(|| self.coords(mob))?;
                        Some((i32::try_from(raw_x).ok()?, i32::try_from(raw_y).ok()?, z))
                    })?;
                let &turf = self.grid.get(&place)?;
                let in_view = self.view_contains(client, turf);
                if !in_view || !self.visible_to(mob, turf) {
                    return None;
                }
                Some((Some(turf), Value::Ref(turf), None))
            }
            "turf_number" => {
                let turf = self.turf_by_number(u32::try_from(spec["id"].as_u64()?).ok()?)?;
                let in_view = self.view_contains(client, turf);
                (in_view && self.visible_to(mob, turf)).then_some((Some(turf), Value::Ref(turf), None))
            }
            _ => None,
        }
    }

    fn resolve_native_mouse_loc(
        &self,
        client: ObjId,
        mob: ObjId,
        target_id: Option<ObjId>,
        spec: &serde_json::Value,
    ) -> Option<(Option<ObjId>, Value, Option<String>)> {
        let is_hud = target_id.is_some_and(|oid| {
            self.client_screen_contains(client, oid)
                && self.obj(oid).is_some_and(|o| o.loc.is_none())
        });
        if is_hud && spec["kind"].as_str() != Some("text") {
            return Some((None, Value::Null, None));
        }
        self.resolve_native_pointed(client, mob, spec)
    }

    /// What a mouse event points at. DreamDaemon takes whatever the client names, here it has to be on the client's map.
    fn resolve_native_pointed(&self, client: ObjId, mob: ObjId, spec: &serde_json::Value) -> Option<(Option<ObjId>, Value, Option<String>)> {
        let on_map = || {
            let native = self.clients.get(&client)?.native.as_ref().filter(|_| !super::native_view::native_strict_los())?;
            let id = match spec["kind"].as_str()? {
                "ref" => native.wire_object(u32::try_from(spec["id"].as_u64()?).ok()?).filter(|&id| native.has_movable(id))?,
                "turf" => *self.grid.get(&native.turf_place(spec["x"].as_i64()?, spec["y"].as_i64()?)?)?,
                _ => return None,
            };
            // Invisible opacity/luminosity blockers are streamed to the map for
            // sight/lighting, but must remain non-clickable unless visible to `mob`.
            let obj = self.obj(id)?;
            let inv = obj.vars.get_sym(sym::INVISIBILITY).and_then(Value::as_num).unwrap_or(0.0);
            if inv >= 101.0 || !self.visible_to(mob, id) {
                return None;
            }
            Some((Some(id), Value::Ref(id), None))
        };
        on_map().or_else(|| self.resolve_native_ref(client, mob, spec))
    }

    pub(super) fn describe_native_click(&self, client: ObjId, mob: ObjId, msg: &serde_json::Value, refused: Option<&str>) -> String {
        let spec = &msg[refused.unwrap_or("target")];
        let id = match spec["kind"].as_str() {
            Some("ref") => spec["id"].as_u64().and_then(|n| u32::try_from(n).ok())
                .and_then(|wire| self.clients.get(&client)?.native.as_ref()?.wire_object(wire)),
            Some("turf") => {
                let raw_x = spec["x"].as_i64();
                let raw_y = spec["y"].as_i64();
                raw_x.zip(raw_y).and_then(|(x, y)| {
                    let place = self
                        .clients
                        .get(&client)
                        .and_then(|c| c.native.as_ref())
                        .and_then(|n| n.turf_place(x, y))
                        .or_else(|| {
                            let eye = self
                                .obj(client)
                                .and_then(|c| c.vars.get_sym(sym::EYE))
                                .and_then(Value::as_ref)
                                .unwrap_or(mob);
                            let (_, _, z) = self.coords(eye).or_else(|| self.coords(mob))?;
                            Some((i32::try_from(x).ok()?, i32::try_from(y).ok()?, z))
                        })?;
                    self.grid.get(&place).copied()
                })
            }
            _ => None,
        };
        let what = match id.and_then(|id| Some((id, self.obj(id)?))) {
            Some((id, o)) => format!(
                "{} own={} screen={} view={} visible={}", self.type_path(o.ty), id == mob, self.client_screen_contains(client, id),
                self.view_contains(client, id), self.visible_to(mob, id),
            ),
            None => "nothing by that number".into(),
        };
        let verdict = refused.map_or("passed on".into(), |part| format!("REFUSED for its {part}"));
        format!("{} {verdict}: {spec} is {what}", msg["t"].as_str().unwrap_or(""))
    }

    fn resolve_native_params(msg: &serde_json::Value) -> String {
        if let Some(raw) = msg["raw_params"].as_str() {
            raw.chars().take(512).collect()
        } else {
            Self::mouse_params(msg)
        }
    }

    /// Zero-allocation check for whether `id` is currently in `client.screen`.
    fn client_screen_contains(&self, client: ObjId, id: ObjId) -> bool {
        if self.obj(id).is_none() {
            return false;
        }
        match self.obj(client).and_then(|c| c.vars.get_sym(sym::SCREEN)) {
            Some(Value::List(l)) => l.borrow().items.iter().any(|v| v.as_ref() == Some(id)),
            _ => false,
        }
    }

    /// O(1) zero-allocation equivalent of `atoms_in_bounds_positioned(eye, ...).contains(&cand)`:
    /// true iff `cand` is a live turf inside the bounds, an atom located directly on such a turf,
    /// or a multi-tile movable (`bound_locs`) overlapping such a turf.
    fn atom_in_view_bounds(
        &self,
        eye_coords: Option<(i32, i32, i32)>,
        bounds: (i32, i32, i32, i32),
        cand: ObjId,
    ) -> bool {
        let Some((cx, cy, cz)) = eye_coords else {
            return false;
        };
        let (min_dx, max_dx, min_dy, max_dy) = bounds;
        let left = cx + min_dx;
        let right = cx + max_dx;
        let bottom = cy + min_dy;
        let top = cy + max_dy;
        let turf_ok = |t: ObjId| -> bool {
            let Some(to) = self.obj(t) else {
                return false;
            };
            if to.kind != Kind::Turf {
                return false;
            }
            let (tx, ty, tz) = to.xyz;
            tz == cz
                && tx >= left
                && tx <= right
                && ty >= bottom
                && ty <= top
                && self.grid.get(&(tx, ty, tz)) == Some(&t)
        };
        let Some(o) = self.obj(cand) else {
            return false;
        };
        if o.kind == Kind::Turf {
            return turf_ok(cand);
        }
        if o.loc.is_some_and(turf_ok) {
            return true;
        }
        self.ext
            .bound_locs
            .get(&cand)
            .is_some_and(|extra| extra.iter().copied().any(turf_ok))
    }

    /// Resolve an on-screen mouse target and its BYOND location.
    pub(super) fn mouse_target(&self, client: ObjId, mob: ObjId, id: ObjId) -> Option<(Value, Value)> {
        if id.0 == 0 {
            return Some((Value::Null, Value::Null));
        }
        self.obj(id)?;
        let on_hud = |cand: ObjId| {
            self.obj(cand).is_some_and(|o| {
                matches!(o.vars.get_sym(sym::SCREEN_LOC), Some(Value::Text(loc)) if !loc.is_empty())
            }) && self.visible_to(mob, cand)
                && self.client_screen_contains(client, cand)
        };
        if on_hud(id) {
            return Some((Value::Ref(id), Value::Null));
        }
        let anchor_on_hud = |anchor: ObjId| {
            on_hud(anchor)
                || (self.visible_to(mob, anchor)
                    && self.mouse_visual_root(anchor, crate::appearance::MAX_DEPTH, &on_hud).is_some())
        };
        // A HUD-anchored `override = 1` client.image is emitted as a standard screen row
        // keyed by the image's own ID; clicks on it resolve cleanly to its HUD anchor.
        if let Some(anchor) = self.published_image_anchor(client, id) {
            let obj = self.obj(id)?;
            let is_override = obj.vars.get_sym(sym::OVERRIDE).is_some_and(Value::truthy);
            let img_inv = obj.vars.get_sym(sym::INVISIBILITY).and_then(Value::as_num).unwrap_or(0.0);
            let img_mo = obj.vars.get_sym(sym::MOUSE_OPACITY).and_then(Value::as_num).unwrap_or(1.0);
            if is_override && img_inv <= 100.0 && img_mo != 0.0 && anchor_on_hud(anchor) {
                let target = if !on_hud(anchor)
                    && self.obj(anchor).is_some_and(|o| {
                        let flags = o.vars.get_sym(sym::VIS_FLAGS).and_then(Value::as_num).unwrap_or(0.0) as i32;
                        flags & crate::appearance::VIS_INHERIT_ID != 0
                    })
                {
                    self.mouse_visual_root(anchor, crate::appearance::MAX_DEPTH, &on_hud).unwrap_or(anchor)
                } else {
                    anchor
                };
                let target_mo = self
                    .obj(target)?
                    .vars
                    .get_sym(sym::MOUSE_OPACITY)
                    .and_then(Value::as_num)
                    .unwrap_or(1.0);
                if target_mo != 0.0 {
                    return Some((Value::Ref(target), Value::Null));
                }
                return None;
            }
        }
        if !self.visible_to(mob, id) {
            return None;
        }
        let eye = self.obj(client)?.vars.get_sym(sym::EYE).and_then(Value::as_ref).unwrap_or(mob);
        let eye_coords = self.coords(eye);
        let (rx, ry) = self.client_view_extent(client);
        let view_now = self.caches.view_time.unwrap_or(self.time);
        let (min_dx, max_dx, min_dy, max_dy) =
            self.client_eye_tile_shift(client, self.world_icon_size(), view_now);
        let bounds = (-rx + min_dx, rx + max_dx, -ry + min_dy, ry + max_dy);
        let in_world = |cand: ObjId| self.atom_in_view_bounds(eye_coords, bounds, cand);
        let image_anchor = |parent| -> Option<(ObjId, bool)> {
            let anchor = self.published_image_anchor(client, parent)?;
            if anchor_on_hud(anchor) {
                Some((anchor, true))
            } else if in_world(anchor) && self.visible_to(mob, anchor) {
                Some((anchor, false))
            } else {
                None
            }
        };
        let (root, vis_turf_loc) = if in_world(id) {
            (id, None)
        } else {
            let obj = self.obj(id)?;
            let flags = obj.vars.get_sym(sym::VIS_FLAGS).and_then(Value::as_num).unwrap_or(0.0) as i32;
            let is_world_turf = obj.kind == Kind::Turf && self.grid.get(&obj.xyz) == Some(&id);
            if (!obj.kind.is_movable() && !is_world_turf)
                || flags & crate::appearance::VIS_INHERIT_ID != 0
                || obj.vars.get_sym(sym::MOUSE_OPACITY).and_then(Value::as_num) == Some(0.0)
            {
                return None;
            }
            let is_root = |parent: ObjId| {
                on_hud(parent)
                    || (self.view_contains(client, parent) && in_world(parent) && self.visible_to(mob, parent))
                    || image_anchor(parent).is_some()
            };
            if let Some(root) = self.mouse_visual_root(id, crate::appearance::MAX_DEPTH, &is_root) {
                (root, is_world_turf.then_some(id))
            } else if obj.kind.is_movable() {
                // Movables standing on a turf shown inside a secondary map's `vis_contents`
                // (e.g. AI multi-cam popup windows) inherit clickability from that turf's
                // visual container when visible (`invisibility <= 0`, not `VIS_HIDE`).
                if flags & crate::appearance::VIS_HIDE != 0
                    || obj.vars.get_sym(sym::INVISIBILITY).and_then(Value::as_num).unwrap_or(0.0) > 0.0
                {
                    return None;
                }
                let turf_id = obj.loc?;
                let turf = self.obj(turf_id)?;
                if turf.kind != Kind::Turf || self.grid.get(&turf.xyz) != Some(&turf_id) {
                    return None;
                }
                let root = self.mouse_visual_root(turf_id, crate::appearance::MAX_DEPTH, &is_root)?;
                (root, Some(turf_id))
            } else {
                return None;
            }
        };
        let loc = if let Some(turf_id) = vis_turf_loc {
            Value::Ref(turf_id)
        } else if on_hud(root) {
            Value::Null
        } else if let Some((anchor, is_hud)) = image_anchor(root) {
            if is_hud {
                Value::Null
            } else {
                match self.obj(anchor).map(|o| o.kind) {
                    Some(Kind::Turf) => Value::Ref(anchor),
                    _ => self.obj(anchor).and_then(|o| o.loc).map(Value::Ref).unwrap_or(Value::Null),
                }
            }
        } else {
            match self.obj(root).map(|o| o.kind) {
                Some(Kind::Turf) => Value::Ref(root),
                _ => self.obj(root).and_then(|o| o.loc).map(Value::Ref).unwrap_or(Value::Null),
            }
        };
        Some((Value::Ref(id), loc))
    }

    /// A private image can own clickable vis_contents, e.g. SPLURT radial menu slices.
    /// Its current membership and its last published row must belong to this client.
    pub(super) fn published_image_anchor(&self, client: ObjId, image: ObjId) -> Option<ObjId> {
        let obj = self.obj(image)?;
        if !self.has_type_flag(obj.ty, tflags::IMAGE) || !self.view_contains(client, image) {
            return None;
        }
        let Value::List(images) = self.obj(client)?.vars.get_sym(sym::IMAGES)? else { return None };
        if !images.borrow().contains(&Value::Ref(image)) {
            return None;
        }
        obj.vars.get_sym(sym::LOC)?.as_ref()
    }

    pub(super) fn mouse_visual_root(&self, child: ObjId, depth: u32, is_root: &impl Fn(ObjId) -> bool) -> Option<ObjId> {
        if depth == 0 {
            return None;
        }
        let obj = self.obj(child)?;
        let flags = obj.vars.get_sym(sym::VIS_FLAGS).and_then(Value::as_num).unwrap_or(0.0) as i32;
        if obj.kind == Kind::Area || flags & crate::appearance::VIS_HIDE != 0
            || obj.vars.get_sym(sym::INVISIBILITY).and_then(Value::as_num).is_some_and(|n| n >= 101.0)
        {
            return None;
        }
        let parents = self.vis_locs_lists.get(&child)?.borrow();
        let scan_limit = if obj.kind == Kind::Turf { 512 } else { crate::appearance::MAX_LAYERS };
        for parent in parents.items.iter().filter_map(Value::as_ref) {
            let Some(parent_obj) = self.obj(parent) else { continue };
            let visible_child = self.vis_contents_lists.get(&parent).is_some_and(|list| {
                list.borrow().items.iter().filter_map(Value::as_ref).take(scan_limit).any(|id| id == child)
            });
            if !visible_child {
                continue;
            }
            if parent_obj.vars.get_sym(sym::INVISIBILITY).and_then(Value::as_num).is_some_and(|n| n >= 101.0) {
                continue;
            }
            if is_root(parent) {
                return Some(parent);
            }
            if let Some(root) = self.mouse_visual_root(parent, depth - 1, is_root) {
                return Some(root);
            }
        }
        None
    }

    fn mouse_params(msg: &serde_json::Value) -> String {
        let button = match msg["button"].as_str() {
            Some("right") => "right",
            Some("middle") => "middle",
            _ => "left",
        };
        let mut params = format!("icon-x={};icon-y={};{button}=1;button={button}", msg["ix"].as_i64().unwrap_or(16), msg["iy"].as_i64().unwrap_or(16));
        if let (Some(vx), Some(vy)) = (msg["vx"].as_i64(), msg["vy"].as_i64()) {
            params += &format!(";vis-x={vx};vis-y={vy}");
        }
        for m in ["shift", "ctrl", "alt"] {
            if msg[m].as_bool() == Some(true) {
                params += &format!(";{m}=1");
            }
        }
        if let Some(sl) = msg["sl"].as_str() {
            let sl: String = sl
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | ',' | '-' | '+' | '_' | '.' | '[' | ']'))
                .take(96)
                .collect();
            params += &format!(";screen-loc={sl}");
        }
        params
    }

    fn mouse_control(msg: &serde_json::Value) -> Value {
        if let Some(raw) = msg["control"].as_str() {
            let clean: String = raw
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '[' | ']'))
                .take(96)
                .collect();
            if !clean.is_empty() {
                return Value::str(&clean);
            }
        }
        Value::str("mapwindow.map")
    }

    pub(super) fn replay_tick_ms(&self) -> u64 {
        (self.time.max(0.0) * 100.0).round() as u64
    }

    fn replay_atom_name(&self, id: ObjId) -> String {
        let Some(obj) = self.obj(id) else {
            return String::new();
        };
        if let Some(Value::Text(t)) = obj.vars.get_sym(sym::NAME) {
            let flat = t.flat();
            if !flat.trim().is_empty() {
                return flat.to_string();
            }
        }
        self.type_path(obj.ty)
            .rsplit('/')
            .next()
            .unwrap_or("")
            .to_owned()
    }

    fn replay_parse_click_mods(
        msg: &serde_json::Value,
        raw_params: Option<&str>,
    ) -> (&'static str, bool, bool, bool) {
        let mut button = match msg["button"].as_str() {
            Some("right") => "right",
            Some("middle") => "middle",
            _ => "left",
        };
        let mut shift = msg["shift"].as_bool() == Some(true);
        let mut ctrl = msg["ctrl"].as_bool() == Some(true);
        let mut alt = msg["alt"].as_bool() == Some(true);
        if let Some(raw) = raw_params {
            for part in raw.split([';', '&']) {
                let Some((k, v)) = part.split_once('=') else {
                    continue;
                };
                let k = k.trim();
                let v = v.trim();
                let truthy = !v.is_empty() && v != "0" && !v.eq_ignore_ascii_case("false");
                if k.eq_ignore_ascii_case("button") {
                    if v.eq_ignore_ascii_case("right") {
                        button = "right";
                    } else if v.eq_ignore_ascii_case("middle") {
                        button = "middle";
                    } else if v.eq_ignore_ascii_case("left") {
                        button = "left";
                    }
                } else if k.eq_ignore_ascii_case("right") && truthy {
                    button = "right";
                } else if k.eq_ignore_ascii_case("middle") && truthy {
                    button = "middle";
                } else if k.eq_ignore_ascii_case("shift") && truthy {
                    shift = true;
                } else if k.eq_ignore_ascii_case("ctrl") && truthy {
                    ctrl = true;
                } else if k.eq_ignore_ascii_case("alt") && truthy {
                    alt = true;
                }
            }
        }
        (button, shift, ctrl, alt)
    }

    fn replay_extract_tgui_topic(
        &self,
        client: ObjId,
        params: &Value,
        hsrc: &Value,
    ) -> Option<(
        String,
        String,
        String,
        Option<serde_json::Map<String, serde_json::Value>>,
    )> {
        let Value::List(l) = params else {
            return None;
        };
        let param_str = |key: &str| -> Option<String> {
            let b = l.borrow();
            match b.assoc.get(&Value::str(key).key())? {
                Value::Text(t) => Some(t.flat().to_string()),
                Value::Num(n) => Some(crate::text::fmt_num(*n)),
                _ => None,
            }
        };
        let obj_str_var = |id: ObjId, name: &str| -> Option<String> {
            let o = self.obj(id)?;
            let Value::Text(t) = o.vars.get(&self.syms, name)? else {
                return None;
            };
            let s = t.flat();
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        };
        let lookup_client_tgui_interface = |win_id: &str| -> Option<String> {
            if win_id.is_empty() {
                return None;
            }
            let co = self.obj(client)?;
            let Value::List(wins) = co.vars.get(&self.syms, "tgui_windows")? else {
                return None;
            };
            let win_ref = wins.borrow().assoc.get(&Value::str(win_id).key())?.as_ref()?;
            let win_obj = self.obj(win_ref)?;
            let ui_ref = win_obj
                .vars
                .get(&self.syms, "locked_by")
                .and_then(Value::as_ref)
                .or_else(|| win_obj.vars.get(&self.syms, "active_ui").and_then(Value::as_ref))?;
            obj_str_var(ui_ref, "interface")
        };

        let is_tgui_param = param_str("tgui").as_deref() == Some("1");
        let hsrc_id = hsrc.as_ref();
        let hsrc_is_tgui = hsrc_id.is_some_and(|id| {
            self.obj(id)
                .is_some_and(|o| self.type_path(o.ty).to_ascii_lowercase().contains("tgui"))
        });
        if !is_tgui_param && !hsrc_is_tgui {
            return None;
        }
        let window_id = param_str("window_id").unwrap_or_default();
        let payload_json = param_str("payload")
            .filter(|s| s.len() <= 8192)
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok());
        let typ_raw = param_str("type");
        let mut is_type_action = false;
        let action = if let Some(ref typ) = typ_raw {
            let t = typ.trim();
            if let Some(rest) = t.strip_prefix("act/").or_else(|| t.strip_prefix("ACT/")) {
                rest.to_owned()
            } else if t.eq_ignore_ascii_case("action") {
                is_type_action = true;
                payload_json
                    .as_ref()
                    .and_then(|v| v.get("action").and_then(|a| a.as_str()).map(str::to_owned))
                    .filter(|a| {
                        !a.is_empty()
                            && a.len() <= 64
                            && a.bytes().all(|b| {
                                b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'/' | b'.')
                            })
                    })
                    .unwrap_or_default()
            } else {
                String::new()
            }
        } else {
            param_str("action").unwrap_or_default()
        };
        if action.is_empty() {
            return None;
        }
        let interface = param_str("interface")
            .filter(|s| !s.is_empty())
            .or_else(|| hsrc_id.and_then(|id| obj_str_var(id, "interface")))
            .or_else(|| lookup_client_tgui_interface(&window_id))
            .unwrap_or_default();

        let mut raw_params = serde_json::Map::new();
        if let Some(serde_json::Value::Object(obj)) = payload_json {
            if is_type_action {
                if let Some(serde_json::Value::Object(inner)) = obj.get("params") {
                    for (k, v) in inner {
                        raw_params.insert(k.clone(), v.clone());
                    }
                }
                for (k, v) in obj {
                    if !k.eq_ignore_ascii_case("action") && !k.eq_ignore_ascii_case("params") {
                        raw_params.entry(k).or_insert(v);
                    }
                }
            } else {
                for (k, v) in obj {
                    raw_params.insert(k, v);
                }
            }
        }
        {
            let b = l.borrow();
            for item in &b.items {
                let Value::Text(kt) = item else {
                    continue;
                };
                let ks_flat = kt.flat();
                let ks = ks_flat.as_ref();
                if matches!(
                    ks.to_ascii_lowercase().as_str(),
                    "tgui" | "window_id" | "payload" | "interface" | "action" | "type" | "src"
                ) {
                    continue;
                }
                if raw_params.contains_key(ks) {
                    continue;
                }
                let Some(v) = b.assoc.get(&item.key()) else {
                    continue;
                };
                let jval = match v {
                    Value::Text(t) => Some(serde_json::Value::String(t.flat().to_string())),
                    Value::Num(n) if n.is_finite() => {
                        serde_json::Number::from_f64(f64::from(*n)).map(serde_json::Value::Number)
                    }
                    _ => None,
                };
                if let Some(val) = jval {
                    raw_params.insert(ks.to_owned(), val);
                }
            }
        }
        let opt_params = (!raw_params.is_empty()).then_some(raw_params);
        Some((window_id, interface, action, opt_params))
    }

    /// Everything a client sends goes through here; treat it as hostile.
    pub fn handle_input(&mut self, client: ObjId, raw: &str) {
        if crate::replay::is_recording() {
            crate::replay::record_raw_input(self, client, raw);
        }
        let Ok(msg) = serde_json::from_str::<serde_json::Value>(raw) else { return };
        // The action itself still reads the old value, as in DreamDaemon.
        if self.dispatch_input(client, &msg) {
            self.note_client_action(client);
        }
    }

    fn note_client_action(&mut self, client: ObjId) {
        if let Some(conn) = self.clients.get_mut(&client) {
            conn.last_action = self.time;
        }
    }

    fn dispatch_input(&mut self, client: ObjId, msg: &serde_json::Value) -> bool {
        if msg["t"] == "movement_trace" {
            if let Some(enabled) = msg["enabled"].as_bool() {
                if let Some(conn) = self.clients.get(&client) {
                    let capture = msg["transportCapture"].as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
                    conn.out.set_view_capture(if enabled { capture } else { 0 });
                }
                self.subscribe_move_trace(client, enabled);
            }
            return false;
        }
        if msg["t"] == "native_question" {
            self.answer_native_question(client, msg);
            return false;
        }
        match msg["t"].as_str() {
            Some("winget_reply") => {
                // Only this client's own pending winget; accept even when client.mob
                // is transiently null (e.g. during /client/New() or mob swaps).
                let id = msg["id"].as_u64().unwrap_or(0);
                if let (Some((owner, slot)), Some(values)) = (self.wingets.get_mut(&id), msg["values"].as_object()) {
                    if *owner == client {
                        let values = values.iter().take(64).map(|(k, v)| {
                            let value = if k == "sounds" {
                                let sounds = v.as_array().into_iter().flatten().take(64).filter_map(|sound| {
                                    let sound = sound.as_object()?;
                                    let mut clean = serde_json::Map::new();
                                    if let Some(file) = sound.get("file").and_then(|v| v.as_str()) {
                                        clean.insert("file".into(), serde_json::Value::String(file.chars().take(256).collect()));
                                    }
                                    for key in ["channel", "repeat", "status", "offset", "len", "wait"] {
                                        if let Some(number) = sound.get(key).and_then(|v| v.as_number()) {
                                            clean.insert(key.into(), serde_json::Value::Number(number.clone()));
                                        }
                                    }
                                    Some(serde_json::Value::Object(clean))
                                }).collect();
                                serde_json::Value::Array(sounds)
                            } else {
                                serde_json::Value::String(v.as_str().unwrap_or("").chars().take(65536).collect())
                            };
                            (k.chars().take(128).collect(), value)
                        }).collect();
                        *slot = Some(values);
                    }
                }
                return false;
            }
            Some("prompt_reply") => {
                // Accept the first valid reply from the connection that owns the prompt,
                // even when client.mob is transiently null.
                let id = msg["id"].as_u64().unwrap_or(0);
                if let Some(prompt) = self.prompts.get_mut(&id).filter(|prompt| prompt.client == client && prompt.answer.is_none()) {
                    if let Some(expected_token) = prompt.upload_token.as_deref() {
                        match msg.get("value") {
                            Some(serde_json::Value::Null) if prompt.cancelable || msg["denied"] == true => {
                                prompt.answer = Some(Value::Null);
                            }
                            Some(serde_json::Value::String(tok)) => {
                                if crate::prompt_upload::tokens_eq(expected_token, tok) {
                                    if let Some(rel_path) = crate::prompt_upload::take_uploaded(id, tok) {
                                        prompt.answer = Some(Value::Resource(ResourceFile::Filesystem(rel_path.into())));
                                    }
                                }
                            }
                            _ => {}
                        }
                    } else if prompt.is_color {
                        match msg.get("value") {
                            Some(serde_json::Value::Null) if prompt.cancelable => {
                                prompt.answer = Some(Value::Null);
                            }
                            Some(serde_json::Value::String(value)) => {
                                prompt.answer = Some(
                                    crate::natives::normalize_prompt_hex_color(value)
                                        .map(|hex| Value::str(&hex))
                                        .unwrap_or(Value::Null),
                                );
                            }
                            _ => {}
                        }
                    } else {
                        match msg.get("value") {
                            Some(serde_json::Value::Null) if prompt.cancelable => prompt.answer = Some(Value::Null),
                            Some(serde_json::Value::String(value)) => {
                                let answer: String = value.chars().take(4096).collect();
                                if prompt.choices.is_empty() || prompt.choices.contains(&answer) {
                                    prompt.answer = Some(Value::str(&answer));
                                }
                            }
                            _ => {}
                        }
                    }
                }
                return false;
            }
            Some("sight") => {
                if let Some(shade) = msg["shade"].as_bool() {
                    let needs_refresh = if let Some(c) = self.clients.get_mut(&client) {
                        if c.out.set_sight_shade(shade) {
                            if let Some(snap) = c.last_snapshot.as_mut() {
                                snap.invalidate_los();
                                true
                            } else {
                                false
                            }
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    if needs_refresh {
                        self.send_views_for(Some(client));
                    }
                }
                return false;
            }
            _ => {}
        }
        if matches!(msg["t"].as_str(), Some("move" | "native_verb" | "command" | "topic" | "native_click" | "native_dblclick"
            | "native_mouse_down" | "native_mouse_up" | "native_mouse_drop")) {
            if let Some(native) = self.clients.get_mut(&client).and_then(|c| c.native.as_mut()) { native.note_action(); }
        }
        let Some(mob) = self.client_mob(client) else { return false };
        let usr = Value::Ref(mob);
        let mut resolve_cmd: Option<(Vec<String>, bool)> = None;
        let mut track_early_view = false;
        let mut counts_as_action = true;
        // (target, owner, proc, args): the call runs as its own task.
        let call: (Value, Option<dm::objtree::NodeIndex>, String, Vec<(Option<String>, Value)>) = match msg["t"].as_str() {
            Some("move") => {
                let dir = msg["dir"].as_i64().unwrap_or(0) as i32;
                if ![1, 2, 4, 8, 5, 6, 9, 10].contains(&dir) {
                    return false;
                }
                let pre_pose = self.early_view_snapshot_pose(client);
                if self.coords(mob).is_some() {
                    if let Some(seq)=msg["seq"].as_u64().and_then(|n|u32::try_from(n).ok()) {
                        if let Some(c)=self.clients.get_mut(&client){c.last_input_seq=Some(seq);}
                    }
                }
                self.direction_input(client, mob, dir);
                self.maybe_flush_early_client_view(client, pre_pose);
                return true;
            }
            Some("native_verb") => {
                let Some(id) = msg["id"].as_u64().and_then(|v| u16::try_from(v).ok()) else { return false };
                let Some(NativeCall { verb, holder, exec_owner, is_atom_target }) = self.native_verb_call(client, mob, id, msg) else { return false };
                let Some(raw_args) = msg["args"].as_array() else { return false };
                let Some(params) = self.verb_parameters(exec_owner, &verb.proc) else { return false };
                if raw_args.len() != verb.args.len() || raw_args.len() != params.len() { return false; }
                let Some(native) = self.clients.get(&client).and_then(|c| c.native.as_ref()) else { return false };
                let Some(args) = raw_args.iter().zip(params).enumerate()
                    .map(|(i, (raw, param))| {
                        self.native_verb_argument(client, mob, param, verb.args[i].0, native.list_index(id, i), raw).map(|value| (None, value))
                    })
                    .collect::<Option<Vec<_>>>()
                else {
                    return false;
                };
                if let Some(native) = self.clients.get_mut(&client).and_then(|c| c.native.as_mut()) {
                    for (i, raw) in raw_args.iter().enumerate() {
                        native.answers.spend(raw, native.list_index(id, i), mob);
                    }
                }
                let check_in_list = args.iter().zip(params).any(|((_, value), param)| must_be_listed(param, value));
                if check_in_list {
                    let proc_name = verb.proc;
                    let verb_owner = verb.owner;
                    let accepted = std::rc::Rc::new(std::cell::Cell::new(true));
                    let accepted_in_task = accepted.clone();
                    self.top_level(move |vm| {
                        let _roots = crate::gc::TemporaryRoots::new(vm);
                        for (_, v) in &args {
                            vm.gc_push_root(v.clone());
                        }
                        if !vm.validate_native_verb_in_lists(client, mob, holder, exec_owner, verb_owner, &proc_name, is_atom_target, &args)? {
                            accepted_in_task.set(false);
                            return Ok(Value::Null);
                        }
                        if crate::replay_visual::capturing_inputs() {
                            let first_arg = args.first().and_then(|(_, v)| match v {
                                Value::Text(t) => Some(t.flat().to_string()),
                                _ => None,
                            });
                            crate::replay_visual::record_input_verb(
                                vm.replay_tick_ms(),
                                mob.0,
                                &proc_name,
                                first_arg.as_deref(),
                                None,
                            );
                        }
                        let target = Value::Ref(holder);
                        let target_ty = vm.obj(holder).map(|o| o.ty);
                        if let Some((ty, idx)) = target_ty
                            .filter(|&t| !vm.is_subtype(t, exec_owner))
                            .and_then(|_| vm.find_proc(exec_owner, &proc_name))
                        {
                            vm.invoke(ty, idx, &proc_name, target, usr, args)
                        } else {
                            vm.call_proc(target, &proc_name, args, usr)
                        }
                    });
                    return accepted.get();
                }
                if crate::replay_visual::capturing_inputs() {
                    let first_arg = args.first().and_then(|(_, v)| match v {
                        Value::Text(t) => Some(t.flat().to_string()),
                        _ => None,
                    });
                    crate::replay_visual::record_input_verb(
                        self.replay_tick_ms(),
                        mob.0,
                        &verb.proc,
                        first_arg.as_deref(),
                        None,
                    );
                }
                (Value::Ref(holder), Some(exec_owner), verb.proc, args)
            }
            Some(kind @ ("cmd" | "command")) => 'arm: {
                track_early_view = true;
                // "cmd": a verb from the verb panel; "command": a raw command
                // line as a skin or browser window sends it (`uiclose "id"`).
                let (verb, text_arg): (String, String) = if kind == "cmd" {
                    (msg["verb"].as_str().unwrap_or("").to_string(), msg["arg"].as_str().unwrap_or("").chars().take(512).collect())
                } else {
                    let line: String = msg["text"].as_str().unwrap_or("").chars().take(512).collect();
                    let line = line.trim();
                    let (v, rest) = line.split_once(' ').unwrap_or((line, ""));
                    (v.to_string(), rest.trim().to_string())
                };
                // The mob's verbs first, then the client's own (BYOND looks at both).
                let client_ty = self.obj(client).unwrap().ty;
                let found = self
                    .find_object_verb(mob, &verb)
                    .map(|(n, o)| (Value::Ref(mob), n, o))
                    .or_else(|| self.find_object_verb(client, &verb).map(|(n, o)| (Value::Ref(client), n, o)));
                let raw_verb_cmd = verb.clone();
                if found.is_none() {
                    if let Some(dir) = direction_command(&verb) {
                        let pre_pose = self.early_view_snapshot_pose(client);
                        self.direction_input(client, mob, dir);
                        self.maybe_flush_early_client_view(client, pre_pose);
                        return true;
                    }
                    // A command no verb understands goes to client.Command() when the game defines it.
                    let mut t = Some(client_ty);
                    while let Some(ty) = t {
                        if self.type_has_code_proc(ty, "Command") {
                            if crate::replay_visual::capturing_inputs() {
                                crate::replay_visual::record_input_verb(
                                    self.replay_tick_ms(),
                                    mob.0,
                                    &raw_verb_cmd,
                                    (!text_arg.is_empty()).then_some(text_arg.as_str()),
                                    None,
                                );
                            }
                            let line = if text_arg.is_empty() { verb.clone() } else { format!("{verb} {text_arg}") };
                            break 'arm (Value::Ref(client), None, "Command".to_string(), vec![(None, Value::str(&line))]);
                        }
                        t = self.parent_type_of(ty);
                    }
                }
                let Some((target, verb, owner)) = found else {
                    if kind == "cmd" {
                        self.send(client, json!({ "t": "msg", "text": format!("Unknown verb: {verb}") }));
                    }
                    // DreamDaemon resets inactivity on any non-empty command line, even if no verb matches.
                    return kind == "command" && !verb.is_empty();
                };
                if crate::replay_visual::capturing_inputs() {
                    let first_arg = (!text_arg.is_empty()).then_some(text_arg.as_str());
                    if crate::replay_visual::canonical_gameplay_verb(&raw_verb_cmd, first_arg).is_some() {
                        crate::replay_visual::record_input_verb(
                            self.replay_tick_ms(),
                            mob.0,
                            &raw_verb_cmd,
                            first_arg,
                            None,
                        );
                    } else {
                        crate::replay_visual::record_input_verb(
                            self.replay_tick_ms(),
                            mob.0,
                            &verb,
                            first_arg,
                            None,
                        );
                    }
                }
                let Some(params) = self.verb_parameters(owner, &verb) else { return false; };
                // Words of the command line; "quoted text" is one word.
                let mut words: Vec<String> = Vec::new();
                let mut rest = text_arg.trim();
                while !rest.is_empty() {
                    if let Some(r) = rest.strip_prefix('"') {
                        let end = r.find('"').unwrap_or(r.len());
                        words.push(r[..end].to_string());
                        rest = r.get(end + 1..).unwrap_or("").trim_start();
                    } else {
                        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                        words.push(rest[..end].to_string());
                        rest = rest[end..].trim_start();
                    }
                }
                let args: Vec<(Option<String>, Value)> = if params.is_empty() {
                    // No declared parameters: the words still arrive in `args`
                    // (tg's structured verbs read them from there). Unquoted
                    // text is one argument.
                    if text_arg.trim().is_empty() {
                        Vec::new()
                    } else if !text_arg.trim_start().starts_with('"') {
                        vec![(None, Value::str(text_arg.trim()))]
                    } else {
                        words.iter().map(|w| (None, Value::str(w))).collect()
                    }
                } else {
                    let raw_args: Vec<String> = match params.len() {
                        // One non-pure-numeric parameter takes the whole line.
                        1 if !is_pure_num(&params[0]) => {
                            if text_arg.trim().is_empty() {
                                Vec::new()
                            } else {
                                vec![text_arg.trim().trim_matches('"').to_string()]
                            }
                        }
                        n => words.into_iter().take(n).collect(),
                    };
                    let missing = &params[raw_args.len()..];
                    let needs_prompt = missing.iter().any(|p| !accepts_null(p) && has_prompt(p));
                    if needs_prompt && self.client_pending_prompts(client) > 0 {
                        return false;
                    }
                    resolve_cmd = Some((raw_args, needs_prompt));
                    Vec::new()
                };
                (target, Some(owner), verb, args)
            }
            Some(kind @ ("native_click" | "native_dblclick" | "native_mouse_down" | "native_mouse_up")) => {
                if self.clients.get(&client).is_none_or(|c| c.native.is_none()) { return false; }
                let target = self.resolve_native_pointed(client, mob, &msg["target"]);
                let location = target.as_ref().and_then(|(id, ..)| self.resolve_native_mouse_loc(client, mob, *id, &msg["loc"]));
                if crate::byond_native::click_stats() {
                    let refused = if target.is_none() { Some("target") } else if location.is_none() { Some("loc") } else { None };
                    eprintln!("[native-click] {}", self.describe_native_click(client, mob, msg, refused));
                }
                let (obj_opt, object, location) = match (target, location) {
                    (Some((obj_opt, object, _)), Some((_, location, _))) => (obj_opt, object, location),
                    // Mirror browser `mouse_up`: still invoke `client.MouseUp()` with `(null, null)`
                    // if the target died, left view, or the button was released outside the map,
                    // so full-auto weapons and hold actions never get stuck.
                    _ if kind == "native_mouse_up" => (None, Value::Null, Value::Null),
                    _ => return false,
                };
                let control = match msg["control"].as_str() {
                    Some(c) => c,
                    None if kind == "native_mouse_up" => "",
                    None => return false,
                };
                let params = Self::resolve_native_params(msg);
                let proc_name = match kind {
                    "native_click" => "Click",
                    "native_dblclick" => "DblClick",
                    "native_mouse_down" => "MouseDown",
                    _ => "MouseUp",
                };
                if crate::replay_visual::capturing_inputs()
                    && matches!(kind, "native_click" | "native_dblclick")
                {
                    if let Some(target_id) = obj_opt {
                        let (button, shift, ctrl, alt) = Self::replay_parse_click_mods(msg, Some(&params));
                        let is_hud = matches!(location, Value::Null);
                        let target_name = self.replay_atom_name(target_id);
                        let hud_name = if is_hud { target_name.as_str() } else { "" };
                        crate::replay_visual::record_input_click(
                            self.replay_tick_ms(),
                            mob.0,
                            target_id.0,
                            button,
                            shift,
                            ctrl,
                            alt,
                            is_hud,
                            hud_name,
                            &target_name,
                        );
                    }
                }
                (
                    Value::Ref(client),
                    None,
                    proc_name.into(),
                    vec![(None, object), (None, location), (None, Value::str(control)), (None, Value::str(&params))],
                )
            }
            Some("native_mouse_hover") => {
                if self.clients.get(&client).is_none_or(|c| c.native.is_none()) { return false; }
                let Some((obj_opt, object, _)) = self.resolve_native_pointed(client, mob, &msg["target"]) else { return false };
                let Some((loc_opt, location, loc_text)) = self.resolve_native_mouse_loc(client, mob, obj_opt, &msg["loc"]) else { return false };
                let Some(control) = msg["control"].as_str() else { return false };
                let params = Self::resolve_native_params(msg);
                let prev_hover = self
                    .clients
                    .get(&client)
                    .and_then(|c| c.native.as_ref())
                    .and_then(|n| n.hover.clone());
                let proc_name = if prev_hover.as_ref().is_some_and(|h| h.obj == obj_opt && h.control == control) {
                    "MouseMove"
                } else {
                    if let Some(native) = self.clients.get_mut(&client).and_then(|c| c.native.as_mut()) {
                        native.hover = Some(super::native_view::NativeHover {
                            obj: obj_opt,
                            loc: loc_opt,
                            loc_text,
                            control: control.to_string(),
                            params: params.clone(),
                        });
                    }
                    if let Some(prev) = prev_hover {
                        if prev.obj.is_none_or(|id| self.obj(id).is_some()) {
                            let prev_obj = prev.obj.map(Value::Ref).unwrap_or(Value::Null);
                            let prev_loc = if let Some(lid) = prev.loc.filter(|id| self.obj(*id).is_some()) {
                                Value::Ref(lid)
                            } else if let Some(text) = prev.loc_text {
                                Value::str(&text)
                            } else {
                                Value::Null
                            };
                            let exit_args = vec![
                                (None, prev_obj),
                                (None, prev_loc),
                                (None, Value::str(&prev.control)),
                                (None, Value::str(&params)),
                            ];
                            let exit_usr = usr.clone();
                            self.top_level(move |vm| vm.call_proc(Value::Ref(client), "MouseExited", exit_args, exit_usr));
                        }
                    }
                    "MouseEntered"
                };
                (
                    Value::Ref(client),
                    None,
                    proc_name.into(),
                    vec![(None, object), (None, location), (None, Value::str(control)), (None, Value::str(&params))],
                )
            }
            Some("native_mouse_left") => {
                let Some(prev) = self.clients.get_mut(&client).and_then(|c| c.native.as_mut()).and_then(|n| n.hover.take()) else { return false };
                if prev.obj.is_some_and(|id| self.obj(id).is_none()) { return false; }
                let object = prev.obj.map_or(Value::Null, Value::Ref);
                let location = match (prev.loc.filter(|&id| self.obj(id).is_some()), prev.loc_text) {
                    (Some(id), _) => Value::Ref(id),
                    (None, Some(text)) => Value::str(&text),
                    _ => Value::Null,
                };
                let args = [object, location, Value::str(&prev.control), Value::str(&prev.params)];
                (Value::Ref(client), None, "MouseExited".into(), args.map(|arg| (None, arg)).to_vec())
            }
            Some("native_mouse_wheel") => {
                if self.clients.get(&client).is_none_or(|c| c.native.is_none()) { return false; }
                let Some((obj_opt, object, _)) = self.resolve_native_pointed(client, mob, &msg["target"]) else { return false };
                let Some((_, location, _)) = self.resolve_native_mouse_loc(client, mob, obj_opt, &msg["loc"]) else { return false };
                let Some(dx) = msg["dx"].as_f64() else { return false };
                let Some(dy) = msg["dy"].as_f64() else { return false };
                let control = msg["control"].as_str().map(Value::str).unwrap_or(Value::Null);
                let params = Self::resolve_native_params(msg);
                (
                    Value::Ref(client),
                    None,
                    "MouseWheel".into(),
                    vec![
                        (None, object),
                        (None, Value::Num(dx as f32)),
                        (None, Value::Num(dy as f32)),
                        (None, location),
                        (None, control),
                        (None, Value::str(&params)),
                    ],
                )
            }
            Some(kind @ ("native_mouse_drag" | "native_mouse_drop")) => {
                if self.clients.get(&client).is_none_or(|c| c.native.is_none()) { return false; }
                let Some((src_opt, src, _)) = self.resolve_native_pointed(client, mob, &msg["src"]) else { return false };
                let Some((_, src_loc, _)) = self.resolve_native_mouse_loc(client, mob, src_opt, &msg["src_loc"]) else { return false };
                let over_res = self.resolve_native_pointed(client, mob, &msg["over"]);
                let over_loc_res = over_res.as_ref().and_then(|(id, ..)| self.resolve_native_mouse_loc(client, mob, *id, &msg["over_loc"]));
                let (over_opt, over, over_loc) = match (over_res, over_loc_res) {
                    (Some((over_opt, over, _)), Some((_, over_loc, _))) => (over_opt, over, over_loc),
                    _ if kind == "native_mouse_drop" => (None, Value::Null, Value::Null),
                    _ => return false,
                };
                let src_ctrl = msg["src_control"].as_str().map(Value::str).unwrap_or(Value::Null);
                let over_ctrl = msg["over_control"].as_str().map(Value::str).unwrap_or(Value::Null);
                let params = Self::resolve_native_params(msg);
                let proc_name = if kind == "native_mouse_drag" { "MouseDrag" } else { "MouseDrop" };
                if kind == "native_mouse_drop" && crate::replay_visual::capturing_inputs() {
                    if let (Some(from_id), Some(to_id)) = (src_opt, over_opt) {
                        crate::replay_visual::record_input_drag(
                            self.replay_tick_ms(),
                            mob.0,
                            from_id.0,
                            to_id.0,
                        );
                    }
                }
                (
                    Value::Ref(client),
                    None,
                    proc_name.into(),
                    vec![
                        (None, src),
                        (None, over),
                        (None, src_loc),
                        (None, over_loc),
                        (None, src_ctrl),
                        (None, over_ctrl),
                        (None, Value::str(&params)),
                    ],
                )
            }
            Some("click") => {
                let id = ObjId(msg["id"].as_u64().unwrap_or(0) as u32);
                // Clicks require a visible atom or this client's own HUD.
                let Some((object @ Value::Ref(target_id), location)) = self.mouse_target(client, mob, id) else { return false };
                let params = Self::mouse_params(msg);
                let control = Self::mouse_control(msg);
                let kind = if msg["double"].as_bool() == Some(true) { "DblClick" } else { "Click" };
                if crate::replay_visual::capturing_inputs() {
                    let (button, shift, ctrl, alt) = Self::replay_parse_click_mods(msg, None);
                    let is_hud = matches!(location, Value::Null);
                    let target_name = self.replay_atom_name(target_id);
                    let hud_name = if is_hud { target_name.as_str() } else { "" };
                    crate::replay_visual::record_input_click(
                        self.replay_tick_ms(),
                        mob.0,
                        target_id.0,
                        button,
                        shift,
                        ctrl,
                        alt,
                        is_hud,
                        hud_name,
                        &target_name,
                    );
                }
                (
                    Value::Ref(client),
                    None,
                    kind.into(),
                    vec![(None, object), (None, location), (None, control), (None, Value::str(&params))],
                )
            }
            Some("mouse_wheel") => {
                let id = ObjId(msg["id"].as_u64().unwrap_or(0) as u32);
                let Some((object, location)) = self.mouse_target(client, mob, id) else { return false };
                let dx = msg["dx"].as_f64().unwrap_or(0.0) as f32;
                let dy = msg["dy"].as_f64().unwrap_or(0.0) as f32;
                let params = Self::mouse_params(msg);
                let control = Self::mouse_control(msg);
                (
                    Value::Ref(client),
                    None,
                    "MouseWheel".into(),
                    vec![
                        (None, object),
                        (None, Value::Num(dx)),
                        (None, Value::Num(dy)),
                        (None, location),
                        (None, control),
                        (None, Value::str(&params)),
                    ],
                )
            }
            Some(kind @ ("mouse_down" | "mouse_up" | "mouse_drag" | "mouse_drop")) => {
                let id = ObjId(msg["id"].as_u64().unwrap_or(0) as u32);
                let (object, location) = match self.mouse_target(client, mob, id) {
                    Some(pair) => pair,
                    // A button release or drop must still invoke `client.MouseUp()` / `client.MouseDrop()`
                    // (with `null` over-object/over-location) even if the pointer ended off-target or the
                    // atom under the cursor was deleted or left view mid-flight; otherwise full-auto weapons
                    // stay stuck firing and HUD action-button drags never receive their drop notification.
                    None if matches!(kind, "mouse_up" | "mouse_drop") => (Value::Null, Value::Null),
                    None => return false,
                };
                let params = Self::mouse_params(msg);
                let control = Self::mouse_control(msg);
                if kind == "mouse_down" {
                    self.gc_retain(&object);
                    self.gc_retain(&location);
                    self.gc_retain(&control);
                    if let Some((old_object, old_location, old_control)) =
                        self.mouse_down.insert(client, (object.clone(), location.clone(), control.clone()))
                    {
                        self.gc_release(&old_object);
                        self.gc_release(&old_location);
                        self.gc_release(&old_control);
                    }
                }
                let (name, args) = if kind == "mouse_drag" || kind == "mouse_drop" {
                    let Some((src, src_loc, src_ctrl)) = self.mouse_down.get(&client).cloned() else { return false };
                    if kind == "mouse_drop" && crate::replay_visual::capturing_inputs() {
                        if let (Some(from_id), Some(to_id)) = (src.as_ref(), object.as_ref()) {
                            crate::replay_visual::record_input_drag(
                                self.replay_tick_ms(),
                                mob.0,
                                from_id.0,
                                to_id.0,
                            );
                        }
                    }
                    let name = if kind == "mouse_drag" { "MouseDrag" } else { "MouseDrop" };
                    (name, vec![src, object, src_loc, location, src_ctrl, control, Value::str(&params)])
                } else {
                    if kind == "mouse_up" {
                        if let Some((old_object, old_location, old_control)) = self.mouse_down.remove(&client) {
                            self.gc_release(&old_object);
                            self.gc_release(&old_location);
                            self.gc_release(&old_control);
                        }
                    }
                    let name = if kind == "mouse_down" { "MouseDown" } else { "MouseUp" };
                    (name, vec![object, location, control, Value::str(&params)])
                };
                (Value::Ref(client), None, name.into(), args.into_iter().map(|v| (None, v)).collect())
            }
            // The pointer moved onto a new object (client.MouseEntered), off one
            // (MouseExited), or over the same one (MouseMove).
            Some(kind @ ("mouse_entered" | "mouse_exited" | "mouse_move")) => {
                let id = ObjId(msg["id"].as_u64().unwrap_or(0) as u32);
                let params = Self::mouse_params(msg);
                let control = Self::mouse_control(msg);
                let (object, location) = match kind {
                    "mouse_entered" => {
                        let Some((object, location)) = self.mouse_target(client, mob, id) else {
                            return false;
                        };
                        let resolved_obj = object.as_ref();
                        let resolved_loc = location.as_ref();
                        let prev = self.clients.get_mut(&client).and_then(|c| {
                            let prev = c.ws_hover;
                            c.ws_hover = resolved_obj.map(|obj_id| crate::interp::WsHover {
                                raw_id: id,
                                object: obj_id,
                                location: resolved_loc,
                            });
                            prev
                        });
                        if let Some(prev) = prev {
                            if Some(prev.object) != resolved_obj && self.obj(prev.object).is_some() {
                                let prev_loc = prev
                                    .location
                                    .filter(|&lid| self.obj(lid).is_some())
                                    .map_or(Value::Null, Value::Ref);
                                let exit_args = vec![
                                    (None, Value::Ref(prev.object)),
                                    (None, prev_loc),
                                    (None, control.clone()),
                                    (None, Value::str(&params)),
                                ];
                                let exit_usr = usr.clone();
                                self.top_level(move |vm| {
                                    vm.call_proc(Value::Ref(client), "MouseExited", exit_args, exit_usr)
                                });
                            }
                        }
                        (object, location)
                    }
                    "mouse_exited" => {
                        if let Some((object, location)) = self.mouse_target(client, mob, id) {
                            let resolved_obj = object.as_ref();
                            if let Some(c) = self.clients.get_mut(&client) {
                                if c.ws_hover.is_some_and(|h| {
                                    h.raw_id == id || h.object == id || resolved_obj == Some(h.object)
                                }) {
                                    c.ws_hover = None;
                                }
                            }
                            (object, location)
                        } else {
                            let prev = self.clients.get_mut(&client).and_then(|c| {
                                if c.ws_hover.is_some_and(|h| h.raw_id == id || h.object == id) {
                                    c.ws_hover.take()
                                } else {
                                    None
                                }
                            });
                            let Some(prev) = prev else { return false };
                            if self.obj(prev.object).is_none() {
                                return false;
                            }
                            let loc = prev
                                .location
                                .filter(|&lid| self.obj(lid).is_some())
                                .map_or(Value::Null, Value::Ref);
                            (Value::Ref(prev.object), loc)
                        }
                    }
                    _ => {
                        let Some(pair) = self.mouse_target(client, mob, id) else {
                            return false;
                        };
                        pair
                    }
                };
                // Web/Native-shell emits synthetic mouse_entered/mouse_exited when sprites pass
                // under a stationary cursor; do not let those reset AFK timers.
                counts_as_action = kind == "mouse_move";
                let name = match kind {
                    "mouse_entered" => "MouseEntered",
                    "mouse_exited" => "MouseExited",
                    _ => "MouseMove",
                };
                let args = vec![object, location, control, Value::str(&params)];
                (Value::Ref(client), None, name.into(), args.into_iter().map(|v| (None, v)).collect())
            }
            // A legacy info panel tab picked: client.statpanel.
            Some("statpanel") => {
                let mut name: String = msg["name"].as_str().unwrap_or("").chars().take(64).collect();
                let is_native = self.clients.get(&client).is_some_and(|c| c.native.is_some());
                if is_native {
                    if let Some(mode) = msg["mode"].as_u64().and_then(|m| u8::try_from(m).ok()) {
                        self.set_native_stat_mode(client, mode);
                    }
                } else {
                    let tabs = self.clients.get(&client).map_or(&[][..], |c| c.stat_tabs.as_slice());
                    if tabs.iter().any(String::is_empty) && name == Self::bare_panel_label(tabs.iter()) {
                        name.clear();
                    }
                }
                self.select_stat_panel(client, &name);
                if is_native && self.stat_defined() {
                    self.refresh_stat(client);
                }
                return false;
            }
            // Clicking an object listed in an info panel: client.Click(object).
            Some("stat_click") => {
                let id = ObjId(msg["id"].as_u64().unwrap_or(0) as u32);
                if self.obj(id).is_none() || !self.clients.get(&client).is_some_and(|c| c.stat_ids.contains(&id)) {
                    return false;
                }
                if crate::replay_visual::capturing_inputs() {
                    let target_name = self.replay_atom_name(id);
                    crate::replay_visual::record_input_click(
                        self.replay_tick_ms(),
                        mob.0,
                        id.0,
                        "left",
                        false,
                        false,
                        false,
                        false,
                        "",
                        &target_name,
                    );
                }
                (Value::Ref(client), None, "Click".into(), vec![(None, Value::Ref(id)), (None, Value::Null), (None, Value::str("statwindow.stat")), (None, Value::str("left=1"))])
            }
            Some("topic") => {
                // A link clicked in a browse() window: "?src=[0x..]&a=b" or "byond://?...".
                // Keep well below MAX_WS_INPUT (1 MiB) while allowing large TGUI payloads
                // such as `asset_cache_preload_data=...`, and drop instead of truncating mid-JSON.
                const MAX_TOPIC_HREF: usize = 256 * 1024;
                let Some(href) = msg["href"].as_str() else { return false };
                if href.len() > MAX_TOPIC_HREF {
                    eprintln!(
                        "[topic] dropping oversized href ({} bytes > {MAX_TOPIC_HREF}) from client {:?}",
                        href.len(),
                        client
                    );
                    return false;
                }
                let query = href.trim_start_matches("byond://").trim_start_matches('?');
                let mut f = Frame::new(Value::Null, usr.clone());
                let params = match self.native_ext(&mut f, "params2list", &[Value::str(query)]) {
                    Ok(Some(v)) => v,
                    _ => return false,
                };
                let resolve_hsrc_text = |t: &crate::text::Text| -> Option<ObjId> {
                    let raw = t.flat();
                    crate::interp::parse_ref(&raw)
                        .filter(|id| self.obj(*id).is_some())
                        .or_else(|| {
                            let tag = match raw.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
                                Some(inner) if inner.contains(['%', '+']) => {
                                    std::borrow::Cow::Owned(crate::natives::url_decode(inner))
                                }
                                Some(inner) => std::borrow::Cow::Borrowed(inner),
                                None => std::borrow::Cow::Borrowed(raw.as_ref()),
                            };
                            self.tags.get(tag.as_ref()).copied().filter(|id| {
                                self.obj(*id).is_some_and(|o| {
                                    matches!(o.vars.get_sym(sym::TAG), Some(Value::Text(x)) if x.as_str() == tag)
                                })
                            })
                        })
                };
                let hsrc = match &params {
                    Value::List(l) => {
                        let src = l.borrow().assoc.get(&Value::str("src").key()).cloned().unwrap_or(Value::Null);
                        match src {
                            Value::Text(t) => resolve_hsrc_text(&t),
                            Value::List(src_list) => src_list
                                .borrow()
                                .items
                                .iter()
                                .find_map(|item| match item {
                                    Value::Text(t) => resolve_hsrc_text(t),
                                    _ => None,
                                }),
                            _ => None,
                        }
                        .map(Value::Ref)
                        .unwrap_or(Value::Null)
                    }
                    _ => Value::Null,
                };
                if crate::replay_visual::capturing_inputs() {
                    if let Some((window_id, interface, action, raw_params)) =
                        self.replay_extract_tgui_topic(client, &params, &hsrc)
                    {
                        crate::replay_visual::record_input_tgui(
                            self.replay_tick_ms(),
                            mob.0,
                            &window_id,
                            &interface,
                            &action,
                            raw_params.as_ref(),
                        );
                    }
                }
                (Value::Ref(client), None, "Topic".into(), vec![(None, Value::str(query)), (None, params), (None, hsrc)])
            }
            Some("locale") => {
                let loc = msg["locale"].as_str().unwrap_or("en");
                let hook_locale = self.has_localize_display_name_hook()
                    && !loc.is_empty()
                    && loc.len() <= 32
                    && loc.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
                if loc == "en" || self.catalogs.contains_key(loc) || hook_locale {
                    if let Some(c) = self.clients.get_mut(&client) {
                        c.locale = loc.to_string();
                        c.last_view.clear();
                        if let Some(last) = c.last_snapshot.take() {
                            c.spare_snapshot = Some(last);
                        }
                    }
                }
                return false;
            }
            Some(kind @ ("context_menu" | "invoke_obj_verb")) => {
                let Some(id) = msg["id"].as_u64().and_then(|id| u32::try_from(id).ok()).map(ObjId) else { return false };
                if kind == "context_menu" {
                    return self.send_context_menu(client, mob, id, msg);
                } else if let Some(name) = msg["proc"].as_str() {
                    let supplied_args: Option<Vec<String>> = msg["args"]
                        .as_array()
                        .filter(|a| !a.is_empty())
                        .map(|a| {
                            a.iter()
                                .take(16)
                                .map(|v| match v {
                                    serde_json::Value::String(s) => s.chars().take(512).collect(),
                                    serde_json::Value::Null => String::new(),
                                    serde_json::Value::Bool(b) => if *b { "1".into() } else { "0".into() },
                                    other => other.to_string().chars().take(512).collect(),
                                })
                                .collect()
                        });
                    if let Some(raw_args) = supplied_args {
                        if !self.popup_menus_enabled(client) {
                            return false;
                        }
                        let holder_id = msg["holder"]
                            .as_u64()
                            .and_then(|h| u32::try_from(h).ok())
                            .map(ObjId)
                            .unwrap_or(id);
                        let Some((proc_name, declared)) = self.find_object_verb(holder_id, name) else {
                            return false;
                        };
                        let Some(exec_owner) = self.resolve_verb_owner(holder_id, &proc_name, declared) else {
                            return false;
                        };
                        let mut access = super::context_menu::VerbAccess::new(self, client, mob);
                        if !access.has_verb(holder_id, &proc_name, exec_owner) {
                            return false;
                        }
                        resolve_cmd = Some((raw_args, true));
                        (Value::Ref(holder_id), Some(exec_owner), proc_name, Vec::new())
                    } else {
                        return self.invoke_context_verb(client, mob, id, name, msg["holder"].as_u64());
                    }
                } else {
                    return false;
                }
            }
            Some("inspect") => {
                let id = ObjId(msg["id"].as_u64().unwrap_or(0) as u32);
                self.handle_inspect(client, mob, id);
                return false;
            }
            Some("telemetry") => {
                let stats = self.server_stats_json();
                self.send(client, stats);
                return false;
            }
            _ => return false,
        };
        let (target, owner, proc_name, mut args) = call;
        let early_pre_pose = track_early_view
            .then(|| self.early_view_snapshot_pose(client))
            .flatten();
        self.top_level(move |vm| {
            let _roots = resolve_cmd.is_some().then(|| crate::gc::TemporaryRoots::new(vm));
            if let (Some((raw_args, needs_prompt)), Some(holder), Some(owner)) =
                (resolve_cmd, target.as_ref(), owner)
            {
                let Some(filled) = vm.resolve_command_arguments_with_refs(
                    client, mob, holder, owner, &proc_name, raw_args, needs_prompt,
                )? else {
                    return Ok(Value::Null);
                };
                args = filled.into_iter().map(|v| (None, v)).collect();
            }
            let target_ty = target.as_ref().and_then(|id| vm.obj(id)).map(|o| o.ty);
            if let Some((ty, idx)) = target_ty
                .and_then(|t| owner.filter(|&o| !vm.is_subtype(t, o)))
                .and_then(|o| vm.find_proc(o, &proc_name))
            {
                vm.invoke(ty, idx, &proc_name, target, usr, args)
            } else {
                vm.call_proc(target, &proc_name, args, usr)
            }
        });
        if early_pre_pose.is_some() {
            self.maybe_flush_early_client_view(client, early_pre_pose);
        }
        counts_as_action
    }

    /// Like `resolve_command_arguments`, but also matches explicit `[0x...]` DM object
    /// references (e.g. from SS14 `ExecuteVerb` `ObjectRef` arguments) directly against
    /// each parameter's allowed option list so identically-named atoms disambiguate cleanly.
    #[allow(clippy::too_many_arguments)]
    fn resolve_command_arguments_with_refs(
        &mut self,
        client: ObjId,
        mob: ObjId,
        holder: ObjId,
        owner: dm::objtree::NodeIndex,
        name: &str,
        raw_args: Vec<String>,
        ask: bool,
    ) -> RtResult<Option<Vec<Value>>> {
        if !raw_args.iter().any(|s| crate::interp::parse_ref(s).is_some()) {
            return self.resolve_command_arguments(client, mob, holder, owner, name, raw_args, ask);
        }
        let Some(params) = self.verb_parameters(owner, name) else {
            return Ok(None);
        };
        if ask && raw_args.len() < params.len() {
            let mut translated = raw_args;
            let mut probe_frame = Frame::new(Value::Ref(holder), Value::Ref(mob));
            for (param, raw) in params.iter().zip(translated.iter_mut()) {
                if let Some(ref_id) = crate::interp::parse_ref(raw) {
                    if let Some(options) =
                        self.collect_param_options(&mut probe_frame, param, client, mob)?
                    {
                        if let Some(matched) = options.iter().find(|v| v.as_ref() == Some(ref_id)) {
                            *raw = self.flat(matched).as_ref().to_owned();
                        }
                    }
                }
            }
            return self.resolve_command_arguments(
                client, mob, holder, owner, name, translated, ask,
            );
        }
        let mut frame = Frame::new(Value::Ref(holder), Value::Ref(mob));
        let mut args = Vec::with_capacity(params.len());
        let parse_finite = |s: &str| s.trim().parse::<f32>().ok().filter(|n| n.is_finite());
        for (param, raw) in params.iter().zip(raw_args.iter()) {
            let val = if let Some(options) =
                self.collect_param_options(&mut frame, param, client, mob)?
            {
                let matched = crate::interp::parse_ref(raw)
                    .and_then(|ref_id| options.iter().find(|v| v.as_ref() == Some(ref_id)))
                    .or_else(|| options.iter().find(|v| self.flat(v).as_ref() == raw))
                    .or_else(|| options.iter().find(|v| self.flat(v).eq_ignore_ascii_case(raw)));
                if let Some(m) = matched {
                    m.clone()
                } else if param.in_list.is_none() {
                    let t = param.input_type.unwrap_or(dm::ast::InputType::empty());
                    if let Some(n) =
                        t.contains(dm::ast::InputType::NUM).then(|| parse_finite(raw)).flatten()
                    {
                        Value::Num(n)
                    } else if t.intersects(
                        dm::ast::InputType::TEXT
                            | dm::ast::InputType::MESSAGE
                            | dm::ast::InputType::ANYTHING,
                    ) {
                        Value::str(raw)
                    } else if accepts_null(param) {
                        Value::Null
                    } else {
                        return Ok(None);
                    }
                } else if accepts_null(param) {
                    Value::Null
                } else {
                    return Ok(None);
                }
            } else if is_pure_num(param) {
                match parse_finite(raw) {
                    Some(n) => Value::Num(n),
                    None if accepts_null(param) => Value::Null,
                    None => return Ok(None),
                }
            } else if param.input_type.is_some_and(|t| {
                t.contains(dm::ast::InputType::NUM)
                    && t.intersects(dm::ast::InputType::TEXT | dm::ast::InputType::MESSAGE)
            }) {
                match parse_finite(raw) {
                    Some(n) => Value::Num(n),
                    None => Value::str(raw),
                }
            } else {
                Value::str(raw)
            };
            self.gc_push_root(val.clone());
            frame.insert_local(self.intern(&param.name), val.clone());
            args.push(val);
        }
        for param in &params[args.len()..] {
            args.push(if accepts_null(param) { Value::Null } else { Value::str("") });
        }
        let still_valid = self.client_mob(client) == Some(mob)
            && self.object_verbs(holder).iter().any(|(n, o)| n == name && *o == owner);
        Ok(still_valid.then_some(args))
    }

    /// A direction key or skin command: the game's client.North() and the like
    /// when it has one, else straight to client.Move().
    fn direction_input(&mut self, client: ObjId, mob: ObjId, dir: i32) {
        let usr = Value::Ref(mob);
        let name = direction_proc(dir);
        let sym = self.intern(name);
        let client_ty = self.obj(client).unwrap().ty;
        if let Some(proc_id) = self.resolve_proc_dispatch(client_ty, sym, name) {
            self.refresh_entry(proc_id);
            let e = &self.proc_entries[proc_id as usize];
            if e.has_code || e.is_user_empty || e.has_override {
                self.top_level(move |vm| vm.call_proc_pos(Value::Ref(client), sym, name, &[], usr));
                return;
            }
        }
        if dir == 0 || self.coords(mob).is_none() { return; }
        let target = self.player_step_target(mob, dir);
        self.top_level(move |vm| {
            vm.call_proc_pos(Value::Ref(client), sym::MOVE, "Move", &[target, Value::Num(dir as f32)], usr)
        });
    }

    pub fn server_stats_json(&self) -> serde_json::Value {
        let lag = self.tick_lag();
        json!({
            "t": "stats",
            "ticks": self.tick_count,
            "wt": self.time,
            "tick_ms": (self.last_tick_ms * 100.0).round() / 100.0,
            "avg_tick_ms": (self.avg_tick_ms * 100.0).round() / 100.0,
            "budget_ms": (lag * 100.0 * 100.0).round() / 100.0,
            "objs": self.objs.len().saturating_sub(self.deleted_count),
            "tasks": self.tasks.len(),
            "spawns": self.spawns.len(),
            "appearances": self.appearance_cache.len(),
            "icons": self.ext.icons.len(),
            "clients": self.clients.len(),
            "vm": {
                "enabled": self.vm_enabled,
                "compiled": self.vm_stats.compiled_ok,
                "fallback": self.vm_stats.compiled_fallback,
                "calls": self.vm_stats.vm_calls,
                "field_ic_hits": self.vm_stats.field_ic_hits,
                "field_ic_misses": self.vm_stats.field_ic_misses,
                "call_ic_hits": self.vm_stats.call_ic_hits,
                "call_ic_misses": self.vm_stats.call_ic_misses,
            }
        })
    }

    fn format_inspect_value(&self, v: &Value) -> String {
        fn trunc(mut s: String) -> String {
            if s.chars().count() > 160 {
                s = s.chars().take(157).collect::<String>() + "...";
            }
            s
        }
        match v {
            Value::LazyEmptyList => "/list[0]".into(),
            Value::EmptyListInitializer(_) | Value::ListTemplate(_) | Value::GlobalInitializer(_) => "initializer".into(),
            Value::Null => "null".into(),
            Value::DeletedSrc(id) => format!("#{} (deleted)", id.0),
            Value::Num(n) => crate::text::fmt_num(*n),
            Value::Text(t) => trunc(format!("{:?}", t.flat())),
            Value::Ref(id) => match self.obj(*id) {
                Some(o) => format!("#{} ({})", id.0, self.ty(o.ty).path),
                None => format!("#{} (deleted)", id.0),
            },
            Value::List(l) => match l.try_borrow() {
                Ok(b) => format!("/list[{}]", b.items.len()),
                Err(_) => "/list[...]".into(),
            },
            Value::Path(ty) => self.ty(*ty).path.clone(),
            Value::Resource(r) => trunc(format!("'{r}'")),
            Value::Icon(id) => format!("icon(#{})", id.0),
            Value::WorldLog => "world.log".into(),
            Value::Global => "global".into(),
            Value::ProcRef(_) => self.flat(v).to_string(),
            Value::Pointer(_) => "&ptr".into(),
            Value::External(e) => format!("{}:{}", e.0, e.1),
        }
    }

    pub(crate) fn inspect_atom_json(&mut self, client: ObjId, mob: ObjId, id: ObjId) -> serde_json::Value {
        if id.0 == 0 || self.obj(id).is_none() {
            return json!({ "t": "inspect_reply", "id": id.0, "error": "not_found" });
        }
        let in_last_view = self.view_contains(client, id);
        let authorized = id == mob || id == client || in_last_view || self.mouse_target(client, mob, id).is_some();
        if !authorized {
            return json!({ "t": "inspect_reply", "id": id.0, "error": "not_visible" });
        }
        let appearance = self.appearance_json(&Value::Ref(id), None, 0);
        let obj = self.obj(id).unwrap();
        let path = self.ty(obj.ty).path.clone();
        let kind = format!("{:?}", obj.kind);
        let loc = obj.loc.map(|l| l.0);
        let contents_count = obj.contents.len();
        let mut own_entries: Vec<(String, String)> = obj
            .vars
            .own
            .iter()
            .map(|(sym, val)| (self.syms.resolve(*sym).to_string(), self.format_inspect_value(val)))
            .collect();
        own_entries.sort_by(|a, b| a.0.cmp(&b.0));
        own_entries.truncate(64);
        let list_len = |vm: &mut Vm, var: &str| -> usize {
            match vm.get_var(&Value::Ref(id), var) {
                Ok(Value::List(l)) => l.try_borrow().map(|b| b.items.len()).unwrap_or(0),
                _ => 0,
            }
        };
        let overlays_count = list_len(self, "overlays");
        let underlays_count = list_len(self, "underlays");
        let name = self.get_var(&Value::Ref(id), "name").ok().map(|v| self.flat(&v).to_string()).unwrap_or_default();
        let icon = self.get_var(&Value::Ref(id), "icon").ok().map(|v| self.format_inspect_value(&v)).unwrap_or_default();
        let icon_state = self.get_var(&Value::Ref(id), "icon_state").ok().map(|v| self.flat(&v).to_string()).unwrap_or_default();
        let dir = self.get_var(&Value::Ref(id), "dir").ok().and_then(|v| v.as_num()).unwrap_or(2.0);
        let layer = self.get_var(&Value::Ref(id), "layer").ok().and_then(|v| v.as_num()).unwrap_or(2.0);
        let plane = self.get_var(&Value::Ref(id), "plane").ok().and_then(|v| v.as_num()).unwrap_or(0.0);
        let alpha = self.get_var(&Value::Ref(id), "alpha").ok().and_then(|v| v.as_num()).unwrap_or(255.0);
        let coords = self.coords(id).map(|(x, y, z)| [x, y, z]);
        let refcount = self.gc_counts.as_ref().map(|counts| counts.count(id));
        json!({
            "t": "inspect_reply",
            "id": id.0,
            "type": path,
            "kind": kind,
            "name": crate::text::strip_markers(&name),
            "coords": coords,
            "loc": loc,
            "contents": contents_count,
            "overlays": overlays_count,
            "underlays": underlays_count,
            "icon": icon,
            "state": icon_state,
            "dir": dir,
            "layer": layer,
            "plane": plane,
            "alpha": alpha,
            "refcount": refcount,
            "appearance": appearance,
            "vars": own_entries,
        })
    }

    fn handle_inspect(&mut self, client: ObjId, mob: ObjId, id: ObjId) {
        if !client_inspect_enabled() {
            self.send(
                client,
                json!({ "t": "inspect_reply", "id": id.0, "error": "forbidden" }),
            );
            return;
        }
        let reply = self.inspect_atom_json(client, mob, id);
        self.send(client, reply);
    }
}

/// The built-in skin commands behind the direction keys, 0 for `.center`.
fn direction_command(command: &str) -> Option<i32> {
    let name = command.strip_prefix('.')?;
    [0, 1, 2, 4, 8, 5, 6, 9, 10].into_iter().find(|&dir| direction_proc(dir).eq_ignore_ascii_case(name))
}

fn direction_proc(dir: i32) -> &'static str {
    match dir {
        1 => "North",
        2 => "South",
        4 => "East",
        8 => "West",
        5 => "Northeast",
        6 => "Southeast",
        9 => "Northwest",
        10 => "Southwest",
        _ => "Center",
    }
}

fn client_inspect_enabled() -> bool {
    crate::settings::env_var("DMRUN_ALLOW_INSPECT")
        .ok()
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fast::HashMap;
    use crate::net::Login;
    use dm::objtree::ObjectTree;

    fn test_vm(source: &str) -> Vm {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dir = tmp.path().to_path_buf();
        let dme = dir.join("test.dme");
        std::fs::write(&dme, "#include \"main.dm\"\n").unwrap();
        std::fs::write(dir.join("main.dm"), source).unwrap();
        let ctx: &'static mut dm::Context = Box::leak(Box::default());
        let ctx: &'static dm::Context = ctx;
        let pp = dm::preprocessor::Preprocessor::new(ctx, dme).expect("pp");
        let indents = dm::indents::IndentProcessor::new(ctx, pp.collect::<Vec<_>>());
        let mut parser = dm::parser::Parser::new(ctx, indents);
        parser.enable_procs();
        let (fatal, tree) = parser.parse_object_tree_2();
        assert!(!fatal);
        let tree: &'static ObjectTree = Box::leak(Box::new(tree));
        let mut vm = Vm::new(ctx, tree, dir, HashMap::default());
        vm.boot(&[]).expect("boot");
        vm
    }

    #[test]
    fn direction_input_honors_authored_pixel_steps_and_collision() {
        let mut vm = test_vm(r#"
/world
    maxx = 6
    maxy = 4
    maxz = 1
/mob
    icon = 'mob.dmi'
    density = 1
    bound_width = 16
    step_size = 8
    pixel_x = 2
/mob/Login()
    ..()
    loc = locate(2, 2, 1)
/client
    var/move_calls = 0
/client/Move(destination, direction)
    move_calls++
    return ..()
"#);
        let (tx, rx) = std::sync::mpsc::channel();
        let client = vm.connect(&Login { key: "Walker".into(), locale: "en".into(), token: String::new(),
            cid: String::new(), address: "127.0.0.1".into(), view_delta: false }, crate::net::WsOut::from_channel(tx));
        let mob = vm.client_mob(client).unwrap();
        let wall = *vm.grid.get(&(3, 2, 1)).unwrap();
        vm.set_var(&Value::Ref(wall), "density", Value::Num(1.0)).unwrap();
        let step = |vm: &mut Vm, dir| vm.handle_input(client, &format!(r#"{{"t":"move","dir":{dir}}}"#));
        let pos = |vm: &Vm| (vm.coords(mob).unwrap().0, vm.atom_bounds_i32(vm.obj(mob).unwrap()).0);
        for x in [8, 16, 16] {
            step(&mut vm, 4);
            assert_eq!(pos(&vm), (2, x));
        }
        vm.send_views();
        let view = rx.try_iter().filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .filter(|msg| msg["t"] == "view").last().unwrap();
        assert_eq!(view["eyeStep"], serde_json::json!([16, 0]));
        let row = view["atoms"].as_array().unwrap().iter().find(|row| row[0] == mob.0).unwrap();
        assert_eq!(row[5]["step"][0].as_f64(), Some(16.0));
        assert_eq!(row[5]["step"][1].as_f64(), Some(0.0));
        assert_eq!(row[5]["x"].as_f64(), Some(18.0));
        vm.set_var(&Value::Ref(wall), "density", Value::Num(0.0)).unwrap();
        step(&mut vm, 4);
        assert_eq!(pos(&vm), (2, 24));
        step(&mut vm, 4);
        assert_eq!(pos(&vm), (3, 0));
        assert_eq!(vm.get_var(&Value::Ref(client), "move_calls").unwrap().as_num(), Some(5.0));

        vm.set_var(&Value::Ref(vm.world), "movement_mode", Value::Num(1.0)).unwrap();
        step(&mut vm, 4);
        assert_eq!(pos(&vm), (4, 0));

        vm.set_var(&Value::Ref(vm.world), "movement_mode", Value::Num(0.0)).unwrap();
        let corner = *vm.grid.get(&(1, 1, 1)).unwrap();
        vm.set_var(&Value::Ref(mob), "loc", Value::Ref(corner)).unwrap();
        step(&mut vm, 5);
        assert_eq!(vm.coords(mob), Some((1, 1, 1)));
        let (sx, sy, ..) = vm.atom_bounds_i32(vm.obj(mob).unwrap());
        assert_eq!((sx, sy), (8, 8));
        step(&mut vm, 10);
        step(&mut vm, 10);
        assert_eq!(vm.coords(mob), Some((1, 1, 1)));
        let (sx, sy, ..) = vm.atom_bounds_i32(vm.obj(mob).unwrap());
        assert_eq!((sx, sy), (0, 0));
    }

    #[test]
    fn direction_input_runs_the_client_direction_procs() {
        let mut vm = test_vm(r#"
/world
    maxx = 6
    maxy = 6
    maxz = 1
/mob/Login()
    ..()
    loc = locate(2, 2, 1)
/mob/verb/dotted()
    set name = ".west"
    client.calls += "verb"
/client
    var/list/calls = list()
/client/Move(destination, direction)
    calls += "Move[direction]"
    return ..()
/client/North()
    calls += "North"
    return ..()
/client/South()
/client/Northeast()
    calls += "Northeast"
/client/Center()
    calls += "Center"
/client/Command(line)
    calls += "Command [line]"
/client/proc/take_calls()
    . = jointext(calls, ",")
    calls = list()
"#);
        let (tx, _rx) = std::sync::mpsc::channel();
        let client = vm.connect(&Login { key: "Walker".into(), locale: "en".into(), token: String::new(),
            cid: String::new(), address: "127.0.0.1".into(), view_delta: false }, crate::net::WsOut::from_channel(tx));
        let mob = vm.client_mob(client).unwrap();
        // Verify unoverridden /client/East takes the direct Move fast path rather than
        // dispatching through the built-in stub, while user-defined and user-empty overrides do.
        let client_ty = vm.obj(client).unwrap().ty;
        for (name, expected_override) in [("North", true), ("South", true), ("East", false)] {
            let sym = vm.intern(name);
            let id = vm.resolve_proc_dispatch(client_ty, sym, name).unwrap();
            let e = &vm.proc_entries[id as usize];
            assert_eq!(e.has_code || e.is_user_empty, expected_override, "{name}");
        }
        for (input, calls, pos) in [
            (r#"{"t":"move","dir":1,"seq":1}"#, "North,Move1", (2, 3, 1)),
            (r#"{"t":"move","dir":2,"seq":2}"#, "", (2, 3, 1)),
            (r#"{"t":"move","dir":4,"seq":3}"#, "Move4", (3, 3, 1)),
            (r#"{"t":"move","dir":5,"seq":4}"#, "Northeast", (3, 3, 1)),
            (r#"{"t":"command","text":".north"}"#, "North,Move1", (3, 4, 1)),
            (r#"{"t":"command","text":".south"}"#, "", (3, 4, 1)),
            (r#"{"t":"command","text":".SouthEast"}"#, "Move6", (4, 3, 1)),
            (r#"{"t":"command","text":".northeast"}"#, "Northeast", (4, 3, 1)),
            (r#"{"t":"command","text":".center"}"#, "Center", (4, 3, 1)),
            (r#"{"t":"command","text":".west"}"#, "verb", (4, 3, 1)),
            (r#"{"t":"command","text":"north"}"#, "Command north", (4, 3, 1)),
            (r#"{"t":"move","dir":13,"seq":5}"#, "", (4, 3, 1)),
        ] {
            vm.handle_input(client, input);
            let got = vm.call_proc(Value::Ref(client), "take_calls", vec![], Value::Null).unwrap();
            assert_eq!(vm.flat(&got).as_ref(), calls, "{input}");
            assert_eq!(vm.coords(mob), Some(pos), "{input}");
        }
        assert_eq!(vm.clients[&client].last_input_seq, Some(4));

        // Off the map only an overridden proc runs, and nothing is acknowledged.
        vm.relocate(mob, None);
        vm.handle_input(client, r#"{"t":"move","dir":5,"seq":6}"#);
        vm.handle_input(client, r#"{"t":"move","dir":4,"seq":7}"#);
        let got = vm.call_proc(Value::Ref(client), "take_calls", vec![], Value::Null).unwrap();
        assert_eq!(vm.flat(&got).as_ref(), "Northeast");
        assert_eq!(vm.clients[&client].last_input_seq, Some(4));
    }

    #[test]
    fn inactivity_counts_from_the_last_player_action() {
        for vm_enabled in [false, true] {
            let mut vm = test_vm(r#"
/world
    maxx = 3
    maxy = 3
    maxz = 1
    tick_lag = 0.5
/mob/Login()
    ..()
    loc = locate(2, 2, 1)
/client/var/in_topic
/client/Topic(href)
    in_topic = inactivity
/client/proc/idle()
    return inactivity
/client/proc/is_afk(limit)
    if(inactivity > limit)
        return inactivity
    return FALSE
/client/proc/try_write_self()
    try
        inactivity = 999
        return "wrote"
    catch(var/exception/E)
        return E.name
/mob/proc/idle()
    return client.inactivity
/mob/proc/hot_idle(rounds)
    var/last = 0
    for(var/i = 1 to rounds)
        last = client.inactivity
    return last
/mob/proc/try_write_ext()
    try
        client.inactivity = 999
        return "wrote"
    catch(var/exception/E)
        return E.name
/mob/proc/try_write_vars()
    try
        client.vars["inactivity"] = 999
        return "wrote"
    catch(var/exception/E)
        return E.name
/mob/proc/try_del_inactivity()
    try
        del(client.inactivity)
        return "deleted"
    catch(var/exception/E)
        return E.name
"#);
            vm.vm_enabled = vm_enabled;
            let (tx, _rx) = std::sync::mpsc::channel();
            let client = vm.connect(&Login { key: "Idler".into(), locale: "en".into(), token: String::new(),
                cid: String::new(), address: "127.0.0.1".into(), view_delta: false }, crate::net::WsOut::from_channel(tx));
            let mob = vm.client_mob(client).unwrap();
            let idle = |vm: &mut Vm| {
                let own = vm.call_proc(Value::Ref(client), "idle", vec![], Value::Null).unwrap().as_num();
                let through_mob = vm.call_proc(Value::Ref(mob), "idle", vec![], Value::Null).unwrap().as_num();
                let via_vars = vm.get_var(&Value::Ref(client), "inactivity").unwrap().as_num();
                assert_eq!(own, through_mob, "vm={vm_enabled}");
                assert_eq!(own, via_vars, "vm={vm_enabled}");
                own.unwrap()
            };
            let wait = |vm: &mut Vm| for _ in 0..10 { vm.tick(); };
            assert_eq!(idle(&mut vm), 0.0);
            wait(&mut vm);
            assert_eq!(idle(&mut vm), 5.0);

            // Warm bytecode + Cranelift JIT paths (when compiled with --features jit)
            // reading both bare `inactivity` and `client.inactivity`.
            for _ in 0..64 {
                assert_eq!(idle(&mut vm), 5.0, "vm={vm_enabled}");
                let hot = vm.call_proc(Value::Ref(mob), "hot_idle", vec![(None, Value::Num(32.0))], Value::Null).unwrap().as_num();
                assert_eq!(hot, Some(5.0), "vm={vm_enabled}");
            }
            let afk = vm.call_proc(Value::Ref(client), "is_afk", vec![(None, Value::Num(3.0))], Value::Null).unwrap();
            assert_eq!(afk.as_num(), Some(5.0));

            // Read-only guard: writes and del(client.inactivity) must fail and leave the computed value intact.
            for (target, proc_name) in [
                (client, "try_write_self"),
                (mob, "try_write_ext"),
                (mob, "try_write_vars"),
            ] {
                let res = vm.call_proc(Value::Ref(target), proc_name, vec![], Value::Null).unwrap();
                assert_eq!(vm.flat(&res).as_ref(), "Cannot write to client.inactivity.", "{proc_name} vm={vm_enabled}");
                assert_eq!(idle(&mut vm), 5.0, "{proc_name} vm={vm_enabled}");
            }
            let del_res = vm.call_proc(Value::Ref(mob), "try_del_inactivity", vec![], Value::Null).unwrap();
            assert_eq!(vm.flat(&del_res).as_ref(), "bad del", "vm={vm_enabled}");
            assert_eq!(idle(&mut vm), 5.0, "vm={vm_enabled}");

            // Replies, telemetry, malformed/spoofed inputs, and synthetic Web hover enter/exit do not reset inactivity.
            let turf_id = vm.grid.get(&(2, 2, 1)).copied().unwrap();
            let non_actions = [
                r#"{"t":"winget_reply","id":1,"values":{}}"#.to_string(),
                r#"{"t":"prompt_reply","id":1,"value":"x"}"#.to_string(),
                r#"{"t":"telemetry"}"#.to_string(),
                r#"{"t":"move","dir":99}"#.to_string(),
                r#"{"t":"command","text":""}"#.to_string(),
                r#"{"t":"topic"}"#.to_string(),
                r#"{"t":"native_mouse_hover"}"#.to_string(),
                r#"{"t":"native_click"}"#.to_string(),
                r#"{"t":"click","id":999999}"#.to_string(),
                r#"{"t":"mouse_drag","id":1}"#.to_string(),
                format!(r#"{{"t":"mouse_entered","id":{}}}"#, turf_id.0),
                format!(r#"{{"t":"mouse_exited","id":{}}}"#, turf_id.0),
            ];
            for msg in &non_actions {
                vm.handle_input(client, msg);
                assert_eq!(idle(&mut vm), 5.0, "{msg} vm={vm_enabled}");
            }

            // Accepted actions reset inactivity after the handler observes the prior value.
            vm.handle_input(client, r#"{"t":"topic","href":"?x=1"}"#);
            assert_eq!(vm.get_var(&Value::Ref(client), "in_topic").unwrap().as_num(), Some(5.0));
            assert_eq!(idle(&mut vm), 0.0);
            for action in [
                r#"{"t":"move","dir":1}"#.to_string(),
                r#"{"t":"command","text":"nosuchverb"}"#.to_string(),
                format!(r#"{{"t":"click","id":{}}}"#, turf_id.0),
                format!(r#"{{"t":"mouse_move","id":{}}}"#, turf_id.0),
            ] {
                wait(&mut vm);
                assert_eq!(idle(&mut vm), 5.0, "{action} vm={vm_enabled}");
                vm.handle_input(client, &action);
                assert_eq!(idle(&mut vm), 0.0, "{action} vm={vm_enabled}");
            }
        }
    }

    #[test]
    fn native_accepted_and_rejected_actions_inactivity() {
        let mut vm = test_vm(r#"
/world
    maxx = 3
    maxy = 3
    maxz = 1
    tick_lag = 0.5
/mob/Login()
    ..()
    loc = locate(2, 2, 1)
/client/proc/idle()
    return inactivity
"#);
        let (tx, _rx) = std::sync::mpsc::channel();
        let client = vm.connect(
            &Login {
                key: "NativeIdler".into(),
                locale: "en".into(),
                token: String::new(),
                cid: String::new(),
                address: "127.0.0.1".into(),
                view_delta: false,
            },
            crate::net::WsOut::from_native_channel(tx),
        );
        let wait = |vm: &mut Vm| for _ in 0..10 { vm.tick(); };
        let idle = |vm: &mut Vm| {
            vm.call_proc(Value::Ref(client), "idle", vec![], Value::Null)
                .unwrap()
                .as_num()
                .unwrap()
        };
        wait(&mut vm);
        assert_eq!(idle(&mut vm), 5.0);

        // Malformed / rejected native inputs must NOT reset inactivity.
        for rejected in [
            r#"{"t":"native_click"}"#,
            r#"{"t":"native_mouse_hover"}"#,
            r#"{"t":"native_click","target":{"kind":"ref","id":999999},"loc":{"kind":"turf","x":2,"y":2},"control":"mapwindow.map"}"#,
        ] {
            vm.handle_input(client, rejected);
            assert_eq!(idle(&mut vm), 5.0, "{rejected}");
        }

        // Real accepted native hover and click on a visible turf DO reset inactivity.
        for accepted in [
            r#"{"t":"native_mouse_hover","target":{"kind":"turf","x":2,"y":2},"loc":{"kind":"turf","x":2,"y":2},"control":"mapwindow.map","raw_params":""}"#,
            r#"{"t":"native_click","target":{"kind":"turf","x":2,"y":2},"loc":{"kind":"turf","x":2,"y":2},"control":"mapwindow.map","raw_params":"left=1"}"#,
        ] {
            vm.handle_input(client, accepted);
            assert_eq!(idle(&mut vm), 0.0, "{accepted}");
            wait(&mut vm);
            assert_eq!(idle(&mut vm), 5.0, "{accepted}");
        }
    }

    #[test]
    fn game_player_step_updates_geometry_without_changing_tile_membership() {
        let mut vm = test_vm(r#"
/world
    maxx = 6
    maxy = 4
    maxz = 1
/mob
    icon = 'mob.dmi'
/mob/Login()
    ..()
    if(!loc)
        loc = locate(2, 2, 1)
/mob/proc/update_step(x_offset, y_offset)
    return dmrun_set_player_step(src, x_offset, y_offset)
/mob/Move(destination, direction, glide_override = 0, update_dir = TRUE)
    if(glide_override || !update_dir || !destination || destination == loc)
        return FALSE
    loc = destination
    return update_step(-12, 3)
"#);
        let (tx, rx) = std::sync::mpsc::channel();
        let client = vm.connect(&Login { key: "CellWalker".into(), locale: "en".into(), token: String::new(),
            cid: String::new(), address: "127.0.0.1".into(), view_delta: false }, crate::net::WsOut::from_channel(tx));
        let mob = vm.client_mob(client).unwrap();
        let handle = Value::Ref(mob);
        let origin = *vm.grid.get(&(2, 2, 1)).unwrap();
        let east = *vm.grid.get(&(3, 2, 1)).unwrap();
        vm.relocate(mob, Some(origin));
        let offset = |vm: &Vm| {
            let (x, y, ..) = vm.atom_bounds_i32(vm.obj(mob).unwrap());
            (x, y)
        };
        let advance = |vm: &mut Vm, x, y| vm.call_proc(handle.clone(), "update_step",
            vec![(None, Value::Num(x)), (None, Value::Num(y))], handle.clone()).unwrap().truthy();
        let original_box = vm.pixel_box(mob).unwrap();
        assert!(advance(&mut vm, 12.0, 3.0));
        assert_eq!(offset(&vm), (12, 3));
        let shifted_box = vm.pixel_box(mob).unwrap();
        assert_eq!((shifted_box.0 - original_box.0, shifted_box.1 - original_box.1), (12, 3));
        assert_eq!(vm.movable_locs(mob), vec![origin]);
        assert!(!vm.obj(east).unwrap().contents.contains(mob));
        assert!(!advance(&mut vm, 16.0, 0.0));
        assert!(!advance(&mut vm, 1.5, 0.0));
        assert_eq!(offset(&vm), (12, 3));

        vm.send_views();
        let view = rx.try_iter().filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .filter(|msg| msg["t"] == "view").last().unwrap();
        assert_eq!(view["eyeStep"], serde_json::json!([12, 3]));
        let row = view["atoms"].as_array().unwrap().iter().find(|row| row[0] == mob.0).unwrap();
        assert_eq!(row[5]["step"], serde_json::json!([12.0, 3.0]));

        vm.handle_input(client, r#"{"t":"move","dir":4}"#);
        assert_eq!(vm.obj(mob).unwrap().loc, Some(east));
        assert_eq!(offset(&vm), (-12, 3));
        assert!(!vm.obj(origin).unwrap().contents.contains(mob));
        vm.relocate(mob, Some(origin));
        assert_eq!(offset(&vm), (0, 0));
        assert!(advance(&mut vm, 12.0, 3.0));
        let replacement = vm.instantiate(vm.find_type("/mob").unwrap()).unwrap();
        vm.transfer_client(client, "mob", Value::Ref(replacement)).unwrap();
        assert_eq!(offset(&vm), (0, 0));
        assert!(!advance(&mut vm, 12.0, 3.0));
        assert!(advance(&mut vm, 0.0, 0.0));
    }

    #[test]
    fn game_cell_step_accepts_unowned_single_cell_movables() {
        let mut vm = test_vm(r#"
/world
    maxx = 5
    maxy = 5
    maxz = 1
/obj/fixture
    var/anchored = 1
/obj/wide
    bound_width = 64
"#);
        let origin = *vm.grid.get(&(2, 2, 1)).unwrap();
        let east = *vm.grid.get(&(3, 2, 1)).unwrap();

        for path in ["/obj", "/mob"] {
            let atom = vm.instantiate(vm.find_type(path).unwrap()).unwrap();
            vm.relocate(atom, Some(origin));
            let original = vm.pixel_box(atom).unwrap();
            assert!(!vm.set_player_step(atom, 8.0, 3.0));
            assert!(vm.set_cell_step(atom, 8.0, 3.0));
            let shifted = vm.pixel_box(atom).unwrap();
            assert_eq!((shifted.0 - original.0, shifted.1 - original.1), (8, 3));
            assert_eq!(vm.movable_locs(atom), vec![origin]);
            assert!(!vm.obj(east).unwrap().contents.contains(atom));
            vm.relocate(atom, Some(east));
            let (x, y, ..) = vm.atom_bounds_i32(vm.obj(atom).unwrap());
            assert_eq!((x, y), (0, 0));
        }

        for path in ["/obj/fixture", "/obj/wide"] {
            let atom = vm.instantiate(vm.find_type(path).unwrap()).unwrap();
            vm.relocate(atom, Some(origin));
            assert!(!vm.set_cell_step(atom, 8.0, 3.0));
        }
    }

    #[test]
    fn anchoring_movable_clears_active_cell_step() {
        let mut vm = test_vm(r#"
/world
    maxx = 5
    maxy = 5
    maxz = 1
/obj/canister
    var/anchored = 0
/obj/canister/proc/lock_self()
    anchored = 1
/obj/canister/proc/unlock_self()
    anchored = 0
/obj/canister/proc/lock_via_vars()
    vars["anchored"] = 1
/proc/lock_external(obj/canister/C)
    C.anchored = 1
"#);
        let origin = *vm.grid.get(&(2, 2, 1)).unwrap();
        let can_ty = vm.find_type("/obj/canister").unwrap();

        // 1. Anchoring via self-field write, external field write, vars[] write,
        //    and direct VM set_var all snap an active cell_step back to (0, 0).
        for mode in ["self", "external", "vars", "direct"] {
            let can = vm.instantiate(can_ty).unwrap();
            vm.relocate(can, Some(origin));
            let base_box = vm.pixel_box(can).unwrap();
            assert!(vm.set_cell_step(can, -16.0, 9.0), "{mode}");
            assert!(vm.obj(can).unwrap().cell_step, "{mode}");
            let shifted = vm.pixel_box(can).unwrap();
            assert_eq!((shifted.0 - base_box.0, shifted.1 - base_box.1), (-16, 9), "{mode}");

            // Setting anchored = 0 must not clear an active cell_step.
            vm.call_proc(Value::Ref(can), "unlock_self", vec![], Value::Null).unwrap();
            assert!(vm.obj(can).unwrap().cell_step, "{mode}: unlock should preserve cell_step");

            match mode {
                "self" => {
                    vm.call_proc(Value::Ref(can), "lock_self", vec![], Value::Null).unwrap();
                }
                "external" => {
                    let mut f = Frame::new(Value::Null, Value::Null);
                    vm.call_global_pub(&mut f, "lock_external", vec![(None, Value::Ref(can))]).unwrap();
                }
                "vars" => {
                    vm.call_proc(Value::Ref(can), "lock_via_vars", vec![], Value::Null).unwrap();
                }
                _ => {
                    vm.set_var(&Value::Ref(can), "anchored", Value::Num(1.0)).unwrap();
                }
            }

            assert!(!vm.obj(can).unwrap().cell_step, "{mode}: anchoring must clear cell_step");
            let (sx, sy, ..) = vm.atom_bounds_i32(vm.obj(can).unwrap());
            assert_eq!((sx, sy), (0, 0), "{mode}: anchoring must zero step_x/step_y");
            assert_eq!(vm.pixel_box(can).unwrap(), base_box, "{mode}: pixel_box must snap to tile");
            assert!(!vm.set_cell_step(can, -16.0, 9.0), "{mode}: cell_step rejected while anchored");
        }

        // 2. Anchoring must not zero ordinary (non-cell_step) BYOND step_x/step_y.
        let regular = vm.instantiate(can_ty).unwrap();
        vm.relocate(regular, Some(origin));
        vm.set_var(&Value::Ref(regular), "step_x", Value::Num(6.0)).unwrap();
        vm.set_var(&Value::Ref(regular), "step_y", Value::Num(4.0)).unwrap();
        assert!(!vm.obj(regular).unwrap().cell_step);
        vm.call_proc(Value::Ref(regular), "lock_self", vec![], Value::Null).unwrap();
        let (sx, sy, ..) = vm.atom_bounds_i32(vm.obj(regular).unwrap());
        assert_eq!((sx, sy), (6, 4));
    }

    #[test]
    fn inspect_authorizes_visible_and_rejects_out_of_view_atoms() {
        let mut vm = test_vm(
            "world/maxx = 40\nworld/maxy = 40\nworld/maxz = 1\n\
             /obj/item/crate\n  name = \"Secret Crate\"\n  var/secret = \"alpha\"\n\
             /mob/New()\n  loc = locate(5, 5, 1)\n  ..()\n"
        );
        let (tx, _rx) = std::sync::mpsc::channel();
        let client = vm.connect(&Login { key: "Tester".into(), locale: "en".into(), token: String::new(), cid: String::new(), address: "127.0.0.1".into(), view_delta: false }, crate::net::WsOut::from_channel(tx));
        let mob = vm.client_mob(client).expect("mob");
        let crate_ty = vm.tree.find("/obj/item/crate").unwrap().index();

        let far_turf = vm.grid.get(&(35, 35, 1)).copied().expect("far turf");
        let far = vm.create(crate_ty, vec![(None, Value::Ref(far_turf))], Value::Null).expect("far crate");

        let near_turf = vm.grid.get(&(6, 5, 1)).copied().expect("near turf");
        let near = vm.create(crate_ty, vec![(None, Value::Ref(near_turf))], Value::Null).expect("near crate");

        let rejected = vm.inspect_atom_json(client, mob, far);
        assert_eq!(rejected["error"], "not_visible");
        assert!(rejected.get("vars").is_none());

        // The inspector reads private slots without materializing a DM list.
        let field = vm.intern("pending_list");
        vm.obj_mut(near).unwrap().vars.insert_sym(field, Value::LazyEmptyList);
        let ok = vm.inspect_atom_json(client, mob, near);
        assert!(ok["vars"].as_array().unwrap().contains(&json!(["pending_list", "/list[0]"])));
        assert!(matches!(vm.obj(near).unwrap().vars.get_sym(field), Some(Value::LazyEmptyList)));
        assert_eq!(ok["id"], near.0);
        assert_eq!(ok["type"], "/obj/item/crate");
        assert_eq!(ok["name"], "Secret Crate");
        assert_eq!(ok["coords"], json!([6, 5, 1]));
        let stats = vm.server_stats_json();
        assert_eq!(stats["t"], "stats");
        assert_eq!(stats["clients"], 1);
    }

    #[test]
    fn websocket_inspect_is_disabled_by_default_for_players() {
        let mut vm = test_vm(
            "world/maxx = 10\nworld/maxy = 10\nworld/maxz = 1\n\
             /obj/item/safe\n  name = \"Vault\"\n  var/code = \"9999\"\n\
             /mob/New()\n  loc = locate(5, 5, 1)\n  ..()\n"
        );
        let (tx, rx) = std::sync::mpsc::channel();
        let client = vm.connect(
            &Login {
                key: "Player".into(),
                locale: "en".into(),
                token: String::new(),
                cid: String::new(),
                address: "198.51.100.42".into(),
                view_delta: false,
            },
            crate::net::WsOut::from_channel(tx),
        );
        let safe_ty = vm.tree.find("/obj/item/safe").unwrap().index();
        let turf = vm.grid.get(&(5, 5, 1)).copied().unwrap();
        let safe = vm.create(safe_ty, vec![(None, Value::Ref(turf))], Value::Null).unwrap();
        while rx.try_recv().is_ok() {}
        vm.handle_input(client, &format!(r#"{{"t":"inspect","id":{}}}"#, safe.0));
        let msg: serde_json::Value = serde_json::from_str(&rx.try_recv().unwrap()).unwrap();
        assert_eq!(msg["t"], "inspect_reply");
        assert_eq!(msg["error"], "forbidden");
        assert!(msg.get("vars").is_none());
    }

    #[test]
    fn browser_mouse_routes_visual_inventory_children_to_their_own_atoms() {
        let mut vm = test_vm(r#"
world/maxx = 5
world/maxy = 5
world/maxz = 1
/obj/slot
  screen_loc = "1,1"
/obj/item
  icon = 'test.dmi'
  var/clicked = 0
  var/dropped = 0
  Click()
    clicked += 1
  MouseDrop(atom/over)
    dropped += istype(over, /obj/slot)
"#);
        let login = |vm: &mut Vm, key: &str| {
            let (tx, rx) = std::sync::mpsc::channel();
            let client = vm.connect(&Login { key: key.into(), locale: "en".into(), token: String::new(), cid: String::new(), address: "127.0.0.1".into(), view_delta: false }, crate::net::WsOut::from_channel(tx));
            (client, rx)
        };
        let (owner, _owner_rx) = login(&mut vm, "Owner");
        let (other, _other_rx) = login(&mut vm, "Other");
        let mob = vm.client_mob(owner).unwrap();
        let slot = vm.instantiate(vm.find_type("/obj/slot").unwrap()).unwrap();
        let item = vm.instantiate(vm.find_type("/obj/item").unwrap()).unwrap();
        vm.set_var(&Value::Ref(owner), "screen", Value::list(vec![Value::Ref(slot)])).unwrap();
        assert!(vm.vis_link_at(slot, &Value::Ref(item), None));
        let click = json!({ "t": "click", "id": item.0 }).to_string();

        let appearance = vm.appearance_json(&Value::Ref(slot), None, 0).unwrap();
        assert_eq!(appearance["o"][0]["vi"], item.0);
        assert!(matches!(vm.mouse_target(owner, mob, item), Some((Value::Ref(id), Value::Null)) if id == item));
        vm.handle_input(other, &click);
        vm.handle_input(owner, &click);
        assert_eq!(vm.get_var(&Value::Ref(item), "clicked").unwrap().as_num(), Some(1.0));
        for (event, target) in [("mouse_down", item), ("mouse_drag", slot), ("mouse_drop", slot)] {
            vm.handle_input(owner, &json!({ "t": event, "id": target.0 }).to_string());
        }
        assert_eq!(vm.get_var(&Value::Ref(item), "dropped").unwrap().as_num(), Some(1.0));

        vm.set_var(&Value::Ref(item), "vis_flags", Value::Num(crate::appearance::VIS_INHERIT_ID as f32)).unwrap();
        let appearance = vm.appearance_json(&Value::Ref(slot), None, 0).unwrap();
        assert!(appearance["o"][0].get("vi").is_none());
        assert!(vm.mouse_target(owner, mob, item).is_none());
        vm.set_var(&Value::Ref(item), "vis_flags", Value::Num(crate::appearance::VIS_HIDE as f32)).unwrap();
        assert!(vm.mouse_target(owner, mob, item).is_none());
    }

    #[test]
    fn browser_mouse_drop_with_zero_id_dispatches_null_over_target() {
        let mut vm = test_vm(r#"
world/maxx = 5
world/maxy = 5
world/maxz = 1
/obj/action_btn
  screen_loc = "1,1"
  var/drop_count = 0
  var/last_over_null = 0
  var/last_over_loc_null = 0
  var/last_params = ""
  MouseDrop(over_object, src_location, over_location, src_control, over_control, params)
    drop_count += 1
    last_over_null = isnull(over_object)
    last_over_loc_null = isnull(over_location)
    last_params = params
"#);
        let (tx, _rx) = std::sync::mpsc::channel();
        let client = vm.connect(
            &Login {
                key: "Dragger".into(),
                locale: "en".into(),
                token: String::new(),
                cid: String::new(),
                address: "127.0.0.1".into(),
                view_delta: false,
            },
            crate::net::WsOut::from_channel(tx),
        );
        let btn = vm.instantiate(vm.find_type("/obj/action_btn").unwrap()).unwrap();
        vm.set_var(&Value::Ref(client), "screen", Value::list(vec![Value::Ref(btn)])).unwrap();

        vm.handle_input(client, &json!({ "t": "mouse_down", "id": btn.0, "button": "left", "sl": "1:16,1:16" }).to_string());
        // Dropping on empty space or canceling a drag sends id: 0; MouseDrop must still dispatch with null over_object/over_location.
        vm.handle_input(client, &json!({ "t": "mouse_drop", "id": 0, "button": "left", "sl": "5:10,3:20" }).to_string());
        vm.handle_input(client, &json!({ "t": "mouse_up", "id": 0, "button": "left", "sl": "5:10,3:20" }).to_string());

        assert_eq!(vm.get_var(&Value::Ref(btn), "drop_count").unwrap().as_num(), Some(1.0));
        assert_eq!(vm.get_var(&Value::Ref(btn), "last_over_null").unwrap().as_num(), Some(1.0));
        assert_eq!(vm.get_var(&Value::Ref(btn), "last_over_loc_null").unwrap().as_num(), Some(1.0));
        let params = vm.get_var(&Value::Ref(btn), "last_params").unwrap();
        let params_text = vm.flat(&params);
        assert!(
            params_text.contains("screen-loc=5%3A10%2C3%3A20") || params_text.contains("screen-loc=5:10,3:20"),
            "expected screen-loc in MouseDrop params, got {params_text:?}"
        );

        // After mouse_up cleared mouse_down, a stray mouse_drop with id: 0 must not invoke MouseDrop again.
        vm.handle_input(client, &json!({ "t": "mouse_drop", "id": 0, "button": "left", "sl": "2:2,2:2" }).to_string());
        assert_eq!(vm.get_var(&Value::Ref(btn), "drop_count").unwrap().as_num(), Some(1.0));
    }

    #[test]
    fn private_image_radial_choices_follow_the_viewers_live_image_membership() {
        let mut vm = test_vm(r#"
/world
    maxx = 5
    maxy = 5
    maxz = 1
/mob
    icon = 'mob.dmi'
    Login()
        loc = locate(3,3,1)
/obj/slice
    icon = 'slice.dmi'
    var/chosen = 0
    Click(location, control, params)
        if (location == usr.loc && control == "mapwindow.map")
            chosen++
"#);
        let login = |vm: &mut Vm, key: &str| {
            let (tx, rx) = std::sync::mpsc::channel();
            let client = vm.connect(&Login { key: key.into(), locale: "en".into(), token: String::new(),
                cid: String::new(), address: "127.0.0.1".into(), view_delta: false }, crate::net::WsOut::from_channel(tx));
            (client, rx)
        };
        let (owner, rx) = login(&mut vm, "Owner");
        let (other, _rx) = login(&mut vm, "Other");
        let mob = vm.client_mob(owner).unwrap();
        let holder = vm.instantiate(vm.find_type("/image").unwrap()).unwrap();
        let slice = vm.instantiate(vm.find_type("/obj/slice").unwrap()).unwrap();
        vm.set_var(&Value::Ref(holder), "loc", Value::Ref(mob)).unwrap();
        assert!(vm.vis_link_at(holder, &Value::Ref(slice), None));
        vm.set_var(&Value::Ref(owner), "images", Value::list(vec![Value::Ref(holder)])).unwrap();
        vm.send_views();
        let view = rx.try_iter().filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .find(|m| m["t"] == "view" && m["atoms"].as_array().is_some_and(|rows| rows.iter().any(|r| r[0] == holder.0))).unwrap();
        let row = view["atoms"].as_array().unwrap().iter().find(|row| row[0] == holder.0).unwrap();
        assert_eq!(row[5]["o"][0]["vi"], slice.0);
        let click = json!({"t":"click", "id":slice.0, "button":"left"}).to_string();
        vm.handle_input(other, &click);
        vm.handle_input(owner, &click);
        assert_eq!(vm.get_var(&Value::Ref(slice), "chosen").unwrap().as_num(), Some(1.));
        vm.set_var(&Value::Ref(owner), "images", Value::list(vec![])).unwrap();
        vm.handle_input(owner, &click);
        assert_eq!(vm.get_var(&Value::Ref(slice), "chosen").unwrap().as_num(), Some(1.));
    }

    #[test]
    fn map_click_pixels_drive_projectile_angle_and_transform() {
        let mut vm = test_vm(r#"
/world
    maxx = 21
    maxy = 15
    maxz = 1
    view = "21x15"
/mob
    var/angle
    var/screen_point
    var/matrix/rotation
    Login()
        loc = locate(11,8,1)
/turf/Click(location, control, params)
    var/list/p = params2list(params)
    if (src != location || control != "mapwindow.map" || !p["left"])
        return
    var/dx = (x - usr.x) * 32 + text2num(p["icon-x"]) - 16
    var/dy = (y - usr.y) * 32 + text2num(p["icon-y"]) - 16
    var/a = arccos(dy / sqrt(dx*dx + dy*dy))
    usr:angle = dx < 0 ? 360 - a : a
    usr:screen_point = p["screen-loc"]
    usr:rotation = matrix().Turn(usr:angle)
"#);
        let (tx, _rx) = std::sync::mpsc::channel();
        let client = vm.connect(&Login { key:"Aim".into(), locale:"en".into(), token:String::new(),
            cid:String::new(), address:"127.0.0.1".into(), view_delta:false }, crate::net::WsOut::from_channel(tx));
        let mob = Value::Ref(vm.client_mob(client).unwrap());
        for (x,y,angle) in [(12,8,90f32),(11,9,0.),(11,7,180.),(10,8,270.),(12,9,45.)] {
            let sl = format!("{x}:16,{y}:16");
            vm.handle_input(client, &json!({"t":"click","id":vm.grid.get(&(x,y,1)).unwrap().0,"sl":sl,"ix":16,"iy":16,"button":"left"}).to_string());
            assert_eq!(vm.get_var(&mob, "angle").unwrap().as_num(), Some(angle));
            let actual = vm.get_var(&mob, "screen_point").unwrap();
            assert_eq!(vm.flat(&actual).as_ref(), sl);
            let rotation = vm.get_var(&mob, "rotation").unwrap();
            for (field, expected) in [("b",angle.to_radians().sin()),("e",angle.to_radians().cos())] {
                assert!((vm.get_var(&rotation, field).unwrap().as_num().unwrap() - expected).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn tick_publishes_short_parallel_projectile_animation_before_it_expires() {
        let mut vm = test_vm(r#"
/world
    maxx = 5
    maxy = 5
    maxz = 1
/mob
    icon = 'mob.dmi'
    animate_movement = NO_STEPS
    Login()
        loc = locate(2,2,1)
    verb/shot()
        animate(src, pixel_x = 8, time = 0.25, flags = ANIMATION_PARALLEL | ANIMATION_CONTINUE)
        loc = locate(3,2,1)
        pixel_x -= 32
        animate(src, pixel_x = -16, time = 0.25, flags = ANIMATION_PARALLEL | ANIMATION_CONTINUE)
"#);
        let (tx, rx) = std::sync::mpsc::channel();
        let client = vm.connect(&Login { key: "Viewer".into(), locale: "en".into(), token: String::new(),
            cid: String::new(), address: "127.0.0.1".into(), view_delta: false }, crate::net::WsOut::from_channel(tx));
        let mob = vm.client_mob(client).unwrap();
        let start = vm.time;
        vm.handle_input(client, r#"{"t":"command","text":"shot"}"#);
        vm.tick();
        let frame = rx.try_iter().filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .find(|m| m["t"] == "view" && !m["wt"].is_null()).expect("timestamped animated view");
        assert_eq!(frame["wt"], start);
        let row = frame["atoms"].as_array().unwrap().iter().find(|row| row[0] == mob.0).unwrap();
        assert_eq!(row[6].as_f64(), Some(-1.));
        assert_eq!(row[5]["x"].as_f64(), Some(-16.));
        let tracks = row[5]["an"].as_array().unwrap();
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0]["parallel"], true);
        assert_eq!(tracks[0]["s"], start);
        assert_eq!(tracks[0]["st"][0]["t"], 0.25);
        assert_eq!(tracks[1]["parallel"], true);
        assert_eq!(tracks[1]["s"], start + 0.25);
        assert_eq!(tracks[1]["st"][0]["t"], 0.25);
    }

    #[test]
    fn hud_weapon_clicks_preserve_target_owner_location_and_modifiers() {
        let mut vm = test_vm(r#"
/world
    maxx = 3
    maxy = 3
    maxz = 1
/mob
    var/mode = 0
    var/obj/item/held
    var/datum/hud/hud_used
/datum/hud
    var/list/screen_groups = list(10)
/obj/hand
    screen_loc = "1,1"
/obj/item
    var/mode_step = 0
    proc/attack_self(mob/M)
        M.mode += mode_step
    proc/attack_self_secondary(mob/M)
        M.mode += 2
    proc/click_alt(mob/M)
        M.mode += 4
    Click(location, control, params)
        var/mob/M = usr
        if (location || control != "mapwindow.map" || M.held != src)
            return
        var/list/p = params2list(params)
        if (p["alt"] && p["left"])
            click_alt(M)
        else if (p["right"])
            attack_self_secondary(M)
        else if (p["left"])
            attack_self(M)
/obj/item/energy
    mode_step = 1
/obj/item/energy/recharging
    mode_step = 10
/obj/item/ballistic
    mode_step = 100
/obj/action_button
    screen_loc = "2,1"
    Click(location, control, params)
        var/mob/M = usr
        if (!location && control == "mapwindow.map")
            var/datum/hud/our_hud = M.hud_used
            M.mode += our_hud.screen_groups[1]
"#);
        let (tx, _rx) = std::sync::mpsc::channel();
        let client = vm.connect(&Login { key: "Owner".into(), locale: "en".into(), token: String::new(),
            cid: String::new(), address: "127.0.0.1".into(), view_delta: false }, crate::net::WsOut::from_channel(tx));
        let mob = vm.client_mob(client).unwrap();
        let mut make = |path| vm.instantiate(vm.find_type(path).unwrap()).unwrap();
        let hand = make("/obj/hand");
        let button = make("/obj/action_button");
        let hud = make("/datum/hud");
        vm.set_var(&Value::Ref(mob), "hud_used", Value::Ref(hud)).unwrap();
        let click = |vm: &mut Vm, id: ObjId, button: &str, alt, expected| {
            vm.handle_input(client, &json!({"t":"click","id":id.0,"button":button,"alt":alt}).to_string());
            assert_eq!(vm.get_var(&Value::Ref(mob), "mode").unwrap().as_num(), Some(expected));
        };
        for (path, expected) in [("/obj/item/energy", 1.), ("/obj/item/energy/recharging", 11.),
            ("/obj/item/ballistic", 111.)] {
            let item = vm.instantiate(vm.find_type(path).unwrap()).unwrap();
            vm.relocate(item, Some(mob));
            vm.set_var(&Value::Ref(mob), "held", Value::Ref(item)).unwrap();
            vm.set_var(&Value::Ref(item), "screen_loc", Value::str("1,1")).unwrap();
            vm.set_var(&Value::Ref(client), "screen",
                Value::list(vec![Value::Ref(hand), Value::Ref(button), Value::Ref(item)])).unwrap();
            click(&mut vm, item, "left", false, expected);
        }
        let item = vm.get_var(&Value::Ref(mob), "held").unwrap().as_ref().unwrap();
        vm.set_var(&Value::Ref(client), "screen", Value::list(vec![Value::Ref(hand), Value::Ref(button)])).unwrap();
        assert!(vm.vis_link_at(hand, &Value::Ref(item), None));
        click(&mut vm, item, "right", false, 113.);
        click(&mut vm, item, "left", true, 117.);
        click(&mut vm, button, "left", false, 127.);
        // A stale enabled-looking HUD button can outlive the HUD it belonged to.
        vm.set_var(&Value::Ref(button), "screen_loc", Value::Null).unwrap();
        vm.set_var(&Value::Ref(mob), "hud_used", Value::Null).unwrap();
        assert!(vm.mouse_target(client, mob, button).is_none());
        click(&mut vm, button, "left", false, 127.);
    }

    #[test]
    fn context_menu_lists_and_revalidates_live_object_and_target_argument_verbs() {
        let mut vm = test_vm(r#"
/world
    maxx = 20
    maxy = 5
    maxz = 1
    view = 3
/mob
    icon = 'mob.dmi'
    var/count = 0
    Login()
        loc = locate(3,3,1)
    verb/self_use()
        count += 1
    verb/inspect_target(obj/item/I in world)
        I.used += 8
/obj/item
    icon = 'item.dmi'
    var/used = 0
    verb/in_pack()
        set src in usr.contents
        used += 1
    verb/near()
        set name = "Use Nearby"
        set category = "Equipment"
        set src in oview(1)
        used += 2
        usr:count += 2
    verb/anywhere()
        set src in world
        used += 4
    verb/in_range()
        set src in range(1)
        return
    verb/in_orange()
        set src in orange(1)
        return
    verb/invisible_verb()
        set src in world
        set invisibility = 50
        used += 64
    verb/choose_amount(n as num)
        set src in world.contents
        used += n
    verb/never()
        set hidden = 1
        used += 64
    verb/no_popup()
        set popup_menu = 0
        used += 64
    proc/ordinary()
        used += 64
"#);
        let (tx, rx) = std::sync::mpsc::channel();
        let client = vm.connect(&Login { key:"Tester".into(), locale:"en".into(), token:String::new(),
            cid:String::new(), address:"127.0.0.1".into(), view_delta:false }, crate::net::WsOut::from_channel(tx));
        let mob = vm.client_mob(client).unwrap();
        let ty = vm.find_type("/obj/item").unwrap();
        let item = vm.instantiate(ty).unwrap();
        let other = vm.instantiate(ty).unwrap();
        let tile = *vm.grid.get(&(4,3,1)).unwrap();
        vm.relocate(item, Some(tile));
        vm.relocate(other, Some(tile));
        vm.send_views();
        let menu = |vm: &mut Vm, id: ObjId| {
            vm.handle_input(client, &json!({"t":"context_menu","id":id.0,"x":10,"y":20}).to_string());
            rx.try_iter().filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                .find(|m| m["t"] == "context_menu").unwrap()
        };
        let invoke = |vm: &mut Vm, id: ObjId, name: &str| {
            vm.handle_input(client, &json!({"t":"invoke_obj_verb","id":id.0,"proc":name}).to_string());
        };
        let read = |vm: &mut Vm, id, field| vm.get_var(&Value::Ref(id), field).unwrap().as_num().unwrap();
        let result = menu(&mut vm, item);
        assert_eq!(result["items"][0]["id"], item.0);
        assert_eq!(result["items"][1]["id"], other.0);
        let verbs = result["items"][0]["verbs"].as_array().unwrap();
        assert_eq!(verbs.len(), 6, "{verbs:?}");
        for name in ["in_range", "in_orange", "choose_amount"] {
            assert!(verbs.iter().any(|v| v["proc"] == name));
        }
        assert!(verbs.iter().any(|v| v["name"] == "Use Nearby" && v["cat"] == "Equipment"));
        for proc in ["near","inspect_target","anywhere","no_popup","never","ordinary","in_pack","invisible_verb"] { invoke(&mut vm, item, proc); }
        assert_eq!(read(&mut vm, item, "used"), 14.);
        assert_eq!(read(&mut vm, mob, "count"), 2.);
        assert!(menu(&mut vm, mob)["items"][0]["verbs"].as_array().unwrap().iter().any(|v| v["proc"] == "self_use"));
        invoke(&mut vm, mob, "self_use");
        assert_eq!(read(&mut vm, mob, "count"), 3.);
        vm.relocate(item, Some(*vm.grid.get(&(5,3,1)).unwrap()));
        invoke(&mut vm, item, "near"); // Still visible, outside oview(1).
        vm.relocate(item, Some(*vm.grid.get(&(18,3,1)).unwrap()));
        invoke(&mut vm, item, "anywhere"); // Old snapshot, now off-screen.
        assert_eq!(read(&mut vm, item, "used"), 14.);
        vm.relocate(item, Some(mob));
        assert!(menu(&mut vm, item)["items"].as_array().unwrap().is_empty());
        vm.set_var(&Value::Ref(item),"screen_loc",Value::str("2,1")).unwrap();
        vm.set_var(&Value::Ref(client),"screen",Value::list(vec![Value::Ref(item)])).unwrap();
        let hud = menu(&mut vm, item);
        assert_eq!(hud["items"].as_array().unwrap().len(), 1);
        assert!(hud["items"][0]["verbs"].as_array().unwrap().iter().any(|v| v["proc"] == "in_pack"));
        invoke(&mut vm, item, "in_pack");
        assert_eq!(read(&mut vm, item, "used"), 15.);
        let answer = |vm: &mut Vm, value: &str| {
            let id = vm.prompt_seq;
            assert!(vm.prompts.contains_key(&id));
            vm.handle_input(client, &json!({"t":"prompt_reply","id":id,"value":value}).to_string());
            vm.tick();
            vm.tick();
        };
        invoke(&mut vm, item, "choose_amount");
        answer(&mut vm, "7");
        assert_eq!(read(&mut vm, item, "used"), 22.);
        invoke(&mut vm, item, "choose_amount");
        if let Value::List(v) = vm.get_var(&Value::Ref(item), "verbs").unwrap() {
            vm.set_list_len(&v, Value::Num(0.0)).unwrap();
        }
        answer(&mut vm, "11"); // The verb was removed while the prompt was open.
        invoke(&mut vm, item, "in_pack");
        assert_eq!(read(&mut vm, item, "used"), 22.);
        vm.set_var(&Value::Ref(client), "show_popup_menus", Value::Num(0.)).unwrap();
        assert!(menu(&mut vm, mob)["items"].as_array().unwrap().is_empty());
        invoke(&mut vm, mob, "self_use");
        assert_eq!(read(&mut vm, mob, "count"), 3.);
    }

    #[test]
    fn first_stat_panel_opens_by_itself_and_replaces_a_vanished_one() {
        let mut vm = test_vm(r#"
/world
    maxx = 1
    maxy = 1
    maxz = 1
/client
    var/list/tabs = list("Status", "Gear")
    var/calls = 0
    Stat()
        calls++
        for(var/p in tabs)
            if(p == "")
                stat("bare", 1)
            else if(statpanel(p))
                stat("in", p)
"#);
        let (tx, rx) = std::sync::mpsc::channel();
        let client = vm.connect(&Login { key: "Tester".into(), locale: "en".into(), token: String::new(), cid: String::new(), address: "127.0.0.1".into(), view_delta: false }, crate::net::WsOut::from_channel(tx));
        let stat = |vm: &mut Vm, tabs: &[&str]| {
            let tabs = Value::list(tabs.iter().map(|t| Value::str(t)).collect());
            vm.set_var(&Value::Ref(client), "tabs", tabs).unwrap();
            vm.set_var(&Value::Ref(client), "calls", Value::Num(0.)).unwrap();
            let _ = rx.try_iter().count();
            vm.refresh_stat(client);
            let shown = rx.try_iter().filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                .find(|m| m["t"] == "statpanels").map_or(json!(null), |m| json!([m["active"], m["panels"]]));
            let calls = vm.get_var(&Value::Ref(client), "calls").unwrap().as_num().unwrap();
            (shown, vm.open_stat_panel(client), calls)
        };
        let tab = |name: &str, open: bool| json!({"name": name, "lines": if open { json!([["in", name]]) } else { json!([]) }});

        // Nothing was shown yet, so the first panel opens, even over a value the game set.
        vm.set_var(&Value::Ref(client), "statpanel", Value::str("Gear")).unwrap();
        assert_eq!(stat(&mut vm, &["Status", "Gear"]), (json!(["Status", [tab("Status", true), tab("Gear", false)]]), "Status".into(), 1.));
        // The open panel stays open wherever it stands.
        assert_eq!(stat(&mut vm, &["Gear", "Status"]), (json!(["Status", [tab("Gear", false), tab("Status", true)]]), "Status".into(), 1.));
        // It vanished: the first panel takes over and Stat() runs again to fill it.
        assert_eq!(stat(&mut vm, &["Gear", "Other"]), (json!(["Gear", [tab("Gear", true), tab("Other", false)]]), "Gear".into(), 2.));
        // It does not come back by itself.
        assert_eq!(stat(&mut vm, &["Status", "Gear"]).1, "Gear");
        // A name without a panel stays until the panels change.
        vm.set_var(&Value::Ref(client), "statpanel", Value::str("nope")).unwrap();
        assert_eq!(stat(&mut vm, &["Status", "Gear"]).1, "nope");
        assert_eq!(stat(&mut vm, &["Gear", "Status"]).1, "Gear");
        assert_eq!(stat(&mut vm, &[]).1, "");
        // Lines outside any panel form an unnamed one.
        assert_eq!(stat(&mut vm, &["", "Gear"]), (json!(["Stats", [{"name": "Stats", "lines": [["bare", "1"]]}, tab("Gear", false)]]), "".into(), 1.));
        vm.handle_input(client, &json!({"t": "statpanel", "name": "Gear"}).to_string());
        assert_eq!(stat(&mut vm, &["", "Gear"]).0[0], "Gear");
        vm.handle_input(client, &json!({"t": "statpanel", "name": "Stats"}).to_string());
        assert_eq!(stat(&mut vm, &["", "Gear"]).1, "");
    }

    #[test]
    fn prompt_cancellation_requires_nullable_input_and_the_prompt_owner() {
        let mut vm = test_vm("world/maxx = 5\nworld/maxy = 5\nworld/maxz = 1\n");
        let (tx, _rx) = std::sync::mpsc::channel();
        let owner = vm.connect(&Login { key: "Tester".into(), locale: "en".into(), token: String::new(), cid: String::new(), address: "127.0.0.1".into(), view_delta: false }, crate::net::WsOut::from_native_channel(tx.clone()));
        let other = vm.connect(&Login { key: "Other".into(), locale: "en".into(), token: String::new(), cid: String::new(), address: "127.0.0.1".into(), view_delta: false }, crate::net::WsOut::from_native_channel(tx));
        for (id, cancelable) in [(42, true), (43, false)] {
            vm.prompts.insert(id, PromptState { client: owner, choices: vec!["".into(), "One".into()], cancelable, is_color: false, upload_token: None, answer: None });
        }
        let reply = |vm: &mut Vm, client, id, value| {
            vm.handle_input(client, &json!({"t":"prompt_reply","id":id,"value":value}).to_string());
        };
        reply(&mut vm, other, 42, serde_json::Value::Null);
        reply(&mut vm, owner, 43, serde_json::Value::Null);
        assert!(vm.prompts[&42].answer.is_none());
        assert!(vm.prompts[&43].answer.is_none());
        reply(&mut vm, owner, 42, serde_json::Value::Null);
        reply(&mut vm, owner, 42, json!("One"));
        reply(&mut vm, owner, 43, json!(""));
        assert!(matches!(vm.prompts[&42].answer, Some(Value::Null)));
        assert!(matches!(&vm.prompts[&43].answer, Some(Value::Text(text)) if text.flat().is_empty()));
    }

    #[test]
    fn commands_ask_for_the_required_arguments_they_leave_out() {
        let mut vm = test_vm(r#"
/world
    maxx = 1
    maxy = 1
    maxz = 1
    mob = /mob/player
/mob/player
    var/result
    proc/ran(list/L)
        var/list/shown = list()
        for(var/v in L)
            shown += isnull(v) ? "null" : isnum(v) ? "n:[v]" : "[v]"
        result = jointext(shown, ",")
    verb/say(msg as text)
        ran(args)
    verb/pair(a as text, b as num)
        ran(args)
    verb/pick_one(x in list("one", "two"))
        ran(args)
    verb/point(mob/M in view())
        ran(list(M == src))
    verb/hint(t as null|text)
        ran(args)
    verb/preset(t = "dflt" as text)
        ran(args)
    verb/late(a as null|text, b as text)
        ran(args)
    verb/upload(f as file)
        ran(args)
"#);
        let (tx, _rx) = std::sync::mpsc::channel();
        let client = vm.connect(&Login { key: "Tester".into(), locale: "en".into(), token: String::new(), cid: String::new(), address: "127.0.0.1".into(), view_delta: false }, crate::net::WsOut::from_native_channel(tx));
        let mob = vm.client_mob(client).unwrap();
        let tile = vm.grid.get(&(1, 1, 1)).copied();
        vm.relocate(mob, tile);
        vm.send_views();
        let result = |vm: &mut Vm| {
            let value = vm.get_var(&Value::Ref(mob), "result").unwrap();
            vm.set_var(&Value::Ref(mob), "result", Value::Null).unwrap();
            (!matches!(value, Value::Null)).then(|| vm.flat(&value).to_string())
        };
        // Runs a command, answers the prompts it opens and returns the verb's arguments.
        let run = |vm: &mut Vm, line: &str, answers: &[serde_json::Value]| -> Option<String> {
            vm.handle_input(client, &json!({"t": "command", "text": line}).to_string());
            for answer in answers {
                let id = vm.prompt_seq;
                assert!(vm.prompts.contains_key(&id), "{line} did not ask");
                vm.handle_input(client, &json!({"t": "prompt_reply", "id": id, "value": answer}).to_string());
                vm.tick();
                vm.tick();
            }
            assert!(vm.prompts.is_empty(), "{line} still asks");
            result(vm)
        };
        let mut check = |line: &str, answers: &[serde_json::Value], want: Option<&str>| {
            assert_eq!(run(&mut vm, line, answers).as_deref(), want, "{line}");
        };
        check("say hello there", &[], Some("hello there"));
        check("say \"\"", &[], Some(""));
        check("say", &[json!("typed")], Some("typed"));
        check("say", &[json!(null)], None);
        check("pair", &[json!("a"), json!("2")], Some("a,n:2"));
        check("pair \"a\"", &[json!("2")], Some("a,n:2"));
        check("pair \"a\"", &[json!(null)], None);
        check("pick_one", &[json!("two")], Some("two"));
        check("point", &[json!("Tester")], Some("n:1"));
        check("hint", &[], Some("null"));
        check("preset", &[], Some("dflt"));
        check("late", &[json!("b")], Some("null,b"));
        check("upload", &[], Some(""));

        vm.handle_input(client, r#"{"t":"command","text":"say"}"#);
        if let Value::List(v) = vm.get_var(&Value::Ref(mob), "verbs").unwrap() {
            vm.set_list_len(&v, Value::Num(0.0)).unwrap();
        }
        let id = vm.prompt_seq;
        vm.handle_input(client, &json!({"t": "prompt_reply", "id": id, "value": "late"}).to_string());
        vm.tick();
        vm.tick();
        assert_eq!(result(&mut vm), None);
    }

    fn tick_fresh(vm: &mut Vm) {
        vm.tick_start = std::time::Instant::now();
        vm.tick();
    }

    #[test]
    fn verb_prompts_cap_concurrency_and_evict_immediately_on_detach() {
        let mut vm = test_vm(r#"
/world
    maxx = 5
    maxy = 5
    maxz = 1
    mob = /mob/player
/obj/button
    icon = 'btn.dmi'
    var/hits = 0
    verb/ask_num(n as num)
        set src in view()
        hits += n
/mob/player
    icon = 'mob.dmi'
    var/said = ""
    Login()
        loc = locate(2, 2, 1)
    verb/say(msg as text)
        said = msg
"#);
        vm.gc_verify_override = Some((1, true));
        let (tx1, _rx1) = std::sync::mpsc::channel();
        let alice = vm.connect(
            &Login { key: "Alice".into(), locale: "en".into(), token: String::new(), cid: String::new(), address: "127.0.0.1".into(), view_delta: false },
            crate::net::WsOut::from_channel(tx1),
        );
        let (tx2, _rx2) = std::sync::mpsc::channel();
        let bob = vm.connect(
            &Login { key: "Bob".into(), locale: "en".into(), token: String::new(), cid: String::new(), address: "127.0.0.1".into(), view_delta: false },
            crate::net::WsOut::from_channel(tx2),
        );
        let btn = vm.instantiate(vm.find_type("/obj/button").unwrap()).unwrap();
        vm.relocate(btn, vm.grid.get(&(3, 2, 1)).copied());
        vm.send_views();

        // Spamming 20 bare `say` commands creates at most 1 pending prompt and 1 coroutine.
        for _ in 0..20 {
            vm.handle_input(alice, r#"{"t":"command","text":"say"}"#);
        }
        assert_eq!(vm.client_pending_prompts(alice), 1);
        assert_eq!(vm.prompts.len(), 1);
        assert_eq!(vm.tasks.len(), 1);

        // Context-menu prompt spam from the same client is also rejected while a prompt is open.
        for _ in 0..5 {
            vm.handle_input(alice, &json!({"t": "invoke_obj_verb", "id": btn.0, "proc": "ask_num"}).to_string());
        }
        assert_eq!(vm.client_pending_prompts(alice), 1);
        assert_eq!(vm.tasks.len(), 1);

        // A second client can still open its own prompt independently.
        vm.handle_input(bob, r#"{"t":"command","text":"say"}"#);
        assert_eq!(vm.client_pending_prompts(bob), 1);
        assert_eq!(vm.prompts.len(), 2);

        // Detaching Alice immediately evicts Alice's pending prompt without disturbing Bob's.
        vm.detach_client(alice);
        assert_eq!(vm.client_pending_prompts(alice), 0);
        assert_eq!(vm.client_pending_prompts(bob), 1);
        assert_eq!(vm.prompts.len(), 1);

        // Answering Bob's prompt still completes normally, and ticking cleans up Alice's exited task.
        let bob_prompt_id = *vm.prompts.keys().next().unwrap();
        vm.handle_input(bob, &json!({"t": "prompt_reply", "id": bob_prompt_id, "value": "hi"}).to_string());
        tick_fresh(&mut vm);
        tick_fresh(&mut vm);
        assert!(vm.prompts.is_empty());
        assert!(vm.tasks.is_empty());
        let bob_mob = vm.client_mob(bob).unwrap();
        let bob_said = vm.get_var(&Value::Ref(bob_mob), "said").unwrap();
        assert_eq!(vm.flat(&bob_said).as_ref(), "hi");
    }

    #[test]
    fn verb_prompts_support_non_viewport_scopes_inventory_world_range_and_area() {
        let mut vm = test_vm(r#"
/world
    maxx = 20
    maxy = 20
    maxz = 1
    view = 2
    mob = /mob/player
/area/bridge
    name = "Bridge"
/turf/wall
    icon = 'wall.dmi'
    opacity = 1
/obj/card
    icon = 'card.dmi'
    name = "Keycard"
/obj/hidden_box
    icon = 'box.dmi'
    name = "HiddenBox"
/obj/floor_item
    icon = 'item.dmi'
    name = "Wrench"
/mob/npc
    icon = 'mob.dmi'
    name = "RemoteMob"
/mob/player
    icon = 'mob.dmi'
    var/picked = null
    Login()
        loc = locate(3, 3, 1)
    verb/drop_inv(obj/O in usr)
        picked = O
    verb/from_loc(obj/O in usr.loc.contents)
        picked = O
    verb/goto_mob(mob/M in world)
        picked = M
    verb/sense_range(obj/O in range(3))
        picked = O
    verb/sense_view(obj/O in view(3))
        picked = O
    verb/goto_area(A as area)
        picked = A
"#);
        vm.gc_verify_override = Some((1, true));
        let (tx, rx) = std::sync::mpsc::channel();
        let client = vm.connect(
            &Login { key: "Tester".into(), locale: "en".into(), token: String::new(), cid: String::new(), address: "127.0.0.1".into(), view_delta: false },
            crate::net::WsOut::from_channel(tx),
        );
        let mob = vm.client_mob(client).unwrap();

        // Non-HUD inventory item inside mob.contents (NOT in client.screen).
        let card = vm.instantiate(vm.find_type("/obj/card").unwrap()).unwrap();
        vm.relocate(card, Some(mob));

        // Item on mob.loc (same turf).
        let mob_turf = *vm.grid.get(&(3, 3, 1)).unwrap();
        let wrench = vm.instantiate(vm.find_type("/obj/floor_item").unwrap()).unwrap();
        vm.relocate(wrench, Some(mob_turf));

        // Opaque wall at (4, 3, 1) blocking LOS to HiddenBox at (5, 3, 1).
        let wall = vm.instantiate(vm.find_type("/turf/wall").unwrap()).unwrap();
        vm.grid.insert((4, 3, 1), wall);
        vm.obj_mut(wall).unwrap().xyz = (4, 3, 1);
        let behind_turf = *vm.grid.get(&(5, 3, 1)).unwrap();
        let hidden_box = vm.instantiate(vm.find_type("/obj/hidden_box").unwrap()).unwrap();
        vm.relocate(hidden_box, Some(behind_turf));

        // Off-screen mob at (19, 19, 1), far outside view = 2.
        let far_turf = *vm.grid.get(&(19, 19, 1)).unwrap();
        let remote_mob = vm.instantiate(vm.find_type("/mob/npc").unwrap()).unwrap();
        vm.relocate(remote_mob, Some(far_turf));

        // Area in world_by_kind[Kind::Area].
        let bridge = vm.instantiate(vm.find_type("/area/bridge").unwrap()).unwrap();

        vm.send_views();
        rx.try_iter().for_each(drop);

        let take_picked = |vm: &mut Vm| -> Option<ObjId> {
            let v = vm.get_var(&Value::Ref(mob), "picked").unwrap();
            vm.set_var(&Value::Ref(mob), "picked", Value::Null).unwrap();
            v.as_ref()
        };
        let prompt_and_pick = |vm: &mut Vm, cmd: &str, answer: &str| -> Option<ObjId> {
            rx.try_iter().for_each(drop);
            vm.handle_input(client, &json!({"t": "command", "text": cmd}).to_string());
            let id = vm.prompt_seq;
            assert!(vm.prompts.contains_key(&id), "{cmd} did not open a prompt");
            vm.handle_input(client, &json!({"t": "prompt_reply", "id": id, "value": answer}).to_string());
            tick_fresh(vm);
            tick_fresh(vm);
            assert!(vm.prompts.is_empty(), "{cmd} left a pending prompt");
            take_picked(vm)
        };

        // 1. `in usr` (non-HUD inventory item): both prompted and supplied work.
        assert_eq!(prompt_and_pick(&mut vm, "drop_inv", "Keycard"), Some(card));
        vm.handle_input(client, r#"{"t":"command","text":"drop_inv Keycard"}"#);
        assert_eq!(take_picked(&mut vm), Some(card));

        // Re-validation rejects an inventory item dropped while the prompt is open.
        vm.handle_input(client, r#"{"t":"command","text":"drop_inv"}"#);
        let id = vm.prompt_seq;
        vm.relocate(card, Some(mob_turf));
        vm.handle_input(client, &json!({"t": "prompt_reply", "id": id, "value": "Keycard"}).to_string());
        tick_fresh(&mut vm);
        tick_fresh(&mut vm);
        assert_eq!(take_picked(&mut vm), None);

        // 2. `in usr.loc.contents`: picks item on mob's turf.
        assert_eq!(prompt_and_pick(&mut vm, "from_loc", "Wrench"), Some(wrench));

        // 3. `in world`: off-screen mob works both prompted and supplied.
        assert_eq!(prompt_and_pick(&mut vm, "goto_mob", "RemoteMob"), Some(remote_mob));
        vm.handle_input(client, r#"{"t":"command","text":"goto_mob RemoteMob"}"#);
        assert_eq!(take_picked(&mut vm), Some(remote_mob));

        // 4. `in range(3)` sees behind opaque wall; `in view(3)` still blocks it.
        assert_eq!(prompt_and_pick(&mut vm, "sense_range", "HiddenBox"), Some(hidden_box));
        vm.handle_input(client, r#"{"t":"command","text":"sense_range HiddenBox"}"#);
        assert_eq!(take_picked(&mut vm), Some(hidden_box));
        vm.handle_input(client, r#"{"t":"command","text":"sense_view HiddenBox"}"#);
        assert_eq!(take_picked(&mut vm), None);

        // 5. `as area` (without explicit `in`) enumerates world areas.
        assert_eq!(prompt_and_pick(&mut vm, "goto_area", "Bridge"), Some(bridge));
        vm.handle_input(client, r#"{"t":"command","text":"goto_area Bridge"}"#);
        assert_eq!(take_picked(&mut vm), Some(bridge));
    }

    #[test]
    fn command_arguments_validate_entities_numbers_and_compound_num_text() {
        let mut vm = test_vm(r#"
/world
    maxx = 5
    maxy = 5
    maxz = 1
    mob = /mob/player
/mob/npc
    icon = 'mob.dmi'
    name = "Bob"
/mob/player
    icon = 'mob.dmi'
    var/result = null
    Login()
        loc = locate(2, 2, 1)
    verb/give(mob/M in view(), amount as num)
        result = "[istype(M, /mob) ? "mob" : "other"]:[M]:[isnum(amount) ? "n" : "s"]:[amount]"
    verb/v_num(n as num)
        result = "n:[n]"
    verb/v_numtext(a as num|text)
        result = "[isnum(a) ? "num" : "txt"]:[a]"
    verb/pick_one(x in list("one", "two"))
        result = "pick:[x]"
"#);
        vm.gc_verify_override = Some((1, true));
        let (tx, rx) = std::sync::mpsc::channel();
        let client = vm.connect(
            &Login { key: "Tester".into(), locale: "en".into(), token: String::new(), cid: String::new(), address: "127.0.0.1".into(), view_delta: false },
            crate::net::WsOut::from_channel(tx),
        );
        let mob = vm.client_mob(client).unwrap();
        let bob = vm.instantiate(vm.find_type("/mob/npc").unwrap()).unwrap();
        vm.relocate(bob, vm.grid.get(&(3, 2, 1)).copied());
        vm.send_views();
        rx.try_iter().for_each(drop);

        let take_result = |vm: &mut Vm| -> Option<String> {
            let v = vm.get_var(&Value::Ref(mob), "result").unwrap();
            vm.set_var(&Value::Ref(mob), "result", Value::Null).unwrap();
            (!matches!(v, Value::Null)).then(|| vm.flat(&v).to_string())
        };

        // `give Bob 5` & case-insensitive `give bob 5` resolve Bob to a /mob ref.
        vm.handle_input(client, r#"{"t":"command","text":"give Bob 5"}"#);
        assert_eq!(take_result(&mut vm).as_deref(), Some("mob:Bob:n:5"));
        vm.handle_input(client, r#"{"t":"command","text":"give bob 9"}"#);
        assert_eq!(take_result(&mut vm).as_deref(), Some("mob:Bob:n:9"));

        // `give Bob` resolves Bob and prompts only for `amount`.
        vm.handle_input(client, r#"{"t":"command","text":"give Bob"}"#);
        let id = vm.prompt_seq;
        assert!(vm.prompts.contains_key(&id));
        vm.handle_input(client, &json!({"t": "prompt_reply", "id": id, "value": "3"}).to_string());
        tick_fresh(&mut vm);
        tick_fresh(&mut vm);
        assert_eq!(take_result(&mut vm).as_deref(), Some("mob:Bob:n:3"));

        // Unknown entity `Nobody` is rejected immediately without passing raw text or prompting.
        vm.handle_input(client, r#"{"t":"command","text":"give Nobody 5"}"#);
        assert_eq!(take_result(&mut vm), None);
        vm.handle_input(client, r#"{"t":"command","text":"give Nobody"}"#);
        assert!(vm.prompts.is_empty());
        assert_eq!(take_result(&mut vm), None);

        // `in list(...)` supplied args are validated against list membership.
        vm.handle_input(client, r#"{"t":"command","text":"pick_one two"}"#);
        assert_eq!(take_result(&mut vm).as_deref(), Some("pick:two"));
        vm.handle_input(client, r#"{"t":"command","text":"pick_one bogus"}"#);
        assert_eq!(take_result(&mut vm), None);

        // Required `as num` rejects non-numeric text instead of calling with null.
        vm.handle_input(client, r#"{"t":"command","text":"v_num abc"}"#);
        assert_eq!(take_result(&mut vm), None);
        vm.handle_input(client, r#"{"t":"command","text":"v_num NaN"}"#);
        assert_eq!(take_result(&mut vm), None);
        vm.handle_input(client, r#"{"t":"command","text":"v_num 42"}"#);
        assert_eq!(take_result(&mut vm).as_deref(), Some("n:42"));

        // Compound `as num|text` accepts both text and numbers (supplied & prompted).
        vm.handle_input(client, r#"{"t":"command","text":"v_numtext hello world"}"#);
        assert_eq!(take_result(&mut vm).as_deref(), Some("txt:hello world"));
        vm.handle_input(client, r#"{"t":"command","text":"v_numtext 7"}"#);
        assert_eq!(take_result(&mut vm).as_deref(), Some("num:7"));

        for (reply, want) in [("hello", "txt:hello"), ("7", "num:7")] {
            rx.try_iter().for_each(drop);
            vm.handle_input(client, r#"{"t":"command","text":"v_numtext"}"#);
            let prompt_msg = rx
                .try_iter()
                .filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                .find(|m| m["t"] == "prompt")
                .expect("v_numtext should send prompt");
            assert_eq!(prompt_msg["kind"], "text");
            let id = prompt_msg["id"].as_u64().unwrap();
            vm.handle_input(client, &json!({"t": "prompt_reply", "id": id, "value": reply}).to_string());
            tick_fresh(&mut vm);
            tick_fresh(&mut vm);
            assert_eq!(take_result(&mut vm).as_deref(), Some(want));
        }
    }

    #[test]
    fn verb_prompts_skip_unpromptable_types_abort_on_cancel_and_evaluate_defaults_for_in_list() {
        let mut vm = test_vm(r#"
/world
    maxx = 5
    maxy = 5
    maxz = 1
    mob = /mob/player
/obj/panel
    icon = 'panel.dmi'
    var/last_text = null
    var/calls = 0
    verb/rename(t = "dflt" as text)
        set src in view()
        calls++
        last_text = t
    verb/choose_opt(x as null|text in list(null, "alpha"))
        set src in view()
        calls++
        last_text = isnull(x) ? "explicit_null" : x
    verb/lock_code(p as password)
        set src in view()
        calls++
        last_text = p
/mob/player
    icon = 'mob.dmi'
    var/result = null
    Login()
        loc = locate(2, 2, 1)
    proc/choices(color)
        if(color == "red")
            return list("ruby", "apple")
        return list("other")
    verb/upload_and_say(f as file, msg as text)
        result = "[f]|[msg]"
    verb/secret(p as password)
        result = "pw:[p]"
    verb/paint(c as color)
        result = "col:[c]"
    verb/combo(a = "red" as text, b in choices(a))
        result = "[a]:[b]"
"#);
        vm.gc_verify_override = Some((1, true));
        let (tx, rx) = std::sync::mpsc::channel();
        let client = vm.connect(
            &Login { key: "Tester".into(), locale: "en".into(), token: String::new(), cid: String::new(), address: "127.0.0.1".into(), view_delta: false },
            crate::net::WsOut::from_channel(tx),
        );
        let mob = vm.client_mob(client).unwrap();
        let panel = vm.instantiate(vm.find_type("/obj/panel").unwrap()).unwrap();
        vm.relocate(panel, vm.grid.get(&(3, 2, 1)).copied());
        vm.send_views();
        rx.try_iter().for_each(drop);

        let take_result = |vm: &mut Vm| -> Option<String> {
            let v = vm.get_var(&Value::Ref(mob), "result").unwrap();
            vm.set_var(&Value::Ref(mob), "result", Value::Null).unwrap();
            (!matches!(v, Value::Null)).then(|| vm.flat(&v).to_string())
        };

        // MEDIUM-1: `upload_and_say(f as file, msg as text)` skips prompting `f` and asks only `msg`.
        vm.handle_input(client, r#"{"t":"command","text":"upload_and_say"}"#);
        let prompt_msg = rx
            .try_iter()
            .filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .find(|m| m["t"] == "prompt")
            .expect("upload_and_say should prompt for msg");
        assert_eq!(prompt_msg["message"], "msg");
        let id = prompt_msg["id"].as_u64().unwrap();
        vm.handle_input(client, &json!({"t": "prompt_reply", "id": id, "value": "hello"}).to_string());
        tick_fresh(&mut vm);
        tick_fresh(&mut vm);
        assert!(vm.prompts.is_empty());
        assert_eq!(take_result(&mut vm).as_deref(), Some("|hello"));

        // MEDIUM-2: `as password` and `as color` NEVER open a cleartext/unvalidated prompt.
        for cmd in ["secret", "paint"] {
            rx.try_iter().for_each(drop);
            vm.handle_input(client, &json!({"t": "command", "text": cmd}).to_string());
            assert!(vm.prompts.is_empty(), "{cmd} must not open a prompt");
            let prompted = rx
                .try_iter()
                .filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                .any(|m| m["t"] == "prompt");
            assert!(!prompted, "{cmd} must not send a prompt packet");
            let _ = take_result(&mut vm);
        }

        // Context-menu `as password` also never opens a cleartext prompt.
        rx.try_iter().for_each(drop);
        vm.handle_input(client, &json!({"t": "invoke_obj_verb", "id": panel.0, "proc": "lock_code"}).to_string());
        assert!(vm.prompts.is_empty());
        assert!(!rx
            .try_iter()
            .filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .any(|m| m["t"] == "prompt"));
        vm.set_var(&Value::Ref(panel), "calls", Value::Num(0.0)).unwrap();

        // MEDIUM-3a: Clicking Cancel on a defaulted context-menu param aborts instead of using default.
        vm.handle_input(client, &json!({"t": "invoke_obj_verb", "id": panel.0, "proc": "rename"}).to_string());
        let id = vm.prompt_seq;
        assert!(vm.prompts.contains_key(&id));
        vm.handle_input(client, &json!({"t": "prompt_reply", "id": id, "value": null}).to_string());
        tick_fresh(&mut vm);
        tick_fresh(&mut vm);
        assert_eq!(vm.get_var(&Value::Ref(panel), "calls").unwrap().as_num(), Some(0.0));

        // Submitting a value still runs the context-menu verb.
        vm.handle_input(client, &json!({"t": "invoke_obj_verb", "id": panel.0, "proc": "rename"}).to_string());
        let id = vm.prompt_seq;
        vm.handle_input(client, &json!({"t": "prompt_reply", "id": id, "value": "custom"}).to_string());
        tick_fresh(&mut vm);
        tick_fresh(&mut vm);
        assert_eq!(vm.get_var(&Value::Ref(panel), "calls").unwrap().as_num(), Some(1.0));
        let last_text = vm.get_var(&Value::Ref(panel), "last_text").unwrap();
        assert_eq!(vm.flat(&last_text).as_ref(), "custom");

        // Explicit `null` selection in a list is distinct from Cancel.
        vm.handle_input(client, &json!({"t": "invoke_obj_verb", "id": panel.0, "proc": "choose_opt"}).to_string());
        let id = vm.prompt_seq;
        vm.handle_input(client, &json!({"t": "prompt_reply", "id": id, "value": null}).to_string());
        tick_fresh(&mut vm);
        tick_fresh(&mut vm);
        assert_eq!(vm.get_var(&Value::Ref(panel), "calls").unwrap().as_num(), Some(1.0));

        vm.handle_input(client, &json!({"t": "invoke_obj_verb", "id": panel.0, "proc": "choose_opt"}).to_string());
        let id = vm.prompt_seq;
        vm.handle_input(client, &json!({"t": "prompt_reply", "id": id, "value": ""}).to_string());
        tick_fresh(&mut vm);
        tick_fresh(&mut vm);
        assert_eq!(vm.get_var(&Value::Ref(panel), "calls").unwrap().as_num(), Some(2.0));
        let last_text = vm.get_var(&Value::Ref(panel), "last_text").unwrap();
        assert_eq!(vm.flat(&last_text).as_ref(), "explicit_null");

        // MEDIUM-3b: `verb/combo(a = "red" as text, b in choices(a))` sees `a == "red"` when skipped.
        rx.try_iter().for_each(drop);
        vm.handle_input(client, r#"{"t":"command","text":"combo"}"#);
        let prompt_msg = rx
            .try_iter()
            .filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .find(|m| m["t"] == "prompt")
            .expect("combo should prompt for b");
        assert_eq!(prompt_msg["choices"], json!(["ruby", "apple"]));
        let id = prompt_msg["id"].as_u64().unwrap();
        vm.handle_input(client, &json!({"t": "prompt_reply", "id": id, "value": "ruby"}).to_string());
        tick_fresh(&mut vm);
        tick_fresh(&mut vm);
        assert_eq!(take_result(&mut vm).as_deref(), Some("red:ruby"));
    }

    #[test]
    fn winget_reply_preserves_long_strings() {
        let mut vm = test_vm("world/maxx = 5\nworld/maxy = 5\nworld/maxz = 1\n");
        let (tx, _rx) = std::sync::mpsc::channel();
        let client = vm.connect(&Login { key: "Tester".into(), locale: "en".into(), token: String::new(), cid: String::new(), address: "127.0.0.1".into(), view_delta: false }, crate::net::WsOut::from_native_channel(tx));
        vm.wingets.insert(42, (client, None));
        let long_macros: String = (0..120).map(|i| format!("default.k{i}.command=act{i};")).collect();
        assert!(long_macros.len() > 1000);
        let msg = json!({"t": "winget_reply", "id": 42, "values": {"native_result": long_macros}});
        vm.handle_input(client, &msg.to_string());
        let stored = vm.wingets.get(&42).and_then(|(_, v)| v.as_ref()).unwrap();
        assert_eq!(stored.get("native_result").and_then(|v| v.as_str()), Some(long_macros.as_str()));
    }

    #[test]
    fn winget_and_prompt_reply_accepted_without_mob_and_denied_upload() {
        let mut vm = test_vm(r#"
world/maxx = 5
world/maxy = 5
world/maxz = 1
world/var/pre_wg = "unset"
/client/New()
    world.pre_wg = winget(src, "default.*", "command")
    ..()
"#);
        let (tx, _rx) = std::sync::mpsc::channel();
        let client = vm.connect(
            &Login { key: "Tester".into(), locale: "en".into(), token: String::new(), cid: String::new(), address: "127.0.0.1".into(), view_delta: false },
            crate::net::WsOut::from_native_channel(tx),
        );
        // Native winget() before ..() (no mob / no initial view) returns "" immediately without blocking.
        vm.tick();
        let pre_wg = vm.get_var(&Value::Ref(vm.world), "pre_wg").unwrap();
        assert_eq!(vm.flat(&pre_wg).as_ref(), "");

        // Detach mob: winget_reply and denied non-cancelable prompt_reply must still be delivered.
        vm.obj_mut(client).unwrap().vars.insert_sym(crate::interp::sym::MOB, Value::Null);
        assert!(vm.client_mob(client).is_none());

        vm.wingets.insert(77, (client, None));
        vm.handle_input(client, &json!({"t": "winget_reply", "id": 77, "values": {"native_result": "ok"}}).to_string());
        assert_eq!(
            vm.wingets.get(&77).and_then(|(_, v)| v.as_ref()).and_then(|m| m.get("native_result")).and_then(|v| v.as_str()),
            Some("ok")
        );

        let prompt_id = 88u64;
        vm.prompts.insert(prompt_id, super::PromptState {
            client,
            choices: Vec::new(),
            cancelable: false,
            is_color: false,
            upload_token: Some("tok_88".into()),
            answer: None,
        });
        // Normal cancel without `denied: true` is rejected when allow_null == false.
        vm.handle_input(client, &json!({"t": "prompt_reply", "id": prompt_id, "value": null}).to_string());
        assert!(vm.prompts.get(&prompt_id).and_then(|p| p.answer.as_ref()).is_none());
        // AllowUpload denial (`denied: true`) resolves non-cancelable file prompt to Value::Null.
        vm.handle_input(client, &json!({"t": "prompt_reply", "id": prompt_id, "value": null, "denied": true}).to_string());
        assert!(matches!(vm.prompts.get(&prompt_id).and_then(|p| p.answer.as_ref()), Some(Value::Null)));
    }

    #[test]
    fn topic_resolves_tag_refs() {
        let mut vm = test_vm(r#"
/datum/inspector
    var/seen_view = null
    Topic(href, href_list)
        seen_view = href_list["view"]
"#);
        let ty = vm.find_type("/datum/inspector").unwrap();
        let inspector = vm.instantiate(ty).unwrap();
        vm.set_var(&Value::Ref(inspector), "tag", Value::str("mob_3421")).unwrap();
        let (tx, _rx) = std::sync::mpsc::channel();
        let client = vm.connect(
            &Login { key: "Tester".into(), locale: "en".into(), token: String::new(), cid: String::new(), address: "127.0.0.1".into(), view_delta: false },
            crate::net::WsOut::from_native_channel(tx),
        );
        let msg = json!({"t": "topic", "href": "byond://?src=[mob_3421];view=[mob_118]"});
        vm.handle_input(client, &msg.to_string());
        vm.tick();
        vm.tick();
        let val = vm.get_var(&Value::Ref(inspector), "seen_view").unwrap();
        assert_eq!(vm.flat(&val).as_ref(), "[mob_118]");
    }

    #[test]
    fn topic_preserves_large_json_preload_and_drops_oversized() {
        let mut vm = test_vm(r#"
/client
    var/topic_calls = 0
    var/decoded_count = 0
    var/last_entry = null
    Topic(href, href_list)
        topic_calls += 1
        var/raw = href_list["asset_cache_preload_data"]
        if(raw)
            var/list/data = json_decode(raw)
            if(islist(data))
                decoded_count = data.len
                last_entry = data["entry_last"]
"#);
        let (tx, _rx) = std::sync::mpsc::channel();
        let client = vm.connect(
            &Login {
                key: "PreloadTester".into(),
                locale: "en".into(),
                token: String::new(),
                cid: String::new(),
                address: "127.0.0.1".into(),
                view_delta: false,
            },
            crate::net::WsOut::from_native_channel(tx),
        );

        let mut payload = serde_json::Map::new();
        for i in 0..240 {
            payload.insert(
                format!("asset_sheet_{i:03}.css"),
                serde_json::Value::String(format!("hash_{i:03}_0123456789abcdef0123456789abcdef")),
            );
        }
        payload.insert("entry_last".into(), serde_json::Value::String("intact_tail_sentinel".into()));
        let raw_json = serde_json::Value::Object(payload).to_string();
        assert!(raw_json.len() > 10_000, "test JSON must exceed 10 KB (got {})", raw_json.len());
        let encoded: String = raw_json
            .bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                    (b as char).to_string()
                }
                _ => format!("%{b:02X}"),
            })
            .collect();
        let href = format!("?asset_cache_preload_data={encoded}");
        assert!(href.len() > 12_000);

        let msg = json!({"t": "topic", "href": href});
        vm.handle_input(client, &msg.to_string());
        vm.tick();
        vm.tick();

        assert_eq!(vm.get_var(&Value::Ref(client), "topic_calls").unwrap().as_num(), Some(1.0));
        assert_eq!(vm.get_var(&Value::Ref(client), "decoded_count").unwrap().as_num(), Some(241.0));
        let tail = vm.get_var(&Value::Ref(client), "last_entry").unwrap();
        assert_eq!(vm.flat(&tail).as_ref(), "intact_tail_sentinel");

        // Payloads exceeding 256 KiB must be dropped instead of sliced mid-JSON.
        let oversized = format!("?asset_cache_preload_data={}", "a".repeat(256 * 1024));
        assert!(oversized.len() > 256 * 1024);
        vm.handle_input(client, &json!({"t": "topic", "href": oversized}).to_string());
        vm.tick();
        vm.tick();
        assert_eq!(
            vm.get_var(&Value::Ref(client), "topic_calls").unwrap().as_num(),
            Some(1.0),
            "oversized topic href must be dropped without invoking Topic()"
        );
    }

    #[test]
    fn client_topic_parent_does_not_recurse_when_hsrc_is_client_self() {
        let mut vm = test_vm(r#"
/datum/panel
    var/hits = 0
    Topic(href, list/href_list)
        hits += 1
/client
    var/self_hits = 0
    var/datum/panel/panel
    Topic(href, list/href_list, hsrc)
        self_hits += 1
        ..()
/mob
    Login()
        client.panel = new /datum/panel()
"#);
        let (tx, _rx) = std::sync::mpsc::channel();
        let client = vm.connect(
            &Login {
                key: "mango".into(),
                locale: "en".into(),
                token: String::new(),
                cid: String::new(),
                address: "127.0.0.1".into(),
                view_delta: false,
            },
            crate::net::WsOut::from_native_channel(tx),
        );
        vm.tick();

        let client_ref = crate::interp::ref_string(client);
        let panel_val = vm.get_var(&Value::Ref(client), "panel").unwrap();
        let Value::Ref(panel_id) = panel_val else {
            panic!("expected panel datum ref");
        };
        let panel_ref = crate::interp::ref_string(panel_id);

        // `?src=[REF(client)];reload_statbrowser=1` must invoke client/Topic ONCE, never recurse via `..()`.
        vm.handle_input(
            client,
            &json!({"t": "topic", "href": format!("?src={client_ref};reload_statbrowser=1")}).to_string(),
        );
        vm.tick();
        assert_eq!(
            vm.get_var(&Value::Ref(client), "self_hits").unwrap().as_num(),
            Some(1.0),
            "built-in client/Topic ..() must not recurse when hsrc == src"
        );

        // Forwarding to a distinct datum `hsrc != src` must still work normally.
        vm.handle_input(
            client,
            &json!({"t": "topic", "href": format!("?src={panel_ref};act=1")}).to_string(),
        );
        vm.tick();
        assert_eq!(
            vm.get_var(&Value::Ref(client), "self_hits").unwrap().as_num(),
            Some(2.0),
        );
        assert_eq!(
            vm.get_var(&Value::Ref(panel_id), "hits").unwrap().as_num(),
            Some(1.0),
            "built-in client/Topic ..() must still forward to non-client hsrc datums"
        );
    }

    #[test]
    fn topic_resolves_extended_hsrc_ref_above_ref_obj_limit() {
        let mut vm = test_vm(r#"
/datum/panel
    var/hits = 0
    var/last_act = ""
    Topic(href, list/href_list)
        hits += 1
        last_act = href_list["act"]
/client
    var/datum/panel/panel
    var/saw_hsrc = 0
    Topic(href, list/href_list, hsrc)
        if(hsrc == panel)
            saw_hsrc += 1
        ..()
/mob
    Login()
        client.panel = new /datum/panel()
"#);
        let (tx, _rx) = std::sync::mpsc::channel();
        let client = vm.connect(
            &Login {
                key: "mango".into(),
                locale: "en".into(),
                token: String::new(),
                cid: String::new(),
                address: "127.0.0.1".into(),
                view_delta: false,
            },
            crate::net::WsOut::from_native_channel(tx),
        );
        vm.tick();

        let panel_val = vm.get_var(&Value::Ref(client), "panel").unwrap();
        let Value::Ref(orig_panel_id) = panel_val else {
            panic!("expected panel datum ref");
        };
        let high_panel_id = ObjId(0x0993_cc2e);
        vm.test_relocate_obj(orig_panel_id, high_panel_id);
        vm.set_var(&Value::Ref(client), "panel", Value::Ref(high_panel_id)).unwrap();

        let high_ref = crate::interp::ref_string(high_panel_id);
        assert_eq!(high_ref, "[0xd0993cc2e]");

        // Lowercase extended ref in Topic href resolves `hsrc` and forwards cleanly.
        vm.handle_input(
            client,
            &json!({"t": "topic", "href": format!("?src={high_ref};act=join")}).to_string(),
        );
        vm.tick();
        assert_eq!(
            vm.get_var(&Value::Ref(client), "saw_hsrc").unwrap().as_num(),
            Some(1.0),
            "Topic() must resolve extended hsrc [0xd0993cc2e]"
        );
        assert_eq!(
            vm.get_var(&Value::Ref(high_panel_id), "hits").unwrap().as_num(),
            Some(1.0),
            "client/Topic ..() must dispatch to extended hsrc datum"
        );
        let last_act = vm.get_var(&Value::Ref(high_panel_id), "last_act").unwrap();
        assert_eq!(vm.flat(&last_act).as_ref(), "join");

        // Uppercase extended ref (`[0xD0993CC2E]`) also resolves `hsrc`.
        vm.handle_input(
            client,
            &json!({"t": "topic", "href": "?src=[0xD0993CC2E];act=observe"}).to_string(),
        );
        vm.tick();
        assert_eq!(
            vm.get_var(&Value::Ref(client), "saw_hsrc").unwrap().as_num(),
            Some(2.0),
        );
        assert_eq!(
            vm.get_var(&Value::Ref(high_panel_id), "hits").unwrap().as_num(),
            Some(2.0),
        );
        let last_act = vm.get_var(&Value::Ref(high_panel_id), "last_act").unwrap();
        assert_eq!(vm.flat(&last_act).as_ref(), "observe");
    }

    #[test]
    fn topic_resolves_duplicate_src_param_list() {
        let mut vm = test_vm(r#"
/datum/ban_panel
    var/hits = 0
    var/last_token = ""
    Topic(href, list/href_list)
        hits += 1
        last_token = href_list["admin_token"]
/client
    var/datum/ban_panel/panel
    var/saw_hsrc = 0
    Topic(href, list/href_list, hsrc)
        if(hsrc == panel)
            saw_hsrc += 1
        ..()
/mob
    Login()
        client.panel = new /datum/ban_panel()
"#);
        let (tx, _rx) = std::sync::mpsc::channel();
        let client = vm.connect(
            &Login {
                key: "Admin".into(),
                locale: "en".into(),
                token: String::new(),
                cid: String::new(),
                address: "127.0.0.1".into(),
                view_delta: false,
            },
            crate::net::WsOut::from_native_channel(tx),
        );
        vm.tick();
        let Value::Ref(panel_id) = vm.get_var(&Value::Ref(client), "panel").unwrap() else {
            panic!("expected ban_panel datum ref");
        };
        let panel_ref = crate::interp::ref_string(panel_id);
        let encoded_ref = panel_ref.replace('[', "%5B").replace(']', "%5D");

        // Duplicate `src` params (e.g. legacy cached client submitting <form action="?src=[ref]"> with hidden src)
        // turn params["src"] into Value::List; server must still resolve hsrc and forward to /datum/ban_panel/Topic.
        let href = format!("?src={panel_ref}&admin_token=tok_ban_1&src={encoded_ref}");
        vm.handle_input(client, &json!({"t": "topic", "href": href}).to_string());
        vm.tick();

        assert_eq!(
            vm.get_var(&Value::Ref(client), "saw_hsrc").unwrap().as_num(),
            Some(1.0),
            "duplicate src param list must resolve hsrc == panel"
        );
        assert_eq!(
            vm.get_var(&Value::Ref(panel_id), "hits").unwrap().as_num(),
            Some(1.0),
            "client/Topic ..() must forward duplicate src topic to datum/Topic"
        );
        let tok = vm.get_var(&Value::Ref(panel_id), "last_token").unwrap();
        assert_eq!(vm.flat(&tok).as_ref(), "tok_ban_1");

        // Also verify empty first src followed by valid ref in list resolves cleanly.
        let href2 = format!("?src=&admin_token=tok_ban_2&src={encoded_ref}");
        vm.handle_input(client, &json!({"t": "topic", "href": href2}).to_string());
        vm.tick();
        assert_eq!(vm.get_var(&Value::Ref(client), "saw_hsrc").unwrap().as_num(), Some(2.0));
        assert_eq!(vm.get_var(&Value::Ref(panel_id), "hits").unwrap().as_num(), Some(2.0));
        let tok2 = vm.get_var(&Value::Ref(panel_id), "last_token").unwrap();
        assert_eq!(vm.flat(&tok2).as_ref(), "tok_ban_2");
    }

    #[test]
    fn mouse_target_o1_validates_visible_peered_multitile_and_rejects_unauthorized() {
        let mut vm = test_vm(r#"
/world
    maxx = 20
    maxy = 10
    maxz = 2
    view = 2
/mob
    icon = 'mob.dmi'
    Login()
        loc = locate(5, 5, 1)
/obj/crate
    icon = 'crate.dmi'
/obj/wide
    icon = 'wide.dmi'
    bound_width = 64
/obj/ghost_item
    icon = 'ghost.dmi'
    invisibility = 60
/obj/hud_btn
    icon = 'hud.dmi'
    screen_loc = "1,1"
/obj/vis_btn
    icon = 'btn.dmi'
"#);
        let login = |vm: &mut Vm, key: &str| {
            let (tx, _rx) = std::sync::mpsc::channel();
            vm.connect(
                &Login {
                    key: key.into(),
                    locale: "en".into(),
                    token: String::new(),
                    cid: String::new(),
                    address: "127.0.0.1".into(),
                    view_delta: false,
                },
                crate::net::WsOut::from_channel(tx),
            )
        };
        let owner = login(&mut vm, "Owner");
        let other = login(&mut vm, "Other");
        let mob = vm.client_mob(owner).unwrap();

        let near_turf = *vm.grid.get(&(7, 5, 1)).unwrap();
        let far_turf = *vm.grid.get(&(11, 5, 1)).unwrap();
        let other_z_turf = *vm.grid.get(&(5, 5, 2)).unwrap();
        let multi_anchor = *vm.grid.get(&(2, 5, 1)).unwrap(); // x=2 is outside [3..=7], but bound_width=64 spans x=2..=3!

        let crate_ty = vm.find_type("/obj/crate").unwrap();
        let near_obj = vm.instantiate(crate_ty).unwrap();
        vm.relocate(near_obj, Some(near_turf));

        let far_obj = vm.instantiate(crate_ty).unwrap();
        vm.relocate(far_obj, Some(far_turf));

        let other_z_obj = vm.instantiate(crate_ty).unwrap();
        vm.relocate(other_z_obj, Some(other_z_turf));

        let carried_obj = vm.instantiate(crate_ty).unwrap();
        vm.relocate(carried_obj, Some(mob));

        let invis_obj = vm.instantiate(vm.find_type("/obj/ghost_item").unwrap()).unwrap();
        vm.relocate(invis_obj, Some(near_turf));

        let wide_obj = vm.instantiate(vm.find_type("/obj/wide").unwrap()).unwrap();
        vm.relocate(wide_obj, Some(multi_anchor));

        let other_hud = vm.instantiate(vm.find_type("/obj/hud_btn").unwrap()).unwrap();
        vm.set_var(&Value::Ref(other), "screen", Value::list(vec![Value::Ref(other_hud)])).unwrap();

        let vis_btn = vm.instantiate(vm.find_type("/obj/vis_btn").unwrap()).unwrap();
        assert!(vm.vis_link_at(near_obj, &Value::Ref(vis_btn), None));
        vm.send_views();

        // Valid visible turf, movable, multi-tile overlap, and vis_contents child.
        assert!(matches!(vm.mouse_target(owner, mob, near_turf), Some((Value::Ref(o), Value::Ref(l))) if o == near_turf && l == near_turf));
        assert!(matches!(vm.mouse_target(owner, mob, near_obj), Some((Value::Ref(o), Value::Ref(l))) if o == near_obj && l == near_turf));
        assert!(matches!(vm.mouse_target(owner, mob, wide_obj), Some((Value::Ref(o), Value::Ref(l))) if o == wide_obj && l == multi_anchor));
        assert!(matches!(vm.mouse_target(owner, mob, vis_btn), Some((Value::Ref(o), Value::Ref(l))) if o == vis_btn && l == near_turf));

        // Reject out-of-range, other-z, contained-in-mob, invisible, other client's HUD, and bogus ID.
        assert!(vm.mouse_target(owner, mob, far_turf).is_none());
        assert!(vm.mouse_target(owner, mob, far_obj).is_none());
        assert!(vm.mouse_target(owner, mob, other_z_turf).is_none());
        assert!(vm.mouse_target(owner, mob, other_z_obj).is_none());
        assert!(vm.mouse_target(owner, mob, carried_obj).is_none());
        assert!(vm.mouse_target(owner, mob, invis_obj).is_none());
        assert!(vm.mouse_target(owner, mob, other_hud).is_none());
        assert!(vm.mouse_target(owner, mob, ObjId(999_999)).is_none());

        // Peering East by 4 tiles (128 px) makes far_obj at x=11 (5 + 2 + 4 = 11) clickable; resetting rejects it again.
        vm.set_var(&Value::Ref(owner), "pixel_x", Value::Num(128.0)).unwrap();
        assert!(matches!(vm.mouse_target(owner, mob, far_obj), Some((Value::Ref(o), Value::Ref(l))) if o == far_obj && l == far_turf));
        vm.set_var(&Value::Ref(owner), "pixel_x", Value::Num(0.0)).unwrap();
        assert!(vm.mouse_target(owner, mob, far_obj).is_none());

        // Moving near_obj off-screen before send_views() immediately revokes both near_obj and its vis_contents child.
        vm.relocate(near_obj, Some(far_turf));
        assert!(vm.mouse_target(owner, mob, near_obj).is_none());
        assert!(vm.mouse_target(owner, mob, vis_btn).is_none());
    }

    #[test]
    fn mouse_up_always_fires_even_after_target_deletion_and_clears_fullauto_intercept() {
        let mut vm = test_vm(r#"
/world
    maxx = 8
    maxy = 8
    maxz = 1
/mob
    icon = 'mob.dmi'
    Login()
        loc = locate(4, 4, 1)
/obj/target
    icon = 'target.dmi'
/client
    var/click_intercept_time = 0
    var/autofire_active = 0
    var/mouse_up_count = 0
    var/clicks_passed = 0
/client/MouseDown(object, location, control, params)
    autofire_active = 1
    click_intercept_time = world.time
/client/MouseUp(object, location, control, params)
    mouse_up_count++
    if(autofire_active)
        autofire_active = 0
        click_intercept_time = world.time
/client/Click(object, location, control, params)
    if(click_intercept_time)
        if(click_intercept_time >= world.time)
            click_intercept_time = 0
            return
        click_intercept_time = 0
    clicks_passed++
"#);
        let (tx, _rx) = std::sync::mpsc::channel();
        let client = vm.connect(
            &Login {
                key: "Shooter".into(),
                locale: "en".into(),
                token: String::new(),
                cid: String::new(),
                address: "127.0.0.1".into(),
                view_delta: false,
            },
            crate::net::WsOut::from_channel(tx),
        );
        let turf = *vm.grid.get(&(6, 4, 1)).unwrap();
        let target_ty = vm.find_type("/obj/target").unwrap();
        let target = vm.instantiate(target_ty).unwrap();
        vm.relocate(target, Some(turf));
        vm.send_views();

        // 1. BYOND/Web/Native order: MouseDown -> hold 2 ticks -> MouseUp -> Click.
        // MouseUp sets click_intercept_time = world.time, the immediately-following Click
        // cancels itself and clears click_intercept_time = 0, so a subsequent rapid Click passes.
        vm.handle_input(client, &json!({"t": "mouse_down", "id": target.0, "button": "left"}).to_string());
        vm.tick();
        vm.tick();
        vm.handle_input(client, &json!({"t": "mouse_up", "id": target.0, "button": "left"}).to_string());
        vm.handle_input(client, &json!({"t": "click", "id": target.0, "button": "left"}).to_string());
        assert_eq!(vm.get_var(&Value::Ref(client), "autofire_active").unwrap().as_num(), Some(0.0));
        assert_eq!(vm.get_var(&Value::Ref(client), "click_intercept_time").unwrap().as_num(), Some(0.0));
        assert_eq!(vm.get_var(&Value::Ref(client), "clicks_passed").unwrap().as_num(), Some(0.0));

        // Follow-up rapid click on the SAME tick must NOT be swallowed by a dangling intercept!
        vm.handle_input(client, &json!({"t": "click", "id": target.0, "button": "left"}).to_string());
        assert_eq!(vm.get_var(&Value::Ref(client), "clicks_passed").unwrap().as_num(), Some(1.0));

        // 2. Target deleted mid-hold: MouseUp referencing the deleted target ID must STILL invoke
        // client.MouseUp(null, null, ...) and clear vm.mouse_down so autofire never sticks!
        vm.handle_input(client, &json!({"t": "mouse_down", "id": target.0, "button": "left"}).to_string());
        assert!(vm.mouse_down.contains_key(&client));
        assert_eq!(vm.get_var(&Value::Ref(client), "autofire_active").unwrap().as_num(), Some(1.0));
        vm.delete(target).unwrap();
        vm.handle_input(client, &json!({"t": "mouse_up", "id": target.0, "button": "left"}).to_string());
        assert!(!vm.mouse_down.contains_key(&client));
        assert_eq!(vm.get_var(&Value::Ref(client), "autofire_active").unwrap().as_num(), Some(0.0));
        assert_eq!(vm.get_var(&Value::Ref(client), "mouse_up_count").unwrap().as_num(), Some(2.0));
    }

    #[test]
    fn cross_type_verbs_dispatch_with_mob_src_and_preserve_subclass_overrides() {
        let mut vm = test_vm(r#"
/world
    maxx = 5
    maxy = 5
    maxz = 1
/obj/item/organ/taur_body
    proc/toggle_cropping(mode as num)
        set name = "Toggle Cropping"
        set category = "IC"
        var/mob/M = src
        M.crop_hits += 1
        M.last_mode = mode
        M.src_matched_usr = (src == usr)
/mob
    icon = 'mob.dmi'
    var/crop_hits = 0
    var/last_mode = 0
    var/src_matched_usr = 0
    var/speak_log = ""
    verb/speak()
        speak_log = "base"
/mob/player
    Login()
        loc = locate(3, 3, 1)
        verbs += /obj/item/organ/taur_body/proc/toggle_cropping
    speak()
        speak_log = "player"
/world/mob = /mob/player
"#);
        let (tx, _rx) = std::sync::mpsc::channel();
        let client = vm.connect(
            &Login {
                key: "TaurPlayer".into(),
                locale: "en".into(),
                token: String::new(),
                cid: String::new(),
                address: "127.0.0.1".into(),
                view_delta: false,
            },
            crate::net::WsOut::from_native_channel(tx),
        );
        let mob = vm.client_mob(client).unwrap();
        vm.send_views();

        // 1. Dispatch cross-type verb via "cmd" (verb panel).
        vm.handle_input(client, &json!({"t": "cmd", "verb": "toggle-cropping", "arg": "7"}).to_string());
        assert_eq!(vm.get_var(&Value::Ref(mob), "crop_hits").unwrap().as_num(), Some(1.0));
        assert_eq!(vm.get_var(&Value::Ref(mob), "last_mode").unwrap().as_num(), Some(7.0));
        assert_eq!(vm.get_var(&Value::Ref(mob), "src_matched_usr").unwrap().as_num(), Some(1.0));

        // 2. Dispatch cross-type verb via "command" (raw command line using set name alias).
        vm.handle_input(client, &json!({"t": "command", "text": "Toggle-Cropping 13"}).to_string());
        assert_eq!(vm.get_var(&Value::Ref(mob), "crop_hits").unwrap().as_num(), Some(2.0));
        assert_eq!(vm.get_var(&Value::Ref(mob), "last_mode").unwrap().as_num(), Some(13.0));

        // 3. Dispatch cross-type verb via "native_verb" (native client wire verb ID).
        let (crop_id, speak_id) = {
            let native = vm.clients.get(&client).and_then(|c| c.native.as_ref()).unwrap();
            let find_id = |proc_name: &str| {
                native
                    .mob_verb_ids
                    .iter()
                    .copied()
                    .find(|&id| {
                        let idx = usize::from(id - super::super::native_view::FIRST_VERB);
                        native.verbs[idx].proc == proc_name
                    })
                    .unwrap_or_else(|| panic!("missing native verb {proc_name}"))
            };
            (find_id("toggle_cropping"), find_id("speak"))
        };
        let mob_wire = vm.clients[&client].native.as_ref().unwrap().wire_id(mob).unwrap();
        vm.handle_input(
            client,
            &json!({
                "t": "native_verb",
                "src_kind": 2,
                "src": mob_wire,
                "id": crop_id,
                "args": [{"kind": "num", "v": 21}]
            })
            .to_string(),
        );
        assert_eq!(vm.get_var(&Value::Ref(mob), "crop_hits").unwrap().as_num(), Some(3.0));
        assert_eq!(vm.get_var(&Value::Ref(mob), "last_mode").unwrap().as_num(), Some(21.0));
        assert_eq!(vm.get_var(&Value::Ref(mob), "src_matched_usr").unwrap().as_num(), Some(1.0));

        // 4. Inherited mob verb overridden on /mob/player still calls the subclass override
        //    for both "cmd" and "native_verb".
        vm.handle_input(client, &json!({"t": "cmd", "verb": "speak"}).to_string());
        let log1 = vm.get_var(&Value::Ref(mob), "speak_log").unwrap();
        assert_eq!(vm.flat(&log1).as_ref(), "player");

        vm.set_var(&Value::Ref(mob), "speak_log", Value::str("")).unwrap();
        vm.handle_input(
            client,
            &json!({
                "t": "native_verb",
                "src_kind": 2,
                "src": mob_wire,
                "id": speak_id,
                "args": []
            })
            .to_string(),
        );
        let log2 = vm.get_var(&Value::Ref(mob), "speak_log").unwrap();
        assert_eq!(vm.flat(&log2).as_ref(), "player");
    }

    #[test]
    fn secondary_map_multicam_clicks_reach_offscreen_turfs_and_contents_with_control() {
        let mut vm = test_vm(r#"
/world
    maxx = 40
    maxy = 40
    maxz = 1
/turf/floor
    icon = 'floor.dmi'
    var/dbl_hits = 0
    var/last_ctrl = ""
    var/last_loc_ok = 0
    var/last_params = ""
    DblClick(location, control, params)
        dbl_hits++
        last_ctrl = control
        last_loc_ok = (location == src)
        last_params = params
/obj/airlock
    icon = 'door.dmi'
    var/clicks = 0
    var/last_ctrl = ""
    var/last_loc_ok = 0
    Click(location, control, params)
        clicks++
        last_ctrl = control
        last_loc_ok = (location == loc)
/obj/ghost_marker
    icon = 'door.dmi'
    invisibility = 60
    var/clicks = 0
    Click(location, control, params)
        clicks++
/obj/screen/cam_view
    icon = 'cam.dmi'
    screen_loc = "camera-[0x2001]_map:1,1"
/mob
    icon = 'mob.dmi'
    Login()
        loc = locate(2, 2, 1)
/world/New()
    ..()
    var/turf/t = new /turf/floor(locate(35, 35, 1))
    var/obj/airlock/d = new /obj/airlock(t)
    d.tag = "door"
    var/obj/ghost_marker/g = new /obj/ghost_marker(t)
    g.tag = "hidden"
"#);
        let login = |vm: &mut Vm, key: &str| {
            let (tx, rx) = std::sync::mpsc::channel();
            let client = vm.connect(
                &Login {
                    key: key.into(),
                    locale: "en".into(),
                    token: String::new(),
                    cid: String::new(),
                    address: "127.0.0.1".into(),
                    view_delta: false,
                },
                crate::net::WsOut::from_channel(tx),
            );
            (client, rx)
        };
        let (ai_client, _rx) = login(&mut vm, "AI");
        let (other_client, _rx2) = login(&mut vm, "Other");
        let ai_mob = vm.client_mob(ai_client).unwrap();

        // Off-viewport remote room at (35, 35, 1) — well outside AI's main viewport at (2, 2, 1).
        let remote_turf = *vm.grid.get(&(35, 35, 1)).unwrap();
        let door = vm.tags["door"];
        let hidden = vm.tags["hidden"];
        let popup = vm.instantiate(vm.find_type("/obj/screen/cam_view").unwrap()).unwrap();
        vm.set_var(&Value::Ref(ai_client), "screen", Value::list(vec![Value::Ref(popup)])).unwrap();
        assert!(vm.vis_link_at(popup, &Value::Ref(remote_turf), None));
        vm.send_views();

        // Double-click remote turf via secondary map control.
        let ctrl = "camera-[0x2001]_map";
        let sl = "camera-[0x2001]_map:4:16,4:12";
        vm.handle_input(
            ai_client,
            &json!({
                "t": "click",
                "id": remote_turf.0,
                "ix": 16,
                "iy": 12,
                "button": "left",
                "control": ctrl,
                "sl": sl,
                "double": true
            })
            .to_string(),
        );
        assert_eq!(vm.get_var(&Value::Ref(remote_turf), "dbl_hits").unwrap().as_num(), Some(1.0));
        assert_eq!(vm.get_var(&Value::Ref(remote_turf), "last_loc_ok").unwrap().as_num(), Some(1.0));
        let last_ctrl = vm.get_var(&Value::Ref(remote_turf), "last_ctrl").unwrap();
        assert_eq!(vm.flat(&last_ctrl).as_ref(), ctrl);
        let last_params = vm.get_var(&Value::Ref(remote_turf), "last_params").unwrap();
        assert!(vm.flat(&last_params).contains(&format!("screen-loc={sl}")));

        // Single-click remote airlock standing on that turf via secondary map control.
        vm.handle_input(
            ai_client,
            &json!({
                "t": "click",
                "id": door.0,
                "ix": 14,
                "iy": 18,
                "button": "left",
                "ctrl": true,
                "control": ctrl,
                "sl": sl,
                "double": false
            })
            .to_string(),
        );
        assert_eq!(vm.get_var(&Value::Ref(door), "clicks").unwrap().as_num(), Some(1.0));
        assert_eq!(vm.get_var(&Value::Ref(door), "last_loc_ok").unwrap().as_num(), Some(1.0));
        let door_ctrl = vm.get_var(&Value::Ref(door), "last_ctrl").unwrap();
        assert_eq!(vm.flat(&door_ctrl).as_ref(), ctrl);

        // Unauthorized other client and invisible atom on that turf must both be rejected.
        vm.handle_input(other_client, &json!({"t": "click", "id": door.0, "control": ctrl}).to_string());
        vm.handle_input(ai_client, &json!({"t": "click", "id": hidden.0, "control": ctrl}).to_string());
        assert_eq!(vm.get_var(&Value::Ref(door), "clicks").unwrap().as_num(), Some(1.0));
        assert_eq!(vm.get_var(&Value::Ref(hidden), "clicks").unwrap().as_num(), Some(0.0));
        assert!(vm.mouse_target(ai_client, ai_mob, hidden).is_none());
    }

    #[test]
    fn format_inspect_value_delegates_procref_display() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("inspect_procs.dme");
        std::fs::write(&dme, r#"
/datum/a/proc/f()
/datum/a/b/f()
/mob/verb/mv()
/mob/kid/mv()
/proc/g()
/g()
/world/New()
    ..()
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let a = vm.find_type("/datum/a").unwrap();
        let mob = vm.find_type("/mob").unwrap();
        assert_eq!(vm.format_inspect_value(&vm.declared_proc_ref(Some(a), "f")), "/datum/a/proc/f");
        assert_eq!(vm.format_inspect_value(&vm.override_ref(["datum", "a", "b", "f"].into_iter()).unwrap()), "/datum/a/b/f");
        assert_eq!(vm.format_inspect_value(&vm.declared_proc_ref(Some(mob), "mv")), "/mob/verb/mv");
        assert_eq!(vm.format_inspect_value(&vm.override_ref(["mob", "kid", "mv"].into_iter()).unwrap()), "/mob/kid/mv");
        assert_eq!(vm.format_inspect_value(&vm.declared_proc_ref(None, "g")), "/proc/g");
        assert_eq!(vm.format_inspect_value(&vm.override_ref(["g"].into_iter()).unwrap()), "/g");
    }

    #[test]
    fn input_as_sound_file_icon_and_color_enforces_tokens_and_works_in_bytecode_and_ast() {
        let dmi_bytes = include_bytes!("../../../tests/native/equipment.dmi");
        for vm_enabled in [true, false] {
            let root = tempfile::tempdir().unwrap();
            let dme = root.path().join("prompt_uploads.dme");
            let copy_dst = root.path().join("copied_sound.ogg").to_string_lossy().replace('\\', "/");
            std::fs::write(
                &dme,
                format!(
                    r##"
/world
    maxx = 1
    maxy = 1
    maxz = 1
    mob = /mob/player
/mob/player
    var/sound_report = ""
    var/file_report = ""
    var/cancel_report = ""
    var/icon_report = ""
    var/bad_icon_report = ""
    var/color_report = ""
    proc/ask_sound()
        var/f = input(src, "Pick a sound", "Sound Upload") as sound|null
        if(!f)
            sound_report = "null"
            return
        var/copied = fcopy(f, "{copy_dst}")
        src << sound(f)
        sound_report = "isfile=[isfile(f)]|fexists=[fexists(f)]|len=[length(f)]|txt=[file2text(f)]|copied=[copied]"
    proc/ask_file()
        var/f = input(src, "Pick a file", "File Upload") as file|null
        if(!f)
            file_report = "null"
            return
        file_report = "isfile=[isfile(f)]|fexists=[fexists(f)]|len=[length(f)]|txt=[file2text(f)]"
    proc/ask_cancel()
        var/f = input(src, "Cancel me", "Cancel") as file|null
        cancel_report = isnull(f) ? "null" : "got"
    proc/ask_icon()
        var/icon/I = input(src, "Pick an icon", "Icon Upload") as icon|null
        if(!I)
            icon_report = "null"
            return
        icon_report = "isicon=[isicon(I)]|istype=[istype(I, /icon)]|w=[I.Width()]|h=[I.Height()]|states=[length(icon_states(I))]"
    proc/ask_bad_icon()
        var/I = input(src, "Pick corrupt icon", "Bad Icon") as icon|null
        bad_icon_report = isnull(I) ? "null" : "not-null"
    proc/ask_color()
        var/c = input(src, "Pick color", "Color", "#112233") as color|null
        color_report = isnull(c) ? "null" : c
"##
                ),
            )
            .unwrap();

            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, root.path().to_path_buf(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.boot(&[]).unwrap();

            let (tx, rx) = std::sync::mpsc::channel();
            let client = vm.connect(
                &Login {
                    key: "Tester".into(),
                    locale: "en".into(),
                    token: String::new(),
                    cid: String::new(),
                    address: "127.0.0.1".into(),
                    view_delta: false,
                },
                crate::net::WsOut::from_channel(tx),
            );
            let mob = vm.client_mob(client).unwrap();
            let drain_json = || -> Vec<serde_json::Value> {
                rx.try_iter()
                    .filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                    .collect()
            };
            let _ = drain_json();

            // 1. input() as sound|null — rejects forged paths & wrong tokens, accepts valid upload.
            let _ = vm.run_task(move |vm| vm.call_proc(Value::Ref(mob), "ask_sound", vec![], Value::Ref(mob)));
            let prompt_msg = drain_json()
                .into_iter()
                .find(|m| m["t"] == "prompt")
                .expect("sound prompt sent");
            assert_eq!(prompt_msg["kind"], "sound");
            assert_eq!(prompt_msg["cancelable"], true);
            let sound_id = prompt_msg["id"].as_u64().unwrap();
            let sound_tok = prompt_msg["upload_token"].as_str().unwrap().to_string();
            assert_eq!(sound_tok.len(), 64);
            assert!(prompt_msg["max_bytes"].as_u64().unwrap() >= crate::prompt_upload::MIN_MAX_BYTES as u64);

            // Forged path, wrong token, and valid token BEFORE HTTP upload must ALL be ignored!
            vm.handle_input(client, &json!({"t": "prompt_reply", "id": sound_id, "value": "/etc/passwd"}).to_string());
            vm.handle_input(client, &json!({"t": "prompt_reply", "id": sound_id, "value": "config/dbconfig.txt"}).to_string());
            vm.handle_input(client, &json!({"t": "prompt_reply", "id": sound_id, "value": "0".repeat(64)}).to_string());
            vm.handle_input(client, &json!({"t": "prompt_reply", "id": sound_id, "value": sound_tok}).to_string());
            assert!(vm.prompts[&sound_id].answer.is_none());

            // Upload audio bytes and submit the token.
            let audio_payload = b"OggS-hello-sound";
            crate::prompt_upload::store_upload(root.path(), sound_id, &sound_tok, "jingle.ogg", audio_payload).unwrap();
            vm.handle_input(client, &json!({"t": "prompt_reply", "id": sound_id, "value": sound_tok}).to_string());
            vm.tick();
            vm.tick();
            let sound_report = vm.get_var(&Value::Ref(mob), "sound_report").unwrap();
            assert_eq!(
                vm.flat(&sound_report).as_ref(),
                format!("isfile=1|fexists=1|len={}|txt=OggS-hello-sound|copied=1", audio_payload.len())
            );
            assert_eq!(std::fs::read(root.path().join("copied_sound.ogg")).unwrap(), audio_payload);
            let sound_cue = drain_json()
                .into_iter()
                .find(|m| m["t"] == "sound")
                .expect("sound cue emitted");
            let cue_file = sound_cue["file"].as_str().unwrap();
            assert!(cue_file.starts_with("tmp/dmrun-prompt/"), "{cue_file}");
            assert!(cue_file.ends_with("/jingle.ogg"), "{cue_file}");

            // 2. input() as file|null — returns Value::Resource readable by file2text/length/fexists.
            let _ = vm.run_task(move |vm| vm.call_proc(Value::Ref(mob), "ask_file", vec![], Value::Ref(mob)));
            let prompt_msg = drain_json().into_iter().find(|m| m["t"] == "prompt").unwrap();
            assert_eq!(prompt_msg["kind"], "file");
            let file_id = prompt_msg["id"].as_u64().unwrap();
            let file_tok = prompt_msg["upload_token"].as_str().unwrap().to_string();
            crate::prompt_upload::store_upload(root.path(), file_id, &file_tok, "readme.txt", b"dmrun-file").unwrap();
            vm.handle_input(client, &json!({"t": "prompt_reply", "id": file_id, "value": file_tok}).to_string());
            vm.tick();
            vm.tick();
            let file_report = vm.get_var(&Value::Ref(mob), "file_report").unwrap();
            assert_eq!(vm.flat(&file_report).as_ref(), "isfile=1|fexists=1|len=10|txt=dmrun-file");

            // 3. Cancelling after upload returns null and removes the unused uploaded file.
            let _ = vm.run_task(move |vm| vm.call_proc(Value::Ref(mob), "ask_cancel", vec![], Value::Ref(mob)));
            let prompt_msg = drain_json().into_iter().find(|m| m["t"] == "prompt").unwrap();
            let cancel_id = prompt_msg["id"].as_u64().unwrap();
            let cancel_tok = prompt_msg["upload_token"].as_str().unwrap().to_string();
            crate::prompt_upload::store_upload(root.path(), cancel_id, &cancel_tok, "unused.bin", b"temp").unwrap();
            let prompt_dir = root.path().join("tmp/dmrun-prompt");
            let before_files: usize = walk_file_count(&prompt_dir);
            vm.handle_input(client, &json!({"t": "prompt_reply", "id": cancel_id, "value": null}).to_string());
            vm.tick();
            vm.tick();
            let cancel_report = vm.get_var(&Value::Ref(mob), "cancel_report").unwrap();
            assert_eq!(vm.flat(&cancel_report).as_ref(), "null");
            assert_eq!(walk_file_count(&prompt_dir), before_files - 1);

            // 4. input() as icon|null with valid DMI returns a working /icon datum.
            let _ = vm.run_task(move |vm| vm.call_proc(Value::Ref(mob), "ask_icon", vec![], Value::Ref(mob)));
            let prompt_msg = drain_json().into_iter().find(|m| m["t"] == "prompt").unwrap();
            assert_eq!(prompt_msg["kind"], "icon");
            let icon_id = prompt_msg["id"].as_u64().unwrap();
            let icon_tok = prompt_msg["upload_token"].as_str().unwrap().to_string();
            crate::prompt_upload::store_upload(root.path(), icon_id, &icon_tok, "sprite.dmi", dmi_bytes).unwrap();
            vm.handle_input(client, &json!({"t": "prompt_reply", "id": icon_id, "value": icon_tok}).to_string());
            vm.tick();
            vm.tick();
            let icon_report = vm.get_var(&Value::Ref(mob), "icon_report").unwrap();
            let icon_report_str = vm.flat(&icon_report).to_string();
            assert!(icon_report_str.starts_with("isicon=1|istype=1|w=32|h=32|states="), "{icon_report_str}");
            assert!(!icon_report_str.ends_with("states=0"), "{icon_report_str}");

            // 5. input() as icon|null with corrupt bytes safely returns null AND cleans up
            //    the orphaned uploaded file and its empty slot directory.
            let _ = vm.run_task(move |vm| vm.call_proc(Value::Ref(mob), "ask_bad_icon", vec![], Value::Ref(mob)));
            let prompt_msg = drain_json().into_iter().find(|m| m["t"] == "prompt").unwrap();
            let bad_id = prompt_msg["id"].as_u64().unwrap();
            let bad_tok = prompt_msg["upload_token"].as_str().unwrap().to_string();
            let bad_slot_dir_suffix = format!("{bad_id}-{}", &bad_tok[..8]);
            crate::prompt_upload::store_upload(root.path(), bad_id, &bad_tok, "broken.png", b"not-a-png").unwrap();
            let before_bad_icon_files = walk_file_count(&prompt_dir);
            assert!(
                find_dir_named(&prompt_dir, &bad_slot_dir_suffix).is_some(),
                "corrupt icon upload slot dir should exist before prompt_reply"
            );
            vm.handle_input(client, &json!({"t": "prompt_reply", "id": bad_id, "value": bad_tok}).to_string());
            vm.tick();
            vm.tick();
            let bad_report = vm.get_var(&Value::Ref(mob), "bad_icon_report").unwrap();
            assert_eq!(vm.flat(&bad_report).as_ref(), "null");
            assert_eq!(
                walk_file_count(&prompt_dir),
                before_bad_icon_files - 1,
                "corrupt icon upload file must be deleted on decode failure"
            );
            assert!(
                find_dir_named(&prompt_dir, &bad_slot_dir_suffix).is_none(),
                "empty parent slot dir for corrupt icon upload must be removed"
            );

            // 6. input() as color|null emits kind="color" with no upload_token, normalizes valid hex,
            //    and rejects malformed/hostile replies to Value::Null.
            for (reply, expected) in [
                ("#44aa88", "#44aa88"),
                ("#AbC", "#aabbcc"),
                ("#12ABef", "#12abef"),
                ("<script>", "null"),
                ("red", "null"),
                ("#12345", "null"),
                ("", "null"),
            ] {
                let _ = vm.run_task(move |vm| vm.call_proc(Value::Ref(mob), "ask_color", vec![], Value::Ref(mob)));
                let prompt_msg = drain_json().into_iter().find(|m| m["t"] == "prompt").unwrap();
                assert_eq!(prompt_msg["kind"], "color");
                assert_eq!(prompt_msg["default"], "#112233");
                assert!(prompt_msg.get("upload_token").is_none());
                let color_id = prompt_msg["id"].as_u64().unwrap();
                vm.handle_input(client, &json!({"t": "prompt_reply", "id": color_id, "value": reply}).to_string());
                vm.tick();
                vm.tick();
                let color_report = vm.get_var(&Value::Ref(mob), "color_report").unwrap();
                assert_eq!(
                    vm.flat(&color_report).as_ref(),
                    expected,
                    "color reply {reply:?} should resolve to {expected:?}"
                );
            }
        }
    }

    fn find_dir_named(dir: &std::path::Path, target_name: &str) -> Option<std::path::PathBuf> {
        let entries = std::fs::read_dir(dir).ok()?;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path.file_name().and_then(|n| n.to_str()) == Some(target_name) {
                    return Some(path);
                }
                if let Some(found) = find_dir_named(&path, target_name) {
                    return Some(found);
                }
            }
        }
        None
    }

    #[test]
    fn early_input_view_flushes_living_mob_on_move_and_keydown_without_dm_hooks() {
        let mut vm = test_vm(r#"
/world
    maxx = 20
    maxy = 20
    maxz = 1
    view = 4
    tick_lag = 0.5
    turf = /turf/floor
/turf/floor
    icon = 't.dmi'
    icon_state = "floor"
/turf/wall
    icon = 't.dmi'
    icon_state = "wall"
    opacity = 1
    density = 1
/mob/crew
    icon = 't.dmi'
    icon_state = "crew"
/mob/crew/Login()
    ..()
    loc = locate(5, 5, 1)
/client/verb/keyDown(key as text)
    if(key == "W")
        Move(get_step(mob, NORTH), NORTH)
"#);
        // Place an opaque wall right beside the walkway (at (8,6), adjacent to (7,5) and (7,6)
        // without blocking (7,5)->(7,6)) so ray-FOW (`sight_shade`) exercises `prev_eye_delta`
        // carry-over across early flush and end-of-tick.
        let wall_turf = *vm.grid.get(&(8, 6, 1)).unwrap();
        vm.set_var(&Value::Ref(wall_turf), "opacity", Value::Num(1.0)).unwrap();
        vm.set_var(&Value::Ref(wall_turf), "density", Value::Num(1.0)).unwrap();

        let (tx, rx) = std::sync::mpsc::channel();
        let client = vm.connect(
            &Login {
                key: "LivingText".into(),
                locale: "en".into(),
                token: String::new(),
                cid: "lt1".into(),
                address: "127.0.0.1".into(),
                view_delta: true,
            },
            crate::net::WsOut::from_channel(tx),
        );
        let ray_client = vm.connect(
            &Login {
                key: "LivingRay".into(),
                locale: "en".into(),
                token: String::new(),
                cid: "lr1".into(),
                address: "127.0.0.1".into(),
                view_delta: true,
            },
            crate::net::WsOut::test_browser_full(),
        );
        let mob = vm.client_mob(client).unwrap();
        let ray_mob = vm.client_mob(ray_client).unwrap();
        vm.relocate(mob, Some(*vm.grid.get(&(5, 5, 1)).unwrap()));
        vm.relocate(ray_mob, Some(*vm.grid.get(&(5, 5, 1)).unwrap()));

        let drain_views = |rx: &std::sync::mpsc::Receiver<String>| -> Vec<serde_json::Value> {
            rx.try_iter()
                .filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                .filter(|m| matches!(m["t"].as_str(), Some("view" | "view_delta")))
                .collect()
        };

        // 1. Pre-initial-view safety: moving before initial `send_views()` (`last_snapshot.is_none()`)
        //    must NEVER flush early.
        drain_views(&rx);
        vm.handle_input(client, r#"{"t":"move","dir":4,"seq":1}"#);
        assert!(drain_views(&rx).is_empty(), "must not emit early view before initial snapshot");
        assert_eq!(vm.coords(mob), Some((6, 5, 1)));

        // Tick 1: initial full view establishes `last_snapshot` for both clients.
        vm.tick_start = std::time::Instant::now();
        vm.tick();
        let initial = drain_views(&rx);
        assert_eq!(initial.len(), 1);
        assert_eq!(initial[0]["t"], "view");
        assert_eq!((initial[0]["cx"].as_i64(), initial[0]["cy"].as_i64()), (Some(6), Some(5)));
        vm.clients[&ray_client].out.clear_test_views();
        let ray_seq_1 = vm.clients[&ray_client].binary_seq;

        // 2. Direct `t:"move"` for living mobs flushes IMMEDIATELY during `handle_input`
        //    (before `vm.tick()` runs), with zero DM hooks!
        vm.tick_start = std::time::Instant::now();
        vm.handle_input(client, r#"{"t":"move","dir":4,"seq":2}"#);
        let early = drain_views(&rx);
        assert_eq!(early.len(), 1, "t:\"move\" must flush an early view frame immediately");
        assert_eq!((early[0]["cx"].as_i64(), early[0]["cy"].as_i64()), (Some(7), Some(5)));

        vm.handle_input(ray_client, r#"{"t":"move","dir":4,"seq":2}"#);
        let ray_seq_early = vm.clients[&ray_client].binary_seq;
        assert_eq!(
            ray_seq_early,
            ray_seq_1 + 1,
            "ray-FOW binary client must also flush early on t:\"move\""
        );
        vm.clients[&ray_client].out.clear_test_views();

        // End-of-tick `vm.tick()` with no further scene changes must emit ZERO duplicate frames
        // for BOTH the text-delta client AND the ray-FOW client walking past an opaque wall!
        vm.tick();
        assert!(
            drain_views(&rx).is_empty(),
            "end-of-tick must emit zero redundant duplicate frames when scene is unchanged"
        );
        assert_eq!(
            vm.clients[&ray_client].binary_seq, ray_seq_early,
            "ray-FOW client near an opaque wall must not emit a duplicate same-tick frame"
        );

        // 3. `t:"command"` (`keyDown "W"`) flushes immediately during `handle_input` too!
        vm.tick_start = std::time::Instant::now();
        vm.handle_input(client, r#"{"t":"command","text":"keyDown \"W\""}"#);
        let early_kd = drain_views(&rx);
        assert_eq!(early_kd.len(), 1, "keyDown command must flush an early view frame immediately");
        assert_eq!((early_kd[0]["cx"].as_i64(), early_kd[0]["cy"].as_i64()), (Some(7), Some(6)));
        vm.tick();
        assert!(drain_views(&rx).is_empty(), "zero duplicate frame after keyDown early flush");

        // 4. `t:"cmd"` (`verb: "keyDown"`) flushes immediately, and a second move in the SAME tick
        //    respects the 1-early-flush-per-client-per-tick cap while end-of-tick delivers the 2nd move!
        vm.tick_start = std::time::Instant::now();
        vm.handle_input(client, r#"{"t":"cmd","verb":"keyDown","arg":"W"}"#);
        let first_early = drain_views(&rx);
        assert_eq!(first_early.len(), 1);
        assert_eq!((first_early[0]["cx"].as_i64(), first_early[0]["cy"].as_i64()), (Some(7), Some(7)));

        vm.handle_input(client, r#"{"t":"move","dir":4,"seq":3}"#);
        assert!(
            drain_views(&rx).is_empty(),
            "second move in the same tick must respect the 1 early flush per client per tick cap"
        );
        assert_eq!(vm.coords(mob), Some((8, 7, 1)));

        vm.tick();
        let eot = drain_views(&rx);
        assert_eq!(eot.len(), 1, "end-of-tick must deliver the second move from the same tick");
        assert_eq!((eot[0]["cx"].as_i64(), eot[0]["cy"].as_i64()), (Some(8), Some(7)));
    }

    #[test]
    fn native_mouse_up_and_drop_fallback_on_missing_target_and_hud_hover_and_remote_z_turf() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("equipment.dmi"),
            include_bytes!("../../../tests/native/equipment.dmi"),
        )
        .unwrap();
        let dme = dir.path().join("native_mouse.dme");
        std::fs::write(&dme, r#"
/world
    maxx = 10
    maxy = 10
    maxz = 2
    view = 4
/turf/floor
    name = "floor"
    icon = 'equipment.dmi'
/obj/target
    name = "target"
    icon = 'equipment.dmi'
/obj/hud_btn
    name = "hud_btn"
    icon = 'equipment.dmi'
    screen_loc = "1,1"
/obj/camera
    name = "cam"
    icon = 'equipment.dmi'
/mob/Login()
    ..()
    loc = locate(3, 3, 1)
/client
    var/list/events = list()
    MouseUp(object, location, control, params)
        events += "up:[isnull(object) ? "null" : object.name]:[isnull(location) ? "null" : location.name]:[control]"
    MouseDrop(src_object, over_object, src_location, over_location, src_control, over_control, params)
        events += "drop:[isnull(src_object) ? "null" : src_object.name]:[isnull(over_object) ? "null" : over_object.name]:[isnull(over_location) ? "null" : over_location.name]"
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        let resources = crate::byond_resources::Resources::load(
            dir.path(),
            vec!["equipment.dmi".into()],
            &dir.path().join("native_mouse.rsc"),
            false,
        )
        .unwrap();
        vm.ext.native_resources = Some(std::sync::Arc::new(resources));
        vm.boot(&[]).unwrap();

        let (tx, _rx) = std::sync::mpsc::channel();
        let client = vm.connect(
            &Login {
                key: "NativeMouse".into(),
                locale: "en".into(),
                token: String::new(),
                cid: "nm1".into(),
                address: "127.0.0.1".into(),
                view_delta: false,
            },
            crate::net::WsOut::from_native_channel(tx),
        );
        let mob = vm.client_mob(client).unwrap();
        let t_ty = vm.find_type("/obj/target").unwrap();
        let src_obj = vm.instantiate(t_ty).unwrap();
        let gone_obj = vm.instantiate(t_ty).unwrap();
        let turf_1 = *vm.grid.get(&(3, 3, 1)).unwrap();
        vm.relocate(src_obj, Some(turf_1));
        vm.relocate(gone_obj, Some(turf_1));

        // Add a HUD button to client.screen with loc = null.
        let hud_ty = vm.find_type("/obj/hud_btn").unwrap();
        let hud_btn = vm.instantiate(hud_ty).unwrap();
        if let Ok(Value::List(screen)) = vm.get_var_sym(&Value::Ref(client), sym::SCREEN) {
            screen.borrow_mut().items.push(Value::Ref(hud_btn));
        }

        // Render initial native view so wire IDs are allocated.
        vm.tick_start = std::time::Instant::now();
        vm.tick();
        let src_wire = vm.clients[&client].native.as_ref().unwrap().wire_id(src_obj).unwrap();
        let gone_wire = vm.clients[&client].native.as_ref().unwrap().wire_id(gone_obj).unwrap();
        let hud_wire = vm.clients[&client].native.as_ref().unwrap().wire_id(hud_btn).unwrap();

        // 1. HUD hover resolves via `client_screen_contains` even when `native.reach` is cleared
        //    (proving `view_contains` is bypassed on HUD elements).
        vm.clients.get_mut(&client).unwrap().native.as_mut().unwrap().forget_reach();
        assert!(!vm.view_contains(client, hud_btn));
        let hud_res = vm.resolve_native_ref(client, mob, &json!({"kind": "ref", "id": hud_wire}));
        assert_eq!(hud_res.map(|(id, ..)| id), Some(Some(hud_btn)));

        // 2. Delete `gone_obj` before MouseUp and MouseDrop arrive -> both still invoke DM procs with null fallback!
        vm.delete(gone_obj).unwrap();
        vm.handle_input(
            client,
            &json!({
                "t": "native_mouse_up",
                "target": {"kind": "ref", "id": gone_wire},
                "loc": {"kind": "turf", "x": 3, "y": 3},
                "control": "mapwindow.map",
                "raw_params": "left=1;button=left",
            })
            .to_string(),
        );
        // Also test MouseUp released outside map control (`control: null`).
        vm.handle_input(
            client,
            &json!({
                "t": "native_mouse_up",
                "target": {"kind": "null"},
                "loc": {"kind": "null"},
                "control": null,
                "raw_params": "",
            })
            .to_string(),
        );
        // MouseDrop where `over` target was deleted falls back to `(null, null)`.
        vm.handle_input(
            client,
            &json!({
                "t": "native_mouse_drop",
                "src": {"kind": "ref", "id": src_wire},
                "over": {"kind": "ref", "id": gone_wire},
                "src_loc": {"kind": "turf", "x": 3, "y": 3},
                "over_loc": {"kind": "ref", "id": gone_wire},
                "src_control": "mapwindow.map",
                "over_control": "mapwindow.map",
                "raw_params": "left=1;button=left",
            })
            .to_string(),
        );
        let events = match vm.get_var(&Value::Ref(client), "events").unwrap() {
            Value::List(l) => l.borrow().items.iter().map(|v| vm.flat(v).to_string()).collect::<Vec<_>>(),
            other => panic!("expected list, got {other:?}"),
        };
        assert_eq!(
            events,
            vec![
                "up:null:null:mapwindow.map",
                "up:null:null:",
                "drop:target:null:null",
            ]
        );

        // 3. Remote-Z turf resolution: mob stays on z=1 while client.eye moves to camera on z=2!
        let cam_ty = vm.find_type("/obj/camera").unwrap();
        let cam = vm.instantiate(cam_ty).unwrap();
        let turf_z2 = *vm.grid.get(&(6, 7, 2)).unwrap();
        vm.relocate(cam, Some(turf_z2));
        vm.set_var(&Value::Ref(client), "eye", Value::Ref(cam)).unwrap();
        vm.set_var(&Value::Ref(client), "perspective", Value::Num(1.0)).unwrap();
        assert_eq!(vm.coords(mob).map(|(_, _, z)| z), Some(1));
        vm.tick_start = std::time::Instant::now();
        vm.tick();
        let resolved_turf = vm.resolve_native_ref(client, mob, &json!({"kind": "turf", "x": 6, "y": 7}));
        assert_eq!(
            resolved_turf.map(|(id, ..)| id),
            Some(Some(turf_z2)),
            "remote-Z camera/AI turf click must resolve on eye/window Z=2, not mob Z=1"
        );
    }

    #[test]
    fn ws_mouse_exited_fires_after_hud_item_removed_and_mob_switched() {
        // Reproduces stuck hover tooltips when a player hovers an inventory/storage item on
        // `client.screen`, then dies & ghosts (switching `client.mob` and clearing the old
        // inventory HUD while the hovered item remains alive inside the corpse's backpack).
        let src = r#"
/client/var/log = ""
/obj/ammo_box
    name = "Ammo Box"
    screen_loc = "CENTER,SOUTH"
    MouseEntered()
        usr.client.log += "enter:[usr.name]:[name];"
    MouseExited()
        usr.client.log += "exit:[usr.name]:[name];"

/obj/secret_box
    name = "Secret Box"
    MouseExited()
        usr.client.log += "spoofed;"

/mob/human
    name = "Human"

/mob/ghost
    name = "Ghost"

/world
    maxx = 5
    maxy = 5
    maxz = 1
    mob = /mob/human
"#;
        let mut vm = test_vm(src);
        let (tx, _rx) = std::sync::mpsc::channel();
        let client = vm.connect(
            &Login {
                key: "Alice".into(),
                locale: "en".into(),
                token: String::new(),
                cid: String::new(),
                address: "127.0.0.1".into(),
                view_delta: false,
            },
            crate::net::WsOut::from_channel(tx),
        );
        let human = vm.client_mob(client).unwrap();
        let box_ty = vm.find_type("/obj/ammo_box").unwrap();
        let ammo_box = vm.instantiate(box_ty).unwrap();
        // Ammo box sits inside the human's inventory (not on a turf) and is shown on client.screen.
        vm.relocate(ammo_box, Some(human));
        if let Ok(Value::List(screen)) = vm.get_var(&Value::Ref(client), "screen") {
            screen.borrow_mut().items.push(Value::Ref(ammo_box));
        }

        let secret_ty = vm.find_type("/obj/secret_box").unwrap();
        let secret_box = vm.instantiate(secret_ty).unwrap();
        vm.relocate(secret_box, Some(human));

        // 1. Hover ammo_box while alive.
        vm.handle_input(
            client,
            &json!({"t": "mouse_entered", "id": ammo_box.0, "ix": 16, "iy": 16}).to_string(),
        );
        // 2. Player dies & becomes a ghost: HUD clears and client.mob switches to /mob/ghost,
        //    while ammo_box stays alive inside the corpse (not in client.screen, not on a turf).
        if let Ok(Value::List(screen)) = vm.get_var(&Value::Ref(client), "screen") {
            screen.borrow_mut().items.clear();
        }
        let ghost_ty = vm.find_type("/mob/ghost").unwrap();
        let ghost = vm.instantiate(ghost_ty).unwrap();
        let start_turf = *vm.grid.get(&(2, 2, 1)).unwrap();
        vm.relocate(ghost, Some(start_turf));
        vm.set_var(&Value::Ref(client), "mob", Value::Ref(ghost)).unwrap();

        // 3. Client sends mouse_exited for the vanished HUD item -> MUST still fire MouseExited!
        vm.handle_input(
            client,
            &json!({"t": "mouse_exited", "id": ammo_box.0, "ix": 16, "iy": 16}).to_string(),
        );
        // 4. Spoofed mouse_exited for an unhovered hidden object MUST still be rejected.
        vm.handle_input(
            client,
            &json!({"t": "mouse_exited", "id": secret_box.0, "ix": 16, "iy": 16}).to_string(),
        );
        // 5. Duplicate mouse_exited after hover state was cleared MUST be rejected.
        vm.handle_input(
            client,
            &json!({"t": "mouse_exited", "id": ammo_box.0, "ix": 16, "iy": 16}).to_string(),
        );

        let log = vm.get_var(&Value::Ref(client), "log").unwrap();
        assert_eq!(
            vm.flat(&log).as_ref(),
            "enter:Alice:Ammo Box;exit:Ghost:Ammo Box;",
            "MouseExited must still fire after hovered HUD item leaves client.screen on death/ghostize"
        );
    }

    fn walk_file_count(dir: &std::path::Path) -> usize {
        let mut count = 0;
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    count += walk_file_count(&path);
                } else if path.is_file() {
                    count += 1;
                }
            }
        }
        count
    }
}
