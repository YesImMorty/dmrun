use super::matrix::mat_inverse;
use dm::ast::{AssignOp, BinaryOp};
use crate::interp::*;
use crate::value::*;

fn parse_vector_string(text: &str) -> RtResult<([f32; 3], usize)> {
    let mut parts = [0.0; 3];
    let mut count = 0;
    // A final separator is accepted. An empty interior field is not a number.
    let whitespace = [' ', '\t', '\n', '\r', '\x0b', '\x0c'];
    for field in text.trim_matches(whitespace).split_terminator([',', 'x', 'X']) {
        let field = field.trim_matches(whitespace);
        let number = field.parse::<f32>().ok().or_else(|| {
            // DreamMaker also accepts the C nan(payload) syntax.
            let (name, payload) = field.strip_suffix(')')?.split_once('(')?;
            let unsigned = name.strip_prefix(['-', '+']).unwrap_or(name);
            if !unsigned.eq_ignore_ascii_case("nan")
                || !payload.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                return None;
            }
            Some(if name.starts_with('-') { -f32::NAN } else { f32::NAN })
        });
        let Some(n) = number else { return err("bad vector string") };
        if let Some(part) = parts.get_mut(count) { *part = n; }
        count += 1;
    }
    if !(2..=3).contains(&count) { return err("bad vector size"); }
    Ok((parts, count))
}

impl Vm {
    pub fn is_vector(&self, value: &Value) -> bool {
        self.obj_has_type_flag(value, tflags::VECTOR)
    }

    pub fn vector_parts(&self, id: ObjId) -> ([f32; 3], usize) {
        let vars = &self.obj(id).unwrap().vars;
        let get = |key| vars.get_sym(key).and_then(Value::as_num).unwrap_or(0.0);
        ([get(sym::X), get(sym::Y), get(sym::Z)], get(sym::LEN) as usize)
    }

    pub fn set_vector(&mut self, id: ObjId, values: [f32; 3], len: usize) {
        let vars = &mut self.obj_mut(id).unwrap().vars;
        for (key, value) in [sym::X, sym::Y, sym::Z].into_iter().zip(values) {
            vars.insert_sym(key, Value::Num(value));
        }
        vars.insert_sym(sym::LEN, Value::Num(len as f32));
    }

    pub fn new_vector(&mut self, values: [f32; 3], len: usize) -> RtResult<Value> {
        let ty = self.find_type("/vector").ok_or_else(|| RtError { msg: "no builtin type /vector".into(), ..Default::default() })?;
        let id = self.instantiate(ty)?;
        self.set_vector(id, values, len);
        self.gc_queue_candidate(id);
        Ok(Value::Ref(id))
    }

    // Matrix compound operators and invalid scalar operands have their own
    // runtime behavior. Ordinary vector compounds use the shared binop and
    // copy its components into the existing vector (including its aliases).
    pub(crate) fn vector_compound(&mut self, op: AssignOp, left: &Value, right: &Value) -> Option<RtResult<Value>> {
        let rhs_vector = self.is_vector(right);
        let matrix_scale = rhs_vector && self.is_matrix(left);
        match op {
            AssignOp::MulAssign if matrix_scale => {
                let id = left.as_ref().unwrap();
                let (v, _) = self.vector_parts(right.as_ref().unwrap());
                Some(self.scale_matrix_by_vector(id, v, BinaryOp::Mul).map(|m| {
                    self.set_mat(id, m);
                    left.clone()
                }))
            }
            AssignOp::DivAssign if rhs_vector && (matrix_scale || left.as_num().is_some()) => {
                let lhs = if matches!(left, Value::Null) { &Value::Num(0.0) } else { left };
                Some(self.vector_op_error("Undefined operation", "/=", lhs, right))
            }
            AssignOp::AddAssign | AssignOp::SubAssign
                if (self.is_vector(left) && right.as_num().is_some())
                    || (rhs_vector && left.as_num().is_some() && !(op == AssignOp::AddAssign && matches!(left, Value::Null))) =>
            {
                let symbol = if op == AssignOp::AddAssign { "+=" } else { "-=" };
                Some(self.vector_op_error("type mismatch", symbol, left, right))
            }
            _ => None,
        }
    }

