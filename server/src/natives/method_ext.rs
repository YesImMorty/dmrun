use crate::interp::*;
use crate::value::*;
use super::util::arg;

fn normalize_config_set(raw: &str) -> &str {
    match raw.split_once('/') {
        Some((ns, rest)) if matches!(ns, "APP" | "HOME" | "USER" | "SYSTEM") => rest,
        _ => raw,
    }
}

impl Vm {
    pub(crate) fn finalize_recordings(&mut self) -> RtResult<()> {
        if let Err(e) = crate::replay::finish_for_reboot(self) {
            eprintln!("[replay] deterministic finalize failed during reboot: {e:#}");
        }
        if let Err(e) = crate::replay_visual::finish(self) {
            eprintln!("[replay] visual finalize failed during reboot: {e:#}");
        }
        Ok(())
    }

    pub(crate) fn prepare_reboot(&mut self) -> RtResult<()> {
        self.flush_extension_audit();
        self.flush_savefiles_at_exit()?;
        self.finalize_recordings()?;
        crate::begin_reboot();
        crate::standby::notify_reboot(self.clients.values().map(|c| c.out.clone()), false);
        crate::byond::hub::stop();
        Ok(())
    }

    /// Methods on built-in datums (`/regex`, `/icon`, `/world`, ...).
    pub fn native_method_ext(&mut self, src: &Value, name: &str, args: &[Value], usr: Value, is_builtin: bool) -> RtResult<Option<Value>> {
        let Some(id) = src.as_ref() else { return Ok(None) };
        let ty_path = match self.obj(id) {
            Some(o) => self.type_path(o.ty),
            None => return Ok(None),
        };
        if let Some(v) = self.regex_method(ty_path, id, name, args, usr)? {
            return Ok(Some(v));
        }
        Ok(Some(match (ty_path, name) {
            ("/world", "GetConfig") => {
                let raw_set = self.flat(&arg(args, 0)).to_string();
                let set = normalize_config_set(&raw_set);
                let has_param = args.len() >= 2 && !matches!(args.get(1), None | Some(Value::Null));
                if set == "ban" {
                    return Ok(Some(self.get_world_ban(args)?));
                }
                if has_param {
                    let param = self.flat(&arg(args, 1)).to_string();
                    if set == "env" {
                        if let Some(entry) = self.ext.world_configs.get("env").and_then(|m| m.get(&param)) {
                            entry.as_deref().map(Value::str).unwrap_or(Value::Null)
                        } else {
                            crate::settings::env_var(&param).map(|v| Value::str(&v)).unwrap_or(Value::Null)
                        }
                    } else {
                        self.ext
                            .world_configs
                            .get(set)
                            .and_then(|m| m.get(&param))
                            .and_then(|v| v.as_deref())
                            .map(Value::str)
                            .unwrap_or(Value::Null)
                    }
                } else if set == "env" {
                    Value::Null
                } else {
                    let entries = self.ext.world_configs.get(set);
                    let return_list = match set {
                        "admin" => true,
                        _ => entries.is_some_and(|m| !m.is_empty()),
                    };
                    if !return_list {
                        Value::Null
                    } else {
                        let list = Value::list(Vec::new());
                        if let Some(entries) = entries {
                            let mut pairs: Vec<(&String, &str)> = entries
                                .iter()
                                .filter_map(|(k, v)| v.as_deref().map(|s| (k, s)))
                                .collect();
                            pairs.sort_by(|a, b| a.0.cmp(b.0));
                            if let Value::List(l) = &list {
                                let mut bm = l.borrow_mut();
                                for (k, val) in pairs {
                                    let key_val = Value::str(k);
                                    bm.assoc.insert(key_val.key(), Value::str(val));
                                    bm.items.push(key_val);
                                }
                            }
                        }
                        list
                    }
                }
            }
            ("/world", "file2list") => {
                let sep = match args.get(1) {
                    Some(Value::Text(t)) => t.flat().to_string(),
                    _ => "\n".to_string(),
                };
                match self.read_input_file(&arg(args, 0)) {
                    Ok(b) => {
                        let text = String::from_utf8_lossy(&b).replace("\r\n", "\n");
                        let mut parts: Vec<&str> = text.split(sep.as_str()).collect();
                        // A trailing separator does not create an empty last entry.
                        if parts.last() == Some(&"") {
                            parts.pop();
                        }
                        Value::list(parts.into_iter().map(Value::str).collect())
                    }
                    Err(_) => Value::list(Vec::new()),
                }
            }
            ("/world", "SetConfig") => {
                if self.flat(&arg(args,0)).as_ref()=="dmrun" && self.flat(&arg(args,1)).as_ref()=="prewarm_next_round" {
                    let val = self.flat(&arg(args,2));
                    let v = val.as_ref().trim();
                    if matches!(v, "1" | "true" | "TRUE" | "yes" | "on") {
                        if !self.standby_mode {crate::standby::arm_with_reason("dm_hook");}
                        return Ok(Some(Value::Num(1.)));
                    } else if matches!(v, "0" | "false" | "FALSE" | "no" | "off" | "cancel") {
                        if !self.standby_mode {crate::standby::cancel();}
                        return Ok(Some(Value::Num(1.)));
                    }
                }
                let raw_set = self.flat(&arg(args, 0)).to_string();
                let set = normalize_config_set(&raw_set).to_string();
                if set == "ban" {
                    if self.standby_mode && !crate::standby::overlay_active() {
                        crate::standby::abort_standby("world.SetConfig:ban");
                    }
                    self.set_world_ban(args)?;
                    return Ok(Some(Value::Null));
                }
                let param = self.flat(&arg(args, 1)).to_string();
                if matches!(args.get(2), None | Some(Value::Null)) {
                    if set == "env" {
                        self.ext.world_configs.entry(set).or_default().insert(param, None);
                    } else if let Some(m) = self.ext.world_configs.get_mut(&set) {
                        m.remove(&param);
                    }
                } else {
                    let val = self.flat(&arg(args, 2)).to_string();
                    self.ext.world_configs.entry(set).or_default().insert(param, Some(val));
                }
                Value::Null
            }
            ("/world", "Import") => self.world_import(),
            ("/world", "Export") => self.world_export(args)?,
            ("/world", "Topic") if self.flat(&arg(args, 0)).as_ref() == "ping" => Value::Num(self.clients.len() as f32 + 1.0),
            ("/world", "Profile") => self.world_profile(args),
            ("/world", "OpenPort") => {
                let port = self.ext.world_port;
                match arg(args, 0) {
                    Value::Null | Value::Num(0.0) => Value::Num(f32::from(port)),
                    Value::Num(n) if n == f32::from(port) => Value::Num(n),
                    Value::Text(text) if text.as_str() == "any" || text.as_str().parse::<u16>().ok() == Some(port) => {
                        Value::Num(f32::from(port))
                    }
                    _ => Value::Num(0.0),
                }
            }
            ("/world", "Reboot") => {
                if self.defer_savefile_exit(true) { return Ok(Some(Value::Null)); }
                if self.standby_mode {
                    crate::standby::abort_standby("world.Reboot");
                }
                self.flush_extension_audit();
                self.flush_savefiles_at_exit()?;
                crate::standby::request_reboot()
            }
            ("/world", "Error") => {
                let exception = arg(args, 0);
                if exception.as_ref().and_then(|id| self.obj(id)).is_some_and(|o| self.has_type_flag(o.ty, tflags::EXCEPTION)) {
                    self.report_exception(&exception)?;
                }
                Value::Null
            }
            ("/world", "IsBanned") => self.check_world_ban(args)?,
            ("/world", "IsSubscribed") => Value::bool(false),
            (p, "New") if p == "/mutable_appearance" || self.is_subtype_path(id, "/mutable_appearance") => {
                // new /mutable_appearance(thing): copy its appearance; never set loc or retain unretained args.
                if let Some(from) = args.first().and_then(|v| v.as_ref()) {
                    if self.obj(from).is_some_and(|o| Some(o.ty) != self.ty_icon) {
                        if let Some(snap) = self.to_appearance(&Value::Ref(from))?.as_ref() {
                            self.copy_appearance_vars(snap, id, &[])?;
                        }
                    } else if let Some(first) = args.first() {
                        let icon = self.icon_var_value(first.clone());
                        self.gc_assign_own_sym(id, sym::ICON, icon);
                    }
                } else if let Some(first @ (Value::Resource(_) | Value::Icon(_))) = args.first() {
                    let icon = self.icon_var_value(first.clone());
                    self.gc_assign_own_sym(id, sym::ICON, icon);
                }
                Value::Null
            }
            (p, "New") if p == "/image" || self.is_subtype_path(id, "/image") => {
                let forwarded: Vec<(Option<String>, Value)> = args.iter().cloned().map(|v| (None, v)).collect();
                self.init_image_args(id, forwarded)?;
                Value::Null
            }
            _ => {
                if let Some(v) = self.matrix_method(ty_path, src, id, name, args)? {
                    return Ok(Some(v));
                }
                match (ty_path, name) {
                ("/icon", "Write" | "Read") => return Ok(None),
                ("/icon", _) => self.icon_method(id, name, args)?,
                (_, m) if self.is_subtype_path(id, "/database") => {
                    let is_query = self.is_subtype_path(id, "/database/query");
                    match self.database_method(id, is_query, m, args)? {
                        Some(v) => v,
                        None => return Ok(None),
                    }
                }
                ("/savefile", "New") => {
                    self.savefile_open(id, args)?;
                    Value::Null
                }
                ("/savefile", "Flush") => {
                    self.flush_extension_audit();
                    self.flush_savefiles(true)?;
                    Value::Null
                }
                // One server: locks always succeed.
                ("/savefile", "Lock") | ("/savefile", "Unlock") => Value::Num(1.0),
                ("/savefile", "ExportText") => self.savefile_export(id, args)?,
                ("/savefile", "ImportText") => self.savefile_import(id, args)?,
                ("/generator", m @ ("Rand" | "Turn")) => match self.generator_method(id, m, args)? {
                    Some(v) => v,
                    None => Value::Null,
                },
                    _ => {
                        if let Some(v) = self.vector_method(ty_path, src, id, name, args)? {
                            return Ok(Some(v));
                        }
                        match (ty_path, name) {
                    // new /exception(name, file, line): EXCEPTION() passes __FILE__ and __LINE__.
                    ("/exception", "New") => {
                        for (k, v) in ["name", "file", "line"].iter().zip(args.iter()) {
                            self.set_var(src, k, v.clone())?;
                        }
                        Value::Null
                    }
                            _ => {
                                if let Some(v) = self.sound_method(ty_path, id, name, args)? {
                                    return Ok(Some(v));
                                }
                                match (ty_path, name) {
                        ("/matrix", _) | ("/sound", _) if is_builtin => {
                            // Image operations need the appearance/icon pipeline.
                            self.warn_once(&format!("stub:{ty_path}.{name}"), &format!("{ty_path}.{name}() is a placeholder"));
                            if ty_path == "/matrix" {
                                src.clone()
                            } else {
                                Value::Null
                            }
                        }
                        _ => return Ok(None),
                                }
                            }
                        }
                    }
                }
            }
        }))
    }
}
