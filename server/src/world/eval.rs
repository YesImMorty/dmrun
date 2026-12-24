use crate::interp::*;
use crate::value::*;

impl Vm {
    /// DMRUN_EVAL_FILE: each line is a var path (`SSmapping.gravity_by_z_level`,
    /// `#123.loc.name`, `GLOB.player_list[1]`); the file is emptied after the
    /// results are printed. A debugging aid for a running server.
    pub fn eval_debug_file(&mut self) {
        static EVAL_FILE: std::sync::OnceLock<Option<std::ffi::OsString>> = std::sync::OnceLock::new();
        let Some(path) = EVAL_FILE.get_or_init(|| crate::settings::env_var_os("DMRUN_EVAL_FILE")).as_ref() else { return };
        let text = match std::fs::read(&path) {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(s) => s,
                Err(e) => e.into_bytes().into_iter().map(char::from).collect(),
            },
            Err(_) => String::new(),
        };
        if text.trim().is_empty() {
            return;
        }
        let _ = std::fs::write(&path, "");
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
            // "call PATH.proc(arg, ...)": call a proc (args: numbers, "text",
            // null, or var paths) as its own task, then print what it returned.
            if let Some(expr) = line.strip_prefix("call ") {
                let r = self.eval_call(expr.trim());
                let shown = match r {
                    Ok(v) => self.debug_value(&v, 2),
                    Err(e) => format!("error: {}", e.msg),
                };
                eprintln!("[eval] {line} = {shown}");
                continue;
            }
            let r = self.eval_var_path(line);
            let shown = match r {
                Ok(v) => self.debug_value(&v, 2),
                Err(e) => format!("error: {}", e.msg),
            };
            eprintln!("[eval] {line} = {shown}");
        }
    }

    fn eval_call(&mut self, expr: &str) -> RtResult<Value> {
        let Some((head, rest)) = expr.split_once('(') else { return crate::interp::err("expected PATH.proc(args)") };
        let args_text = rest.strip_suffix(')').unwrap_or(rest);
        let (target, proc_name) = match head.rsplit_once('.') {
            Some((t, p)) => (self.eval_var_path(t)?, p.to_string()),
            None => (Value::Null, head.to_string()),
        };
        let mut args = Vec::new();
        for a in args_text.split(',').map(str::trim).filter(|a| !a.is_empty()) {
            let v = if let Ok(n) = a.parse::<f32>() {
                Value::Num(n)
            } else if a == "null" {
                Value::Null
            } else if let Some(t) = a.strip_prefix('"').and_then(|t| t.strip_suffix('"')) {
                Value::str(t)
            } else if a.starts_with('/') {
                self.find_type(a).map(Value::Path).unwrap_or(Value::Null)
            } else {
                self.eval_var_path(a)?
            };
            args.push((None, v));
        }
        let result = std::rc::Rc::new(std::cell::RefCell::new(Value::Null));
        let out = result.clone();
        self.top_level(move |vm| {
            let r = if matches!(target, Value::Null) {
                let mut f = Frame::new(Value::Null, Value::Null);
                vm.call_global_pub(&mut f, &proc_name, args)
            } else {
                vm.call_proc(target, &proc_name, args, Value::Null)
            };
            if let Ok(v) = &r {
                *out.borrow_mut() = v.clone();
            }
            r
        });
        let v = result.borrow().clone();
        Ok(v)
    }

    fn eval_var_path(&mut self, path: &str) -> RtResult<Value> {
        // Split into segments: names, `.name`, `[index]`.
        let mut cur: Option<Value> = None;
        let mut rest = path;
        while !rest.is_empty() {
            if let Some(r) = rest.strip_prefix('[') {
                let Some(end) = r.find(']') else { return crate::interp::err("missing ]") };
                let idx = r[..end].trim();
                let i = match idx.parse::<f32>() {
                    Ok(n) => Value::Num(n),
                    Err(_) => Value::str(idx.trim_matches('"')),
                };
                let base = cur.take().unwrap_or(Value::Null);
                cur = Some(self.index_value(&base, &i)?);
                rest = &r[end + 1..];
                continue;
            }
            let r = rest.strip_prefix('.').unwrap_or(rest);
            let end = r.find(['.', '[']).unwrap_or(r.len());
            let name = &r[..end];
            rest = &r[end..];
            cur = Some(match cur.take() {
                None if name.starts_with('#') => Value::Ref(ObjId(name[1..].parse().unwrap_or(0))),
                None => self.get_var(&Value::Global, name)?,
                Some(base) => self.get_var(&base, name)?,
            });
        }
        Ok(cur.unwrap_or(Value::Null))
    }

    fn debug_value(&self, v: &Value, depth: u32) -> String {
        match v {
            Value::Ref(id) => match self.obj(*id) {
                Some(o) => {
                    let name = o.vars.get_sym(crate::interp::sym::NAME).map(|n| self.flat(n).to_string()).unwrap_or_default();
                    format!("#{} {} \"{name}\"", id.0, self.type_path(o.ty))
                }
                None => format!("#{} (deleted)", id.0),
            },
            Value::List(l) if depth > 0 => {
                let items = self.list_items_vec(l);
                let total = items.len();
                let l_borrow = l.borrow();
                let preview: Vec<String> = items
                    .iter()
                    .take(40)
                    .map(|it| match l_borrow.assoc.get(&it.key()) {
                        Some(a) => format!("{} = {}", self.debug_value(it, depth - 1), self.debug_value(a, depth - 1)),
                        None => self.debug_value(it, depth - 1),
                    })
                    .collect();
                format!("list({}{})", preview.join(", "), if total > 40 { format!(", ... {} items", total) } else { String::new() })
            }
            Value::List(l) => format!("list[{}]", self.list_len(l)),
            Value::Text(t) => format!("{:?}", t.flat()),
            other => format!("{other:?}"),
        }
    }
}
