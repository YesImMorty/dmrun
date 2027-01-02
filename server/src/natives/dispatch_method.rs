use crate::interp::*;
use crate::value::*;
use super::encoding::hash;
use super::util::{arg, num};

fn icon_method_params(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "New" => &["icon", "icon_state", "dir", "frame", "moving"],
        "Insert" => &["new_icon", "icon_state", "dir", "frame", "moving", "delay"],
        "Blend" => &["icon", "function", "x", "y"],
        "Scale" => &["width", "height"],
        "Crop" => &["x1", "y1", "x2", "y2"],
        "Shift" => &["dir", "offset", "wrap"],
        "Turn" => &["angle"],
        "Flip" => &["dir"],
        "ChangeOpacity" => &["opacity"],
        "SetIntensity" => &["r", "g", "b"],
        "SwapColor" => &["old_rgb", "new_rgb"],
        "DrawBox" => &["rgb", "x1", "y1", "x2", "y2"],
        "GetPixel" => &["x", "y", "icon_state", "dir", "frame", "moving"],
        _ => return None,
    })
}

impl Vm {
    fn has_builtin_method(&self, src: &Value, name: &str) -> bool {
        let Some(id) = src.as_ref() else { return false };
        let Some(obj) = self.obj(id) else { return false };
        let root = self.tree.root().index();
        let mut cur = Some(obj.ty);
        while let Some(ty) = cur {
            if ty == root {
                break;
            }
            if let Some(p) = self.ty(ty).procs.get(name) {
                if p.value.iter().any(|v| v.location.is_builtins()) {
                    return true;
                }
            }
            cur = self.parent_type_of(ty);
        }
        false
    }

    pub fn native_method(&mut self, src: &Value, name: &str, args: Vec<Value>, usr: Value) -> RtResult<Value> {
        let is_builtin = self.has_builtin_method(src, name);
        self.native_method_pos_checked(src, name, &args, usr, is_builtin)
    }

    pub fn native_method_named(&mut self, src: &Value, name: &str, args: Vec<(Option<String>, Value)>, usr: Value) -> RtResult<Value> {
        let is_builtin = self.has_builtin_method(src, name);
        self.native_method_named_checked(src, name, args, usr, is_builtin)
    }

    pub(crate) fn native_method_named_checked(
        &mut self,
        src: &Value,
        name: &str,
        args: Vec<(Option<String>, Value)>,
        usr: Value,
        is_builtin: bool,
    ) -> RtResult<Value> {
        let roots = crate::gc::TemporaryRoots::new(self);
        for value in [src, &usr].into_iter().chain(args.iter().map(|(_, v)| v)) {
            if matches!(value, Value::Ref(_) | Value::Icon(_) | Value::List(_) | Value::Pointer(_)) {
                self.gc_push_root(value.clone());
            }
        }
        if name == "Profile" && src.as_ref() == Some(self.world) {
            let mut ordered = [Value::Null, Value::Null, Value::Null];
            for (i, (name, value)) in args.into_iter().enumerate() {
                let slot = match name.as_deref() {
                    Some("command") => 0, Some("type") => 1, Some("format") => 2, None => i, _ => continue,
                };
                if let Some(target) = ordered.get_mut(slot) { *target = value; }
            }
            let out = self.world_profile(&ordered);
            drop(roots);
            return self.end_proc(out);
        }
        if name == "Export" && src.as_ref() == Some(self.world) {
            let params = ["Addr", "File", "Persist", "Clients", "Method"];
            let mut ordered = [Value::Null, Value::Null, Value::Null, Value::Null, Value::Null];
            for (i, (name, value)) in args.into_iter().enumerate() {
                let slot = name.as_deref()
                    .map_or(Some(i), |name| params.iter().position(|param| param.eq_ignore_ascii_case(name)));
                if let Some(target) = slot.and_then(|slot| ordered.get_mut(slot)) {
                    *target = value;
                }
            }
            let result = self.world_export(&ordered);
            drop(roots);
            return result.and_then(|v| self.end_proc(v));
        }
        if name == "New" {
            if let Some(id) = src.as_ref() {
                let is_vector = self.obj(id).is_some_and(|o| self.ty_vector == Some(o.ty));
                if is_vector && args.iter().any(|(k, _)| k.is_some()) {
                    drop(roots);
                    return err("arglist not allowed in new /vector()");
                }
                let image_only = self.obj(id).is_some_and(|o| {
                    self.has_type_flag(o.ty, tflags::IMAGE) && !self.is_subtype_path(id, "/mutable_appearance")
                });
                if image_only {
                    self.init_image_args(id, args)?;
                    drop(roots);
                    return self.end_proc(Value::Null);
                }
            }
        }
        if let Some(id) = src.as_ref().filter(|id| self.obj(*id).is_some_and(|o| Some(o.ty) == self.ty_icon)) {
            if let Some(params) = icon_method_params(name) {
                let pos = super::util::order_named_args(params, args);
                let result = self.native_method_inner(src, name, &pos, usr, is_builtin);
                drop(roots);
                return result.and_then(|v| self.end_proc(v));
            }
            let _ = id;
        }
        let pos: Vec<Value> = args.into_iter().map(|(_, v)| v).collect();
        let result = self.native_method_inner(src, name, &pos, usr, is_builtin);
        drop(roots);
        result.and_then(|v| self.end_proc(v))
    }

