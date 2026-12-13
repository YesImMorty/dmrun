use crate::interp::*;
use crate::value::*;

pub(crate) fn arg(a: &[Value], i: usize) -> Value {
    a.get(i).cloned().unwrap_or(Value::Null)
}

pub(crate) fn num(a: &[Value], i: usize, default: f32) -> f32 {
    a.get(i).and_then(|v| v.as_num()).unwrap_or(default)
}

/// Maps positional + named DM call arguments into a fixed positional parameter
/// slice, matching BYOND's rule that named args follow positional args and
/// unknown names are ignored.
pub(crate) fn order_named_args(params: &[&str], args: Vec<(Option<String>, Value)>) -> Vec<Value> {
    let mut ordered = vec![Value::Null; params.len()];
    let mut pos = 0usize;
    let mut seen_named = false;
    for (name, value) in args {
        match name {
            Some(key) => {
                seen_named = true;
                if let Some(slot) = params.iter().position(|param| *param == key) {
                    ordered[slot] = value;
                }
            }
            None if !seen_named => {
                if let Some(slot) = ordered.get_mut(pos) {
                    *slot = value;
                }
                pos += 1;
            }
            None => {}
        }
    }
    ordered
}

impl Vm {
    pub(crate) fn is_subtype_path(&self, id: ObjId, path: &str) -> bool {
        match (self.obj(id), self.find_type(path)) {
            (Some(o), Some(t)) => self.is_subtype(o.ty, t),
            _ => false,
        }
    }

    pub fn new_builtin(&mut self, path: &str, vars: &[(&str, Value)]) -> RtResult<Value> {
        let Some(ty) = self.find_type(path) else { return err(format!("no builtin type {path}")) };
        let id = self.instantiate(ty)?;
        for (k, v) in vars {
            let sym = self.intern(k);
            self.gc_retain(v);
            let old = self.obj_mut(id).unwrap().vars.insert_sym(sym, v.clone());
            if let Some(old) = old {
                self.gc_release(&old);
            }
        }
        self.gc_queue_candidate(id);
        Ok(Value::Ref(id))
    }

    /// An `/exception` datum for `catch(var/exception/e)` and world/Error().
    pub fn make_exception(&mut self, e: &RtError) -> Value {
        if let Some(v) = &e.thrown {
            return v.clone();
        }
        // File and line only when the code defines DEBUG, as in BYOND.
        let loc = e.loc.filter(|_| crate::debug_info());
        // BYOND names included files by their path from the .dme's directory,
        // and the .dme itself by its absolute path.
        let abs = |vm: &Vm, l: dm::Location| {
            let path = vm.ctx.file_path(l.file).to_path_buf();
            if path.extension().is_some_and(|e| e == "dme") {
                std::env::current_dir().unwrap_or_default().join(&path).display().to_string()
            } else {
                path.display().to_string()
            }
        };
        let (file, line) = match loc {
            Some(l) => (Value::str(&abs(self, l)), Value::Num(l.line as f32)),
            None => (Value::Null, Value::Null),
        };
        // BYOND's desc: the proc, the source line, usr and src, and the DM
        // call stack, innermost first.
        let mut desc = String::new();
        for (i, line) in e.origin.iter().enumerate() {
            desc += &if i == 0 { format!("{}\n", line.trim_start()) } else { format!("  {}\n", line.trim_start()) };
            if i == 0 {
                if let Some(l) = loc {
                    desc += &format!("  source file: {},{}\n", abs(self, l), l.line);
                }
            }
        }
        if !e.trace.is_empty() {
            desc += "  call stack:\n";
            for frame in &e.trace {
                desc += frame;
                desc += "\n";
            }
        }
        let desc = if desc.is_empty() { e.msg.clone() } else { desc };
        self.new_builtin("/exception", &[("name", Value::str(&e.msg)), ("desc", Value::str(&desc)), ("file", file), ("line", line)])
            .unwrap_or(Value::Null)
    }
}