    fn vector_op_error(&self, reason: &str, op: &str, left: &Value, right: &Value) -> RtResult<Value> {
        err(format!("{reason}: {} {op} {}", self.vector_operand(left), self.vector_operand(right)))
    }

    pub fn vector_binop(&mut self, op: BinaryOp, left: &Value, right: &Value) -> Option<RtResult<Value>> {
        use dm::ast::BinaryOp::*;
        let a = left.as_ref().filter(|_| self.is_vector(left)).map(|id| self.vector_parts(id));
        let b = right.as_ref().filter(|_| self.is_vector(right)).map(|id| self.vector_parts(id));
        if a.is_none() && b.is_none() { return None; }
        if matches!(op, Mul | Div) {
            if let Some(([x, y, z], len)) = a.filter(|_| self.is_matrix(right)) {
                let mut m = self.mat_of(right.as_ref().unwrap());
                if op == Div { m = mat_inverse(m); }
                let v = [m[0] * x + m[1] * y + m[2], m[3] * x + m[4] * y + m[5], z];
                return Some(self.new_vector(v, len));
            }
            if let Some((v, _)) = b.filter(|_| self.is_matrix(left)) {
                let result = self.scale_matrix_by_vector(left.as_ref().unwrap(), v, op);
                return Some(result.and_then(|m| self.new_matrix(m)));
            }
        }
        let (av, bv, len) = match (a, b) {
            (Some((a, al)), Some((b, bl))) => (a, b, al.max(bl)),
            (Some((a, al)), None) if matches!(op, Mul | Div) => (a, [right.as_num()?; 3], al),
            (None, Some(_)) if op == Mul && left.as_num().is_some() => return Some(Ok(Value::Num(0.0))),
            (None, Some(_)) if matches!(left, Value::Null) && op == Div => return Some(Ok(Value::Num(0.0))),
            (None, Some(_)) if matches!(left, Value::Null) && op == Add => return Some(Ok(right.clone())),
            _ if op == Add || op == Sub => {
                let lhs = if op == Sub && matches!(left, Value::Null) { &Value::Num(0.0) } else { left };
                return Some(self.vector_op_error("type mismatch", if op == Add { "+" } else { "-" }, lhs, right));
            }
            _ if op == Div && b.is_some() && left.as_num().is_some() => {
                return Some(self.vector_op_error("Undefined operation", "/", left, right));
            }
            _ => return Some(err("bad vector operation")),
        };
        let mut result = [0.0; 3];
        for i in 0..len {
            result[i] = match op {
                Add => av[i] + bv[i], Sub => av[i] - bv[i], Mul => av[i] * bv[i],
                Div if bv[i] != 0.0 => av[i] / bv[i],
                Div => return Some(err(if b.is_some() { "division by zero" } else { "Division by zero" })),
                _ => return Some(err("bad vector operation")),
            };
        }
        Some(self.new_vector(result, len))
    }


    pub(crate) fn native_vector(&mut self, args: Vec<(Option<String>, Value)>) -> RtResult<Value> {
        let mut parts = [0.0; 3];
        let len = if let [(None, value)] = args.as_slice() {
            match value {
                Value::Text(text) => {
                    let (values, len) = parse_vector_string(&text.flat())?;
                    return self.new_vector(values, len);
                }
                Value::List(list) => {
                    let count = self.list_len(list);
                    if !(2..=3).contains(&count) { return err("bad vector size"); }
                    for (i, part) in parts[..count].iter_mut().enumerate() {
                        let value = self.list_get(list, &Value::Num((i + 1) as f32))?;
                        *part = self.vector_component(i, &value)?;
                    }
                    count
                }
                Value::Ref(id) if self.is_vector(value) => {
                    let (copy, len) = self.vector_parts(*id);
                    return self.new_vector(copy, len);
                }
                Value::Ref(id) if self.is_pixloc(value) => {
                    let (x, y, z) = self.pixloc_parts(*id);
                    return self.new_vector([x, y, z as f32], 3);
                }
                _ => return err("bad vector size"),
            }
        } else {
            for (pos, (name, value)) in args.iter().enumerate() {
                let i = match name.as_deref() {
                    Some("x") => 0, Some("y") => 1, Some("z") => 2,
                    _ => pos,
                };
                if i < 3 { parts[i] = self.vector_component(i, value)?; }
            }
            args.len()
        };
        if !(2..=3).contains(&len) { return err("bad vector size"); }
        self.new_vector(parts, len)
    }