    pub fn native_method_pos(&mut self, src: &Value, name: &str, args: &[Value], usr: Value) -> RtResult<Value> {
        let is_builtin = self.has_builtin_method(src, name);
        self.native_method_pos_checked(src, name, args, usr, is_builtin)
    }

    pub(crate) fn native_method_pos_checked(
        &mut self,
        src: &Value,
        name: &str,
        args: &[Value],
        usr: Value,
        is_builtin: bool,
    ) -> RtResult<Value> {
        // Fast leaf dispatch for `/regex` Replace/Find without callback ProcRef:
        // never runs DM code or triggers GC, so skip TemporaryRoots & type_path lookup.
        if let Value::Ref(id) = *src {
            if matches!(name, "Replace_char" | "Replace" | "Find_char" | "Find")
                && self.ext.regexes.contains_key(&id)
                && !matches!(args.get(1), Some(Value::ProcRef(_)))
            {
                let res = match name {
                    "Replace" | "Replace_char" => {
                        let start = match args.get(2) { Some(Value::Num(n)) => *n, _ => 1.0 };
                        let input = args.first().unwrap_or(&Value::Null);
                        let rep = args.get(1).unwrap_or(&Value::Null);
                        self.regex_replace(id, input, rep, usr, start, num(args, 3, 0.0), name == "Replace_char")
                    }
                    _ => {
                        let hay = self.flat(args.first().unwrap_or(&Value::Null));
                        let start = match args.get(1) { Some(Value::Num(n)) => Some(*n), _ => None };
                        self.regex_find_rc(id, &hay, start, num(args, 2, 0.0), name == "Find_char")
                    }
                };
                return res.and_then(|v| self.end_proc(v));
            }
        }
        let roots = crate::gc::TemporaryRoots::new(self);
        for value in [src, &usr].into_iter().chain(args.iter()) {
            if matches!(value, Value::Ref(_) | Value::Icon(_) | Value::List(_) | Value::Pointer(_)) {
                self.gc_push_root(value.clone());
            }
        }
        let result = self.native_method_inner(src, name, args, usr, is_builtin);
        drop(roots);
        result.and_then(|v| self.end_proc(v))
    }

