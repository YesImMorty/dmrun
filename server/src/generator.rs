//! /generator: generator(type, A, B, rand) and its Rand()/Turn(), plus the
//! composite generators BYOND builds from arithmetic on one (`G * 3`).
//! Particles take generators for their vars; `generator_json` describes one
//! for the client. tests/diff/generator.dme.

use crate::interp::{err, RtResult, Vm};
use crate::natives::rand_unit;
use crate::value::{ObjId, Value};

#[derive(Clone, Debug)]
pub enum Gen {
    Base { kind: &'static str, a: Value, b: Value, rand: i32 },
    Turn(Box<Gen>, f32),
    /// The generator's result combined with a value: `G * 3`, `G + vector(...)`.
    Op(Box<Gen>, &'static str, Value),
}

const KINDS: [&str; 8] = ["num", "vector", "box", "color", "circle", "sphere", "square", "cube"];
const RANDS: [&str; 4] = ["UNIFORM_RAND", "NORMAL_RAND", "LINEAR_RAND", "SQUARE_RAND"];

/// A random fraction in [0, 1] under one of BYOND's distributions.
fn fraction(rand: i32) -> f32 {
    let u = rand_unit();
    match rand {
        // A bell curve on a finite interval: the mean of three uniforms.
        1 => (u + rand_unit() + rand_unit()) / 3.0,
        // Probability proportional to the value (then to its square).
        2 => u.sqrt(),
        3 => u.cbrt(),
        _ => u,
    }
}

fn unit_vector_2d() -> (f32, f32) {
    let a = rand_unit() * std::f32::consts::TAU;
    (a.cos(), a.sin())
}

impl Vm {
    pub fn is_generator(&self, v: &Value) -> bool {
        v.as_ref().is_some_and(|id| self.ext.generators.contains_key(&id))
    }

    fn new_generator(&mut self, g: Gen) -> RtResult<Value> {
        let ty = self.find_type("/generator").ok_or_else(|| crate::interp::RtError { msg: "no builtin type /generator".into(), ..Default::default() })?;
        let id = self.instantiate(ty)?;
        self.gc_retain_generator(&g);
        self.ext.generators.insert(id, g);
        self.gc_queue_candidate(id);
        Ok(Value::Ref(id))
    }

    /// generator(type, A, B, rand)
    pub fn native_generator(&mut self, a: &[Value]) -> RtResult<Value> {
        let name = self.flat(a.first().unwrap_or(&Value::Null)).to_string();
        let Some(kind) = KINDS.iter().find(|k| **k == name) else { return err(format!("unknown generator type {name}")) };
        let rand = a.get(3).and_then(Value::as_num).unwrap_or(0.0) as i32;
        let a_val = a.get(1).cloned().unwrap_or(Value::Null);
        let b_val = a.get(2).cloned().unwrap_or(Value::Null);
        self.new_generator(Gen::Base { kind, a: a_val, b: b_val, rand: rand.clamp(0, 3) })
    }

    /// Methods of /generator; None when `name` is not one.
    pub fn generator_method(&mut self, id: ObjId, name: &str, args: &[Value]) -> RtResult<Option<Value>> {
        let Some(g) = self.ext.generators.get(&id).cloned() else { return Ok(None) };
        Ok(Some(match name {
            "Rand" => self.gen_rand(&g)?,
            "Turn" => {
                let angle = args.first().and_then(Value::as_num).unwrap_or(0.0);
                self.new_generator(Gen::Turn(Box::new(g), angle))?
            }
            _ => return Ok(None),
        }))
    }

    /// `G op x` where G is a generator: a composite generator.
    pub fn generator_binop(&mut self, op: dm::ast::BinaryOp, l: &Value, r: &Value) -> Option<RtResult<Value>> {
        use dm::ast::BinaryOp::*;
        let g = self.ext.generators.get(&l.as_ref()?)?.clone();
        let sym = match op {
            Add => "+",
            Sub => "-",
            Mul => "*",
            Div => "/",
            _ => return None,
        };
        Some(self.new_generator(Gen::Op(Box::new(g), sym, r.clone())))
    }

    /// `-G`: BYOND negates a generator like multiplying it by -1.
    pub fn generator_neg(&mut self, g: &Value) -> Option<RtResult<Value>> {
        let g = self.ext.generators.get(&g.as_ref()?)?.clone();
        Some(self.new_generator(Gen::Op(Box::new(g), "*", Value::Num(-1.0))))
    }

    /// Numeric matrix storage: affine matrices have six entries; color matrices
    /// have 9-12 RGB or 16-20 RGBA entries in row-major input-component order.
    fn gen_matrix_values(&self, v: &Value) -> Option<([f32; 20], usize)> {
        let mut out = [0.0; 20];
        if self.is_matrix(v) {
            out[..6].copy_from_slice(&self.mat_of(v.as_ref()?));
            return Some((out, 6));
        }
        let Value::List(list) = v else { return None };
        let list = list.borrow();
        if list.items.len() > out.len() { return None }
        for (slot, value) in out.iter_mut().zip(&list.items) {
            *slot = value.as_num().unwrap_or(0.0);
        }
        Some((out, list.items.len()))
    }

    /// Expand a 2D /matrix or 9-12 / 16-20 element color matrix into BYOND's
    /// canonical 20-element 5x4 affine RGBA color matrix.
    fn expand_gen_color_matrix(&self, v: &Value) -> Option<[f32; 20]> {
        let (m, len) = self.gen_matrix_values(v)?;
        match len {
            6 => Some([
                m[0], m[3], 0.0, 0.0,
                m[1], m[4], 0.0, 0.0,
                0.0, 0.0, 0.0, 0.0,
                0.0, 0.0, 0.0, 0.0,
                m[2], m[5], 0.0, 0.0,
            ]),
            9..=12 => Some([
                m[0], m[1], m[2], 0.0,
                m[3], m[4], m[5], 0.0,
                m[6], m[7], m[8], 0.0,
                0.0, 0.0, 0.0, 1.0,
                m[9], m[10], m[11], 0.0,
            ]),
            16..=20 => Some(m),
            _ => None,
        }
    }

    /// A generated vector transformed by an affine or RGB-only color matrix.
    /// Vector components occupy red/green/blue inputs; 2D /matrix zeroes z, and
    /// 16-20 element matrices must keep the alpha row and column at identity.
    fn gen_vector_matrix(&mut self, vector: &Value, matrix: &Value) -> Option<RtResult<Value>> {
        if !self.is_vector(vector) { return None }
        let (m, ml) = self.gen_matrix_values(matrix)?;
        let (v, _) = self.vector_parts(vector.as_ref()?);
        let out = match ml {
            6 => [m[0] * v[0] + m[1] * v[1] + m[2], m[3] * v[0] + m[4] * v[1] + m[5], 0.0],
            9..=12 => [
                m[0] * v[0] + m[3] * v[1] + m[6] * v[2] + m[9],
                m[1] * v[0] + m[4] * v[1] + m[7] * v[2] + m[10],
                m[2] * v[0] + m[5] * v[1] + m[8] * v[2] + m[11],
            ],
            16..=20 => {
                if m[3] != 0.0 || m[7] != 0.0 || m[11] != 0.0
                    || m[12] != 0.0 || m[13] != 0.0 || m[14] != 0.0
                    || m[15] != 1.0 || m[19] != 0.0
                {
                    return None;
                }
                [
                    m[0] * v[0] + m[4] * v[1] + m[8] * v[2] + m[16],
                    m[1] * v[0] + m[5] * v[1] + m[9] * v[2] + m[17],
                    m[2] * v[0] + m[6] * v[1] + m[10] * v[2] + m[18],
                ]
            }
            _ => return None,
        };
        Some(self.new_vector(out, 3))
    }

    /// Generated color matrices expand to 20 entries: `+`/`-` and scalar `*`/`/`
    /// operate componentwise, while multiplying two matrices composes them as
    /// 5x4 affine RGBA matrices (row-vector convention).
    fn gen_matrix_binop(&mut self, sym: &str, left: &Value, right: &Value) -> Option<RtResult<Value>> {
        let Value::List(list) = left else { return None };
        if let Some(a) = self.expand_gen_color_matrix(left) {
            if let Some(n) = right.as_num() {
                if sym == "/" && n == 0.0 {
                    return Some(err("Division by zero"));
                }
                let result = a.into_iter().map(|x| Value::Num(match sym {
                    "+" => x + n,
                    "-" => x - n,
                    "*" => x * n,
                    _ => x / n,
                })).collect();
                return Some(Ok(Value::list(result)));
            }
            if let Some(b) = self.expand_gen_color_matrix(right) {
                let mut out = [0.0f32; 20];
                match sym {
                    "+" => for i in 0..20 { out[i] = a[i] + b[i]; },
                    "-" => for i in 0..20 { out[i] = a[i] - b[i]; },
                    "*" => {
                        for r in 0..4 {
                            for c in 0..4 {
                                out[r * 4 + c] = a[r * 4] * b[c]
                                    + a[r * 4 + 1] * b[4 + c]
                                    + a[r * 4 + 2] * b[8 + c]
                                    + a[r * 4 + 3] * b[12 + c];
                            }
                        }
                        for c in 0..4 {
                            out[16 + c] = a[16] * b[c]
                                + a[17] * b[4 + c]
                                + a[18] * b[8 + c]
                                + a[19] * b[12 + c]
                                + b[16 + c];
                        }
                    }
                    _ => return Some(Ok(Value::Null)),
                }
                return Some(Ok(Value::list(out.into_iter().map(Value::Num).collect())));
            }
        }
        let a: Vec<f32> = list.borrow().items.iter().map(|v| v.as_num().unwrap_or(0.0)).collect();
        let (b, scalar) = if let Some(n) = right.as_num() {
            (vec![n], true)
        } else {
            let (values, len) = self.gen_matrix_values(right)?;
            (values[..len].to_vec(), false)
        };
        let n = if scalar { a.len() } else { a.len().max(b.len()) };
        let mut result = Vec::with_capacity(n);
        for i in 0..n {
            let (x, y) = (a.get(i).copied().unwrap_or(0.0), if scalar { b[0] } else { b.get(i).copied().unwrap_or(0.0) });
            result.push(Value::Num(match sym {
                "+" => x + y,
                "-" => x - y,
                "*" => x * y,
                _ if y != 0.0 => x / y,
                _ => return Some(err("Division by zero")),
            }));
        }
        Some(Ok(Value::list(result)))
    }

    fn gen_rand(&mut self, g: &Gen) -> RtResult<Value> {
        match g {
            Gen::Base { kind, a, b, rand } => self.base_rand(kind, a, b, *rand),
            Gen::Turn(inner, angle) => {
                let v = self.gen_rand(inner)?;
                let Some(id) = v.as_ref().filter(|_| self.is_vector(&v)) else { return Ok(v) };
                let (c, _) = self.vector_parts(id);
                // Counterclockwise, as BYOND turns a generator's vectors.
                let (s, co) = angle.to_radians().sin_cos();
                self.new_vector([c[0] * co - c[1] * s, c[0] * s + c[1] * co, c[2]], 3)
            }
            Gen::Op(inner, sym, operand) => {
                let v = self.gen_rand(inner)?;
                // The right side may be a generator too, not just a value.
                let operand = self.gen_value(operand)?;
                if *sym == "*" {
                    if let Some(result) = self.gen_vector_matrix(&v, &operand) { return result }
                }
                if let Some(result) = self.gen_matrix_binop(sym, &v, &operand) { return result }
                let op = match *sym {
                    "+" => dm::ast::BinaryOp::Add,
                    "-" => dm::ast::BinaryOp::Sub,
                    "*" => dm::ast::BinaryOp::Mul,
                    _ => dm::ast::BinaryOp::Div,
                };
                self.binop(op, v, operand)
            }
        }
    }

    /// A value's components as a vector (numbers fill every component).
    fn gen_vec(&self, v: &Value) -> ([f32; 3], usize) {
        match v {
            Value::Num(n) => ([*n; 3], 0),
            Value::List(l) => {
                let l = l.borrow();
                let n = |i: usize| l.items.get(i).and_then(Value::as_num).unwrap_or(0.0);
                ([n(0), n(1), n(2)], l.items.len().clamp(2, 3))
            }
            v if self.is_vector(v) => self.vector_parts(v.as_ref().unwrap()),
            _ => ([0.0; 3], 0),
        }
    }

    /// A generator argument's value: another generator is sampled first.
    fn gen_value(&mut self, v: &Value) -> RtResult<Value> {
        let Some(g) = v.as_ref().and_then(|id| self.ext.generators.get(&id)).cloned() else { return Ok(v.clone()) };
        self.gen_rand(&g)
    }

    fn base_rand(&mut self, kind: &str, a0: &Value, b0: &Value, rand: i32) -> RtResult<Value> {
        let (a, b) = (self.gen_value(a0)?, self.gen_value(b0)?);
        let (a, b) = (&a, &b);
        let t = fraction(rand);
        let lerp = |x: f32, y: f32, t: f32| x + (y - x) * t;
        match kind {
            "num" => {
                let (x, y) = (a.as_num().unwrap_or(0.0), b.as_num().unwrap_or(0.0));
                Ok(Value::Num(lerp(x, y, t)))
            }
            "vector" | "box" => {
                let ((va, la), (vb, lb)) = (self.gen_vec(a), self.gen_vec(b));
                let len = la.max(lb).max(2);
                let mut out = [0.0; 3];
                for (i, o) in out.iter_mut().enumerate().take(len) {
                    // A line between A and B, or each component on its own in a box.
                    let f = if kind == "box" { fraction(rand) } else { t };
                    *o = lerp(va[i], vb[i], f);
                }
                self.new_vector(out, len)
            }
            "circle" | "sphere" | "square" | "cube" => {
                let (r0, r1) = (a.as_num().unwrap_or(0.0), b.as_num().unwrap_or(0.0));
                let r = lerp(r0, r1, t);
                let v = match kind {
                    "circle" => {
                        let (x, y) = unit_vector_2d();
                        ([x * r, y * r, 0.0], 2)
                    }
                    "sphere" => {
                        let z = rand_unit() * 2.0 - 1.0;
                        let (x, y) = unit_vector_2d();
                        let s = (1.0 - z * z).sqrt();
                        ([x * s * r, y * s * r, z * r], 3)
                    }
                    // A point on the outline of a square or cube of half-size r.
                    _ => {
                        let dims = if kind == "square" { 2 } else { 3 };
                        let mut p = [0.0; 3];
                        for c in p.iter_mut().take(dims) {
                            *c = (rand_unit() * 2.0 - 1.0) * r;
                        }
                        let face = (rand_unit() * dims as f32) as usize % dims;
                        p[face] = if rand_unit() < 0.5 { -r } else { r };
                        (p, dims)
                    }
                };
                self.new_vector(v.0, v.1)
            }
            // Colors are interpolated as a whole; matrices expand to 20 entries.
            _ => match (self.expand_gen_color_matrix(a), self.expand_gen_color_matrix(b)) {
                (Some(x), Some(y)) => {
                    let items = (0..20).map(|i| Value::Num(lerp(x[i], y[i], t))).collect();
                    Ok(Value::list(items))
                }
                _ => match (a, b) {
                    (Value::List(x), Value::List(y)) => {
                        let (x, y) = (x.borrow(), y.borrow());
                        let items = x.items.iter().zip(y.items.iter())
                            .map(|(p, q)| Value::Num(lerp(p.as_num().unwrap_or(0.0), q.as_num().unwrap_or(0.0), t)))
                            .collect();
                        Ok(Value::list(items))
                    }
                    _ => {
                        let (p, q) = (Self::parse_gen_color(&self.flat(a)), Self::parse_gen_color(&self.flat(b)));
                        let mix = |x: u8, y: u8| lerp(x as f32, y as f32, t).round().clamp(0.0, 255.0) as u8;
                        let c = crate::icons::RGBA::new(mix(p.r, q.r), mix(p.g, q.g), mix(p.b, q.b), mix(p.a, q.a));
                        let mut s = format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b);
                        if c.a != 255 {
                            s += &format!("{:02x}", c.a);
                        }
                        Ok(Value::str(&s))
                    }
                },
            },
        }
    }

    fn parse_gen_color(text: &str) -> crate::icons::RGBA {
        let trimmed = text.trim();
        let lower = trimmed.to_ascii_lowercase();
        let named = match lower.as_str() {
            "black" => Some(crate::icons::RGBA::new(0, 0, 0, 255)),
            "silver" => Some(crate::icons::RGBA::new(192, 192, 192, 255)),
            "gray" | "grey" => Some(crate::icons::RGBA::new(128, 128, 128, 255)),
            "white" => Some(crate::icons::RGBA::new(255, 255, 255, 255)),
            "maroon" => Some(crate::icons::RGBA::new(128, 0, 0, 255)),
            "red" => Some(crate::icons::RGBA::new(255, 0, 0, 255)),
            "purple" => Some(crate::icons::RGBA::new(128, 0, 128, 255)),
            "fuchsia" | "magenta" => Some(crate::icons::RGBA::new(255, 0, 255, 255)),
            "green" => Some(crate::icons::RGBA::new(0, 192, 0, 255)),
            "lime" => Some(crate::icons::RGBA::new(0, 255, 0, 255)),
            "olive" | "gold" => Some(crate::icons::RGBA::new(128, 128, 0, 255)),
            "yellow" => Some(crate::icons::RGBA::new(255, 255, 0, 255)),
            "navy" => Some(crate::icons::RGBA::new(0, 0, 128, 255)),
            "blue" => Some(crate::icons::RGBA::new(0, 0, 255, 255)),
            "teal" => Some(crate::icons::RGBA::new(0, 128, 128, 255)),
            "aqua" | "cyan" => Some(crate::icons::RGBA::new(0, 255, 255, 255)),
            "none" | "transparent" => Some(crate::icons::RGBA::new(0, 0, 0, 0)),
            _ => None,
        };
        named.or_else(|| crate::icons::parse_color(trimmed)).unwrap_or(crate::icons::RGBA::new(0, 0, 0, 255))
    }

    fn gen_arg_text(&self, v: &Value) -> String {
        match v {
            Value::Text(_) => format!("\"{}\"", self.flat(v)),
            Value::List(_) => self.list_text(v),
            v if self.is_vector(v) => {
                let (c, _) = self.vector_parts(v.as_ref().unwrap());
                format!("list({},{},{})", crate::text::fmt_num(c[0]), crate::text::fmt_num(c[1]), crate::text::fmt_num(c[2]))
            }
            v => self.flat(v).to_string(),
        }
    }

    fn list_text(&self, v: &Value) -> String {
        let Value::List(l) = v else { return String::new() };
        let items: Vec<String> = l.borrow().items.iter().map(|x| self.gen_arg_text(x)).collect();
        format!("list({})", items.join(","))
    }

    fn gen_text(&self, g: &Gen) -> String {
        match g {
            Gen::Base { kind, a, b, rand } => {
                format!("generator(\"{kind}\", {}, {}, {})", self.gen_arg_text(a), self.gen_arg_text(b), RANDS[*rand as usize])
            }
            Gen::Turn(inner, angle) => format!("turn({}, {})", self.gen_text(inner), crate::text::fmt_num(*angle)),
            Gen::Op(inner, sym, v) => format!("{} {sym} {}", self.gen_text(inner), self.gen_arg_text(v)),
        }
    }

    /// How a generator prints: `generator("num", 0, 1, UNIFORM_RAND)`.
    pub fn generator_text(&self, id: ObjId) -> Option<String> {
        self.ext.generators.get(&id).map(|g| self.gen_text(g))
    }

    fn gen_arg_json(&self, v: &Value) -> serde_json::Value {
        if let Some(g) = v.as_ref().and_then(|id| self.ext.generators.get(&id)) {
            return self.gen_json(g);
        }
        if self.is_vector(v) {
            let (c, len) = self.vector_parts(v.as_ref().unwrap());
            return serde_json::json!(c[..len.clamp(2, 3)]);
        }
        if self.is_matrix(v) {
            return serde_json::json!(self.mat_of(v.as_ref().unwrap()));
        }
        self.json_encode(v)
    }

    fn gen_json(&self, g: &Gen) -> serde_json::Value {
        match g {
            Gen::Base { kind, a, b, rand } => serde_json::json!({ "gen": kind, "a": self.gen_arg_json(a), "b": self.gen_arg_json(b), "rand": rand }),
            Gen::Turn(inner, angle) => serde_json::json!({ "turn": angle, "of": self.gen_json(inner) }),
            Gen::Op(inner, sym, v) => serde_json::json!({ "op": sym, "x": self.gen_arg_json(v), "of": self.gen_json(inner) }),
        }
    }

    /// A generator for the client (particle vars): {g, a, b, rand},
    /// {turn, of} or {op, x, of}. Vectors are arrays.
    pub fn generator_json(&self, id: ObjId) -> Option<serde_json::Value> {
        self.ext.generators.get(&id).map(|g| self.gen_json(g))
    }
}
