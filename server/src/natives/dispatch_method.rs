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
    pub fn native_method(&mut self, src: &Value, name: &str, args: Vec<Value>, usr: Value) -> RtResult<Value> {
        self.native_method_pos(src, name, &args, usr)
    }

    pub fn native_method_named(&mut self, src: &Value, name: &str, args: Vec<(Option<String>, Value)>, usr: Value) -> RtResult<Value> {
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
            return Ok(self.world_profile(&ordered));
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
            return self.world_export(&ordered);
        }
        if name == "New" {
            if let Some(id) = src.as_ref() {
                let image_only = self.obj(id).is_some_and(|o| {
                    self.has_type_flag(o.ty, tflags::IMAGE) && !self.is_subtype_path(id, "/mutable_appearance")
                });
                if image_only {
                    self.init_image_args(id, args)?;
                    drop(roots);
                    return Ok(Value::Null);
                }
            }
        }
        if let Some(id) = src.as_ref().filter(|id| self.obj(*id).is_some_and(|o| Some(o.ty) == self.ty_icon)) {
            if let Some(params) = icon_method_params(name) {
                let pos = super::util::order_named_args(params, args);
                let result = self.native_method_inner(src, name, &pos, usr);
                drop(roots);
                return result;
            }
            let _ = id;
        }
        let pos: Vec<Value> = args.into_iter().map(|(_, v)| v).collect();
        let result = self.native_method_inner(src, name, &pos, usr);
        drop(roots);
        result
    }

    pub fn native_method_pos(&mut self, src: &Value, name: &str, args: &[Value], usr: Value) -> RtResult<Value> {
        let roots = crate::gc::TemporaryRoots::new(self);
        for value in [src, &usr].into_iter().chain(args.iter()) {
            if matches!(value, Value::Ref(_) | Value::Icon(_) | Value::List(_) | Value::Pointer(_)) {
                self.gc_push_root(value.clone());
            }
        }
        let result = self.native_method_inner(src, name, args, usr);
        drop(roots);
        result
    }

    fn native_method_inner(&mut self, src: &Value, name: &str, args: &[Value], usr: Value) -> RtResult<Value> {
        if name == "Del" {
            // client/Del disconnects the mob when the override calls ..().
            if let Value::Ref(id) = src {
                if self.kind(src) == Some(Kind::Client) { self.detach_client(*id); }
            }
            return Ok(Value::Null);
        }
        if let Some(v) = self.native_method_ext(src, name, &args, usr.clone())? {
            return Ok(v);
        }
        let kind = self.kind(src);
        Ok(match name {
            "New" if kind == Some(Kind::Client) => return self.client_default_new(src.as_ref().unwrap()),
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
                        if !self.call_proc(Value::Ref(o), "Uncross", vec![(None, Value::Ref(mover))], usr.clone())?.truthy() {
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
                let text = self.flat(&arg(&args, 0)).to_string();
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
            // No BYOND hub here: nobody is a member, has medals, scores or credits.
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
                        self.call_proc(Value::Ref(o), "Cross", vec![(None, Value::Ref(mover))], usr.clone())?.truthy()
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
            "Move" => return self.default_move(src.as_ref().unwrap(), args, usr),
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
                if self.lenient {
                    self.warn_once(&format!("m:{ty}.{name}"), &format!("lenient: native {ty}.{name}() missing, returned null"));
                    return Ok(Value::Null);
                }
                return err(format!("undefined proc {ty}.{name}()"));
            }
        })
    }
}