    fn vector_component(&self, i: usize, value: &Value) -> RtResult<f32> {
        if let Some(n) = value.as_num() { return Ok(n); }
        err(format!("argument {} in vector() is non-numeric: {}", i + 1, self.vector_operand(value)))
    }

    fn vector_operand(&self, value: &Value) -> String {
        let shown = self.flat(value);
        match value {
            Value::Null => "null".to_owned(),
            Value::Text(_) => format!("\"{shown}\""),
            Value::Resource(_) => format!("'{shown}'"),
            Value::Ref(id) if !self.is_vector(value) && !self.is_pixloc(value) => {
                self.obj(*id).map_or_else(|| "null".to_owned(), |o| format!("{shown} ({})", self.type_path(o.ty)))
            }
            Value::Path(_) | Value::List(_) => format!("{shown} ({shown})"),
            _ => shown.to_string(),
        }
    }

    pub(crate) fn vector_method(&mut self, ty_path: &str, src: &Value, id: ObjId, name: &str, args: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match (ty_path, name) {
            ("/vector", m @ ("Cross" | "Dot" | "Interpolate" | "Normalize" | "Turn")) => {
                let (av, al) = self.vector_parts(id);
                let other = args.first().and_then(|v| v.as_ref()).filter(|_| self.is_vector(&args[0])).map(|b| self.vector_parts(b));
                match m {
                    "Dot" => match other {
                        Some((bv, _)) => Value::Num(av[0] * bv[0] + av[1] * bv[1] + av[2] * bv[2]),
                        None => return err("Dot() needs a vector"),
                    },
                    "Cross" => match other {
                        Some((b, _)) => self.new_vector([av[1] * b[2] - av[2] * b[1], av[2] * b[0] - av[0] * b[2], av[0] * b[1] - av[1] * b[0]], 3)?,
                        None => return err("Cross() needs a vector"),
                    },
                    "Interpolate" => match other {
                        Some((bv, bl)) => {
                            let t = args.get(1).and_then(|v| v.as_num()).unwrap_or(0.0);
                            let v = if t == 1.0 { bv } else { [0, 1, 2].map(|i| av[i] + (bv[i] - av[i]) * t) };
                            self.new_vector(v, al.max(bl))?
                        }
                        None => return err("Interpolate() needs a vector"),
                    },
                    "Normalize" => {
                        let size = (av[0] * av[0] + av[1] * av[1] + av[2] * av[2]).sqrt();
                        if size > 0.0 {
                            self.set_vector(id, av.map(|c| c / size), al);
                        }
                        src.clone()
                    }
                    _ => {
                        // Turn(angle) and Turn(B) (around B by |B| degrees): BYOND
                        // turns the other way from the documented right-hand rule
                        // (tests/diff/vector_procs.dme).
                        let v = match other {
                            Some((b, _)) => {
                                let len = (b[0] * b[0] + b[1] * b[1] + b[2] * b[2]).sqrt();
                                if len == 0.0 {
                                    av
                                } else {
                                    let k = b.map(|c| c / len);
                                    let (s, c) = super::math::deg_sin_cos(-len);
                                    let dot = k[0] * av[0] + k[1] * av[1] + k[2] * av[2];
                                    let cross = [k[1] * av[2] - k[2] * av[1], k[2] * av[0] - k[0] * av[2], k[0] * av[1] - k[1] * av[0]];
                                    [0, 1, 2].map(|i| av[i] * c + cross[i] * s + k[i] * dot * (1.0 - c))
                                }
                            }
                            None => {
                                let (s, c) = super::math::deg_sin_cos(-args.first().and_then(|v| v.as_num()).unwrap_or(0.0));
                                [av[0] * c + av[1] * s, -av[0] * s + av[1] * c, av[2]]
                            }
                        };
                        self.set_vector(id, v, al);
                        src.clone()
                    }
                }
            }
            _ => return Ok(None),
        }))
    }

}
