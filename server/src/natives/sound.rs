use crate::interp::*;
use crate::value::*;

impl Vm {
    /// image(icon, loc, icon_state, layer, dir, pixel_x, pixel_y, pixel_w, pixel_z).
    /// BYOND lets loc be skipped: a text second argument is the icon_state.
    /// The icon may be another image/appearance/atom, whose look is copied.
    /// sound(file, repeat, wait, channel, volume) and new /sound(...): positional
    /// arguments in that order, or any /sound var by name.
    pub fn sound_args(&mut self, id: ObjId, args: Vec<(Option<String>, Value)>) {
        const ORDER: [&str; 5] = ["file", "repeat", "wait", "channel", "volume"];
        let mut pos = 0;
        for (name, mut value) in args {
            let key = match name {
                Some(n) => n,
                None => {
                    pos += 1;
                    match ORDER.get(pos - 1) {
                        Some(k) => (*k).to_string(),
                        None => continue,
                    }
                }
            };
            let sym = self.intern(&key);
            // A sound argument supplies its file. Other settings start at
            // their defaults unless the caller passes explicit arguments.
            if sym == sym::FILE {
                if let Value::Ref(source) = &value {
                    if let Some(sound) = self.obj(*source).filter(|o| self.type_path(o.ty) == "/sound") {
                        value = sound.vars.get_sym(sym::FILE).cloned().unwrap_or(Value::Null);
                    }
                }
            }
            self.gc_retain(&value);
            if let Some(o) = self.obj_mut(id) {
                if o.vars.contains_sym(sym) || ORDER.contains(&key.as_str()) {
                    if let Some(old) = o.vars.insert_sym(sym, value.clone()) {
                        self.gc_release(&old);
                    } else {
                        continue;
                    }
                }
            }
            self.gc_release(&value);
        }
    }

    pub(crate) fn native_sound(&mut self, args: Vec<(Option<String>, Value)>) -> RtResult<Value> {
            let Some(ty) = self.find_type("/sound") else { return err("no builtin type /sound") };
            let id = self.instantiate(ty)?;
            self.sound_args(id, args);
            self.gc_queue_candidate(id);
            return Ok(Value::Ref(id));
    }

    pub(crate) fn sound_method(&mut self, ty_path: &str, id: ObjId, name: &str, args: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match (ty_path, name) {
            ("/sound", "New") => {
                self.sound_args(id, args.iter().cloned().map(|v| (None, v)).collect());
                Value::Null
            }
            _ => return Ok(None),
        }))
    }

}