    fn native_method_inner(&mut self, src: &Value, name: &str, args: &[Value], usr: Value, is_builtin: bool) -> RtResult<Value> {
        if name == "Del" {
            // world.Del() triggers world shutdown (matching stock BYOND 516.1689).
            // client/Del disconnects the mob when the override calls ..().
            // Everything else goes away here, so an override without ..() keeps it.
            if let Value::Ref(id) = src {
                if *id == self.world {
                    if self.finishing_world {
                        return Ok(Value::Null);
                    }
                    if self.standby_mode {
                        crate::standby::abort_standby("world.Del()");
                    }
                    if self.defer_savefile_exit(false) {
                        return Ok(Value::Null);
                    }
                    self.flush_extension_audit();
                    self.flush_savefiles_at_exit()?;
                    self.finalize_recordings()?;
                    crate::exit_world(0, None);
                }
                match self.kind(src) {
                    Some(Kind::Client) => self.detach_client(*id),
                    Some(Kind::Area) => self.destroy_area(*id),
                    None | Some(Kind::World | Kind::Turf) => {}
                    Some(_) => self.destroy_with_contents(*id)?,
                }
            }
            return Ok(Value::Null);
        }
        if let Some(v) = self.native_method_ext(src, name, &args, usr.clone(), is_builtin)? {
            return Ok(v);
        }
        let kind = self.kind(src);
        Ok(match name {
            "New" if kind == Some(Kind::Client) => return self.client_default_new(src.as_ref().unwrap()),
            "Command" if kind == Some(Kind::Client) => {
                // Default client.Command(text): dispatch a matching verb on the mob
                // or client if present (without re-entering client.Command), else no-op.
                let client_id = src.as_ref().unwrap();
                let line = self.flat(&arg(args, 0)).to_string();
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    let (verb_word, rest) = trimmed.split_once(' ').unwrap_or((trimmed, ""));
                    let mob = self.obj(client_id).and_then(|o| o.vars.get_sym(sym::MOB)).and_then(Value::as_ref);
                    let found = mob
                        .and_then(|m| self.find_object_verb(m, verb_word).map(|(n, _)| (Value::Ref(m), n)))
                        .or_else(|| self.find_object_verb(client_id, verb_word).map(|(n, _)| (Value::Ref(client_id), n)));
                    if let Some((target, verb_name)) = found {
                        let rest = rest.trim();
                        let fwd = if rest.is_empty() { Vec::new() } else { vec![(None, Value::str(rest))] };
                        return self.call_proc(target, &verb_name, fwd, mob.map(Value::Ref).unwrap_or_else(|| src.clone()));
                    }
                }
                Value::Null
            }
            "Topic" if kind == Some(Kind::Client) => {
                // Default client/Topic(): hand the link to its src datum, but never
                // recurse back into the client itself (e.g. `?src=[REF(client)];reload_statbrowser=1`).
                match (args.get(2), src) {
                    (Some(hsrc @ Value::Ref(h_id)), Value::Ref(s_id)) if h_id != s_id => {
                        let fwd = vec![(None, arg(&args, 0)), (None, arg(&args, 1))];
                        return self.call_proc(hsrc.clone(), "Topic", fwd, usr);
                    }
                    _ => Value::Null,
                }
            }
            // Default client.Click()/DblClick(): the clicked object's own proc.
            "Click" | "DblClick" | "MouseDown" | "MouseUp" | "MouseDrag" | "MouseDrop" if kind == Some(Kind::Client) => match args.first() {
                Some(obj @ Value::Ref(_)) => {
                    let fwd = args.iter().skip(1).map(|v| (None, v.clone())).collect();
                    return self.call_proc(obj.clone(), name, fwd, usr);
                }
                _ => Value::Null,
            },
            // client.Stat(): the panels of client.statobj (the mob by default).
            "Stat" if kind == Some(Kind::Client) => {
                let statobj = match self.get_var(src, "statobj")? {
                    Value::Ref(o) => Value::Ref(o),
                    _ => self.get_var(src, "mob")?,
                };
                if matches!(statobj, Value::Ref(_)) {
                    return self.call_proc(statobj, "Stat", Vec::new(), usr);
                }
                Value::Null
            }
            // Mouse hover/wheel on the client forward to the object, as clicks do.
            "MouseEntered" | "MouseExited" | "MouseMove" | "MouseWheel" if kind == Some(Kind::Client) => match args.first() {
                Some(obj @ Value::Ref(_)) => {
                    let fwd = args.iter().skip(1).map(|v| (None, v.clone())).collect();
                    return self.call_proc(obj.clone(), name, fwd, usr);
                }
                _ => Value::Null,
            },
            "New" | "Del" | "Entered" | "Exited" | "Bump" | "Click" | "DblClick" | "Logout" | "Topic" | "Stat"
            | "Crossed" | "Uncrossed" | "MouseDown" | "MouseUp" | "MouseDrag" | "MouseDrop" | "MouseEntered" | "MouseExited"
            | "MouseMove" | "MouseWheel" | "Tick" | "Center" => Value::Null,
            // A turf's default Exit() asks what the mover leaves behind Uncross().
            "Exit" if kind == Some(Kind::Turf) => {
                let (Some(turf), Some(mover)) = (src.as_ref(), args.first().and_then(|v| v.as_ref())) else { return Ok(Value::bool(true)) };
                if self.overridden("Uncross") {
                    let new_turf = args.get(1).and_then(|v| v.as_ref()).filter(|&n| self.obj(n).is_some_and(|o| o.kind == Kind::Turf));
                    let custom_bounds = !self.has_default_bounds_id(mover);
                    let dest_turfs = if custom_bounds { new_turf.map(|n| self.bounds_turfs_at(mover, n)) } else { None };
                    let has_multi = !self.ext.bound_locs.is_empty();
                    for o in self.movables_in(turf, mover) {
                        let still_overlaps = if let Some(ref dt) = dest_turfs {
                            dt.iter().any(|&t| self.obj(t).is_some_and(|obj| obj.contents.contains(o)))
                        } else if has_multi {
                            new_turf.is_some_and(|nt| self.obj(nt).is_some_and(|obj| obj.contents.contains(o)))
                        } else {
                            new_turf == Some(turf)
                        };
                        if still_overlaps {
                            continue;
                        }
                        if !self.outside_try(|vm| vm.call_proc(Value::Ref(o), "Uncross", vec![(None, Value::Ref(mover))], usr.clone()))?.truthy() {
                            return Ok(Value::bool(false));
                        }
                    }
                }
                Value::bool(true)
            }
            "Exit" | "Uncross" => Value::bool(true),
            // Overlap is allowed unless both are dense.
            "Cross" => {
                let dense = |vm: &Vm, v: &Value| v.as_ref().and_then(|id| vm.obj(id)).and_then(|o| o.vars.get_sym(sym::DENSITY)).is_some_and(|d| d.truthy());
                let other = args.first().cloned().unwrap_or(Value::Null);
                Value::bool(!(dense(self, src) && dense(self, &other)))
            }
            // The player's arrow keys: a step that way through client.Move().
            d @ ("North" | "South" | "East" | "West" | "Northeast" | "Northwest" | "Southeast" | "Southwest") if kind == Some(Kind::Client) => {
                let dir = match d {
                    "North" => 1, "South" => 2, "East" => 4, "West" => 8,
                    "Northeast" => 5, "Northwest" => 9, "Southeast" => 6, _ => 10,
                };
                let mob = self.get_var(src, "mob")?;
                let Some(mob) = mob.as_ref().filter(|&m| self.coords(m).is_some()) else { return Ok(Value::bool(false)) };
                let target = self.player_step_target(mob, dir);
                return self.call_proc(src.clone(), "Move", vec![(None, target), (None, Value::Num(dir as f32))], usr);
            }
            // client.MeasureText(text, style, width): the maptext's size as the
            // player's browser lays it out, "WxH".
            "MeasureText" if kind == Some(Kind::Client) => {
                let client = src.as_ref().unwrap();
                let mut text = self.flat(&arg(&args, 0)).to_string();
                if text.is_empty() { return Ok(Value::Null); }
                if let Some(connection) = self.clients.get(&client).filter(|c| c.native.is_some()) {
                    let slot = |path: &str| crate::world::native_view::native_flick_icon_slot(
                        self.ext.native_resources.as_deref(), &connection.out, &self.rsc_root, path,
                    );
                    text = crate::world::native_view::native_inline_icons(&text, slot).into_owned();
                }
                let style = self.flat(&arg(&args, 1)).to_string();
                let width = num(&args, 2, 0.0);
                let values = self.client_query(client, serde_json::json!({ "t": "measure", "text": text, "style": style, "width": width }));
                Value::str(values.get("size").and_then(|v| v.as_str()).unwrap_or("0x0"))
            }
            // client.RenderIcon(object): the player's client draws it; a PNG file.
            "RenderIcon" if kind == Some(Kind::Client) => {
                let client = src.as_ref().unwrap();
                let target = arg(&args, 0);
                let Some(app) = self.appearance_json(&target, None, 0) else { return Ok(Value::Null) };
                let values = self.client_query(client, serde_json::json!({ "t": "render_icon", "app": app }));
                let Some(png) = values.get("png").and_then(|v| v.as_str()).map(crate::savefile::base64_decode).filter(|d| !d.is_empty()) else { return Ok(Value::Null) };
                let digest = hash("md5", &png).unwrap_or_default();
                let dir = std::path::PathBuf::from("data/dmrun-rsc");
                let _ = std::fs::create_dir_all(&dir);
                let file = dir.join(format!("render-{digest}.png"));
                let _ = std::fs::write(&file, &png);
                Value::Resource(file.to_string_lossy().into())
            }
            // client.SoundQuery(): /sound datums for what the player hears now.
            "SoundQuery" if kind == Some(Kind::Client) => {
                let client = src.as_ref().unwrap();
                let values = self.client_query(client, serde_json::json!({ "t": "soundquery" }));
                let playing: Vec<serde_json::Value> = values.get("sounds").and_then(|v| v.as_array()).cloned().unwrap_or_default();
                let mut out = Vec::new();
                for s in playing {
                    let sound = self.new_builtin("/sound", &[])?;
                    let n = |k: &str| Value::Num(s.get(k).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32);
                    let file = s.get("file").and_then(|v| v.as_str()).map(|f| Value::Resource(f.into())).unwrap_or(Value::Null);
                    for (k, v) in [("file", file), ("channel", n("channel")), ("repeat", n("repeat")), ("status", n("status")), ("offset", n("offset")), ("len", n("len")), ("wait", n("wait"))] {
                        self.set_var(&sound, k, v)?;
                    }
                    out.push(sound);
                }
                Value::list(out)
            }
            "IsByondMember" if kind == Some(Kind::Client) => {
                let is_member = src
                    .as_ref()
                    .and_then(|c| self.clients.get(&c))
                    .and_then(|conn| conn.out.byond_hub_info())
                    .is_some_and(|info| info.is_byond_member);
                Value::bool(is_member)
            }
            "CheckPassport" if kind == Some(Kind::Client) => {
                let passport_id = args
                    .first()
                    .map(|v| self.flat(v).to_string())
                    .unwrap_or_default();
                let has_passport = src
                    .as_ref()
                    .and_then(|c| self.clients.get(&c))
                    .and_then(|conn| conn.out.byond_hub_info())
                    .is_some_and(|info| info.has_passport(&passport_id));
                Value::bool(has_passport)
            }
            "IsByondMember" | "CheckPassport" | "GetCredits" | "PayCredits" | "AddCredits" | "SetMedal" | "ClearMedal" | "GetMedal" => Value::Num(0.0),
            // client.AllowUpload(filename, filelength): allows upload by default (returns 1).
            "AllowUpload" if kind == Some(Kind::Client) => Value::Num(1.0),
            "Export" if kind == Some(Kind::Client) => self.client_export(src.as_ref().unwrap(), args)?,
            "Import" if kind == Some(Kind::Client) => self.client_import(src.as_ref().unwrap()),
            "SendPage" if kind == Some(Kind::Client) => self.client_send_page(src.as_ref().unwrap(), args),
            "Repop" if matches!(kind, Some(Kind::World | Kind::Client)) => Value::Null,
            "GetScores" | "SetScores" | "Import" | "GetAPI" | "SetAPI" | "SendPage" | "AllowUpload" | "Repop" => Value::Null,
            // A turf's default Enter(): refused by a dense turf for a dense mover,
            // or by anything there whose Cross() says no.
            "Enter" if kind == Some(Kind::Turf) => {
                let (Some(turf), Some(mover)) = (src.as_ref(), args.first().and_then(|v| v.as_ref())) else {
                    return Ok(Value::bool(true));
                };
                if self.is_dense(mover) && self.is_dense(turf) {
                    self.gc_retain_id(turf);
                    if let Some(old) = self.last_obstacle.replace(turf) {
                        self.gc_release_id(old);
                    }
                    return Ok(Value::bool(false));
                }
                let custom = self.overridden("Cross");
                let has_multi = !self.ext.bound_locs.is_empty();
                let custom_bounds = !self.has_default_bounds_id(mover);
                let old_turf = args.get(1).and_then(|v| v.as_ref()).filter(|&o| self.obj(o).is_some_and(|obj| obj.kind == Kind::Turf));
                let mover_turf = self.obj(mover).and_then(|obj| obj.loc).filter(|&l| self.obj(l).is_some_and(|obj| obj.kind == Kind::Turf));
                let prev_turf = old_turf.or(mover_turf).filter(|&t| t != turf);
                let prev_turfs = if custom_bounds {
                    prev_turf.map(|pt| self.bounds_turfs_at(mover, pt))
                } else {
                    None
                };
                for o in self.movables_in(turf, mover) {
                    // Multi-tile overlaps (o.loc != turf) are checked by Move() so custom Enter()
                    // overrides cannot bypass overlapping bounds or miss multi-Bump callbacks.
                    if has_multi && self.obj(o).is_some_and(|obj| obj.loc != Some(turf)) {
                        continue;
                    }
                    // Skip objects already overlapped by the mover before entering this turf.
                    let already = if let Some(ref pts) = prev_turfs {
                        pts.iter().any(|&pt| self.obj(pt).is_some_and(|obj| obj.contents.contains(o)))
                    } else if has_multi {
                        prev_turf.is_some_and(|pt| self.obj(pt).is_some_and(|obj| obj.contents.contains(o)))
                    } else {
                        false
                    };
                    if already {
                        continue;
                    }
                    let ok = if custom {
                        self.outside_try(|vm| vm.call_proc(Value::Ref(o), "Cross", vec![(None, Value::Ref(mover))], usr.clone()))?.truthy()
                    } else {
                        !(self.is_dense(o) && self.is_dense(mover))
                    };
                    if !ok {
                        self.gc_retain_id(o);
                        if let Some(old) = self.last_obstacle.replace(o) {
                            self.gc_release_id(old);
                        }
                        return Ok(Value::bool(false));
                    }
                }
                Value::bool(true)
            }
            "Enter" => Value::bool(true),
            "Move" if kind == Some(Kind::Client) => {
                let mob = self.get_var(src, "mob")?;
                let Some(id) = mob.as_ref() else {
                    return Ok(Value::bool(false));
                };
                if let [Value::Ref(target), Value::Num(dir)] = args {
                    if let Some((turf, sx, sy)) = self.player_pixel_step(id, *dir as i32).filter(|&(t, ..)| t == *target) {
                        return self.call_proc_pos(mob, crate::interp::sym::MOVE, "Move",
                            &[Value::Ref(turf), Value::Num(*dir), Value::Num(sx as f32), Value::Num(sy as f32)], usr);
                    }
                }
                self.call_proc_pos(mob, crate::interp::sym::MOVE, "Move", args, usr)?
            }
            "Move" => return self.outside_try(|vm| vm.default_move(src.as_ref().unwrap(), args, usr)),
            // The default datum Read()/Write(): saved vars to and from a savefile.
            "Read" | "Write" if src.as_ref().is_some() && args.first().is_some_and(|f| self.savefile_id(f).is_some()) => {
                let (obj, sf) = (src.as_ref().unwrap(), self.savefile_id(&args[0]).unwrap());
                if name == "Read" { self.default_read(obj, sf)?; } else { self.default_write(obj, sf)?; }
                Value::Null
            }
            "Login" => {
                let id = src.as_ref().unwrap();
                if self.obj(id).and_then(|o| o.loc).is_none() {
                    if let Some(t) = self.first_open_turf() {
                        self.relocate(id, Some(t));
                    }
                }
                Value::Null
            }
            _ => {
                let ty = src.as_ref().and_then(|i| self.obj(i)).map(|o| self.type_path(o.ty)).unwrap_or("?");
                if is_builtin && self.lenient {
                    self.warn_once(&format!("m:{ty}.{name}"), &format!("lenient: native {ty}.{name}() missing, returned null"));
                    return Ok(Value::Null);
                }
                return err(format!("undefined proc or verb {ty}/{}().\n", name.replace('_', " ")));
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{Login, WsOut};
    use std::sync::mpsc;

    #[test]
    fn lenient_mode_errors_on_undefined_user_proc_but_allows_unimplemented_builtin() {
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("lenient_dispatch.dme");
            std::fs::write(
                &dme,
                r#"
/world
    maxx = 1
    maxy = 1
    maxz = 1

/var/global/after_undefined_pos = 0
/var/global/after_undefined_named = 0
/var/global/after_undefined_dyn = 0
/var/global/after_builtin_cmd = 0
/var/global/list/errors = list()

/world/Error(exception/e)
    errors += e.name

/mob/proc/ghostize(can_reenter = 1)
    return "ghosted:[can_reenter]"

/obj/mecha

/proc/call_undefined_pos(obj/mecha/M)
    M.ghostize(FALSE)
    after_undefined_pos = 1

/proc/call_undefined_named(obj/mecha/M)
    M.ghostize(can_reenter = FALSE)
    after_undefined_named = 1

/proc/call_undefined_dyn(obj/mecha/M)
    call(M, "ghostize")(FALSE)
    after_undefined_dyn = 1

/proc/call_unimplemented_builtin(client/C)
    C.Command("say hi")
    after_builtin_cmd = 1
"#,
            )
            .unwrap();

            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.lenient = true;
            vm.boot(&[]).unwrap();

            let (tx, _rx) = mpsc::channel();
            let login = Login {
                key: "Pilot".into(),
                locale: "en".into(),
                address: "127.0.0.1".into(),
                token: String::new(),
                cid: String::new(),
                view_delta: false,
            };
            let client = vm.connect(&login, WsOut::from_channel(tx));
            let turf = *vm.grid.get(&(1, 1, 1)).unwrap();
            let mecha_ty = vm.find_type("/obj/mecha").unwrap();
            let mecha = vm.instantiate(mecha_ty).unwrap();
            vm.relocate(mecha, Some(turf));

            let mut frame = Frame::new(Value::Null, Value::Null);
            vm.call_global_pub(&mut frame, "call_undefined_pos", vec![(None, Value::Ref(mecha))]).unwrap();
            vm.call_global_pub(&mut frame, "call_undefined_named", vec![(None, Value::Ref(mecha))]).unwrap();
            vm.call_global_pub(&mut frame, "call_undefined_dyn", vec![(None, Value::Ref(mecha))]).unwrap();
            vm.call_global_pub(&mut frame, "call_unimplemented_builtin", vec![(None, Value::Ref(client))]).unwrap();

            let read_num = |vm: &mut Vm, name: &str| {
                let sym = vm.syms.get(name).unwrap();
                vm.get_global_sym(sym).unwrap().unwrap().as_num().unwrap()
            };
            assert_eq!(read_num(&mut vm, "after_undefined_pos"), 0.0, "vm_enabled={vm_enabled}: positional undefined proc must abort");
            assert_eq!(read_num(&mut vm, "after_undefined_named"), 0.0, "vm_enabled={vm_enabled}: named undefined proc must abort");
            assert_eq!(read_num(&mut vm, "after_undefined_dyn"), 0.0, "vm_enabled={vm_enabled}: dynamic undefined proc must abort");
            assert_eq!(read_num(&mut vm, "after_builtin_cmd"), 1.0, "vm_enabled={vm_enabled}: unimplemented builtin must respect lenient=true");

            let err_sym = vm.syms.get("errors").unwrap();
            let errors = match vm.get_global_sym(err_sym).unwrap().unwrap() {
                Value::List(l) => l.borrow().items.iter().map(|v| vm.flat(v).to_string()).collect::<Vec<_>>(),
                other => panic!("expected errors list, got {other:?}"),
            };
            assert_eq!(
                errors,
                vec![
                    "undefined proc or verb /obj/mecha/ghostize().\n",
                    "undefined proc or verb /obj/mecha/ghostize().\n",
                    "undefined proc or verb /obj/mecha/ghostize().\n",
                ],
                "vm_enabled={vm_enabled}"
            );

            // client.Command() is now implemented, so it succeeds even with lenient = false.
            vm.lenient = false;
            let sym_after = vm.syms.get("after_builtin_cmd").unwrap();
            vm.globals.insert(sym_after, Value::Num(0.0));
            vm.call_global_pub(&mut frame, "call_unimplemented_builtin", vec![(None, Value::Ref(client))]).unwrap();
            assert_eq!(read_num(&mut vm, "after_builtin_cmd"), 1.0, "vm_enabled={vm_enabled}: client.Command() must succeed in non-lenient mode");

            // Unimplemented builtins still respect lenient=true and abort when lenient=false.
            vm.lenient = true;
            assert!(vm.native_method_pos_checked(&Value::Ref(client), "__unimplemented_builtin__", &[], Value::Null, true).is_ok());
            vm.lenient = false;
            assert!(vm.native_method_pos_checked(&Value::Ref(client), "__unimplemented_builtin__", &[], Value::Null, true).is_err());
        }
    }
}
