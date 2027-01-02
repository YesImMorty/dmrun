use crate::interp::*;
use crate::value::*;
use super::util::num;
use dm::ast::{AssignOp, BinaryOp};

/// Affine 2D transform as BYOND stores it: x' = a*x + b*y + c, y' = d*x + e*y + f.
pub type Mat = [f32; 6];
pub(crate) const IDENTITY: Mat = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
const MAT_SYMS: [Sym; 6] = [sym::A, sym::B, sym::C, sym::D, sym::E, sym::F];

/// `m` applied, then `n`.
pub fn mat_mul(m: Mat, n: Mat) -> Mat {
    [
        m[0] * n[0] + m[3] * n[1],
        m[1] * n[0] + m[4] * n[1],
        m[2] * n[0] + m[5] * n[1] + n[2],
        m[0] * n[3] + m[3] * n[4],
        m[1] * n[3] + m[4] * n[4],
        m[2] * n[3] + m[5] * n[4] + n[5],
    ]
}

fn inverse(m: Mat) -> Option<Mat> {
    let [a, b, c, d, e, f] = m;
    let det = a * e - b * d;
    if det == 0.0 {
        return None;
    }
    Some([e / det, -b / det, (b * f - e * c) / det, -d / det, a / det, (d * c - a * f) / det])
}

pub(super) fn mat_inverse(m: Mat) -> Mat {
    inverse(m).unwrap_or(m)
}

pub fn mat_turn(angle: f32) -> Mat {
    let (s, c) = super::math::deg_sin_cos(angle);
    [c, s, 0.0, -s, c, 0.0]
}

fn mat_scale(x: f32, y: f32) -> Mat {
    [x, 0.0, 0.0, 0.0, y, 0.0]
}

fn mat_translate(x: f32, y: f32) -> Mat {
    [1.0, 0.0, x, 0.0, 1.0, y]
}

pub(super) fn mat_interpolate(from: Mat, to: Mat, t: f32) -> Mat {
    let mix = |a: Mat, b: Mat| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
    let rotation = |[a, b, _, d, e, _]: Mat| {
        let x = (a != 0.0 || d != 0.0).then(|| (-d).atan2(a).to_degrees());
        let y = (b != 0.0 || e != 0.0).then(|| b.atan2(e).to_degrees());
        match (x, y) {
            (Some(x), Some(y)) if x.abs() <= y.abs() => Some(x),
            (_, Some(y)) => Some(y),
            (x, None) => x,
        }
    };
    let (Some(a), Some(b)) = (rotation(from), rotation(to)) else { return mix(from, to) };
    let delta = (b - a + 180.0).rem_euclid(360.0) - 180.0;
    // A half-turn with no shorter arc is treated as a flip.
    if delta == -180.0 {
        return mix(from, to);
    }
    let linear = |mut m: Mat| {
        m[2] = 0.0;
        m[5] = 0.0;
        m
    };
    let a_unrotated = mat_mul(linear(from), mat_turn(-a));
    let b_unrotated = mat_mul(linear(to), mat_turn(-b));
    let mut result = mat_mul(mix(a_unrotated, b_unrotated), mat_turn(a + delta * t));
    result[2] = from[2] + (to[2] - from[2]) * t;
    result[5] = from[5] + (to[5] - from[5]) * t;
    result
}

impl Vm {
    fn matrix_operand(&self, v: &Value) -> RtResult<Mat> {
        match v {
            Value::Null => Ok(IDENTITY),
            v => self.as_matrix(v).map_or_else(|| err("Invalid matrix"), Ok),
        }
    }

    /// A matrix, or a plain list of six entries where anything but a number counts as 0.
    pub(crate) fn as_matrix(&self, v: &Value) -> Option<Mat> {
        match v {
            Value::List(l) => {
                let l = l.borrow();
                (l.items.len() == 6 && l.is_plain())
                    .then(|| std::array::from_fn(|i| l.items[i].as_num().unwrap_or(0.0)))
            }
            v if self.is_matrix(v) => Some(self.mat_of(v.as_ref().unwrap())),
            _ => None,
        }
    }

    pub fn is_matrix(&self, v: &Value) -> bool {
        self.obj_has_type_flag(v, tflags::MATRIX)
    }

    #[inline]
    pub fn mat_of(&self, id: ObjId) -> Mat {
        let vars = &self.obj(id).unwrap().vars;
        let g = |k: Sym, d: f32| vars.get_sym(k).map_or(d, |v| v.as_num().unwrap_or(0.0));
        [
            g(sym::A, 1.0),
            g(sym::B, 0.0),
            g(sym::C, 0.0),
            g(sym::D, 0.0),
            g(sym::E, 1.0),
            g(sym::F, 0.0),
        ]
    }

    #[inline]
    pub fn set_mat(&mut self, id: ObjId, m: Mat) {
        for (sym, v) in MAT_SYMS.into_iter().zip(m) {
            self.gc_assign_own_sym(id, sym, Value::Num(v));
        }
    }

    #[inline]
    pub fn new_matrix(&mut self, m: Mat) -> RtResult<Value> {
        let Some(ty) = self.ty_matrix else { return err("no builtin type /matrix") };
        let id = self.instantiate(ty)?;
        let vars = &mut self.obj_mut(id).unwrap().vars;
        let is_identity_defaults = vars.own.len() == 0 && {
            // Fast O(1) check via `low_slots` when a..f are low syms (always true in normal boots).
            let low = vars.defaults.low_slots();
            MAT_SYMS.into_iter().zip(IDENTITY).all(|(s, d)| {
                let val = low
                    .get(s.0 as usize)
                    .copied()
                    .filter(|&slot| slot != u16::MAX)
                    .map(|slot| vars.defaults.at(slot as usize))
                    .or_else(|| vars.defaults.get(s));
                matches!(val, Some(Value::Num(v)) if v.to_bits() == d.to_bits())
            })
        };
        if is_identity_defaults {
            // Fast path: identity matrix needs zero own-slot allocations.
            if m[0].to_bits() != IDENTITY[0].to_bits()
                || m[1].to_bits() != 0
                || m[2].to_bits() != 0
                || m[3].to_bits() != 0
                || m[4].to_bits() != IDENTITY[4].to_bits()
                || m[5].to_bits() != 0
            {
                let mut mask = 0u8;
                let mut vals = [0.0f32; 6];
                let mut len = 0usize;
                for i in 0..6 {
                    if m[i].to_bits() != IDENTITY[i].to_bits() {
                        mask |= 1u8 << i;
                        vals[len] = m[i];
                        len += 1;
                    }
                }
                if mask != 0 {
                    vars.init_matrix_subset(mask, &vals[..len]);
                }
            }
        } else {
            for (sym, v) in MAT_SYMS.into_iter().zip(m) {
                vars.insert_sym(sym, Value::Num(v));
            }
        }
        self.gc_queue_candidate(id);
        Ok(Value::Ref(id))
    }

    pub(crate) fn scale_matrix_by_vector(&self, mut m: Mat, v: [f32; 3], op: BinaryOp) -> RtResult<Mat> {
        let divide = op == BinaryOp::Div;
        if divide && (v[0] == 0.0 || v[1] == 0.0) { return err("Division by zero"); }
        for (row, k) in m.chunks_exact_mut(3).zip(v) {
            for elem in row {
                *elem = if divide { *elem / k } else { *elem * k };
            }
        }
        Ok(m)
    }

    /// `matrix * matrix`, `matrix * n`, `matrix + matrix`, ...
    pub fn matrix_binop(&mut self, op: BinaryOp, l: &Value, r: &Value) -> Option<RtResult<Value>> {
        let symbol = match op {
            BinaryOp::Mul => "*",
            BinaryOp::Div => "/",
            BinaryOp::Add => "+",
            BinaryOp::Sub => "-",
            _ => "**",
        };
        if self.is_matrix(l) {
            let m = self.mat_of(l.as_ref().unwrap());
            return Some(self.matrix_op(op, symbol, m, l, r).and_then(|m| self.new_matrix(m)));
        }
        if !self.is_matrix(r) {
            return None;
        }
        Some(match (op, l) {
            (BinaryOp::Add | BinaryOp::Sub, Value::List(_)) => return None,
            (BinaryOp::Mul, Value::Null | Value::Num(_)) | (BinaryOp::Div, Value::Null) => Ok(Value::Num(0.0)),
            (BinaryOp::Pow, Value::Null | Value::Num(_)) => Ok(Value::Num(1.0)),
            (BinaryOp::Mul | BinaryOp::Div, _) => self.vector_op_error("Undefined operation", symbol, l, r),
            (BinaryOp::Sub, Value::Null) => self.vector_op_error("type mismatch", symbol, &Value::Num(0.0), r),
            _ => self.vector_op_error("type mismatch", symbol, l, r),
        })
    }

    /// `matrix *= x` and the like change the matrix itself, so every reference to it sees the result.
    pub(crate) fn matrix_compound(&mut self, op: AssignOp, l: &Value, r: &Value) -> Option<RtResult<Value>> {
        let (op, symbol, overload) = match op {
            AssignOp::MulAssign => (BinaryOp::Mul, "*=", "operator*"),
            AssignOp::DivAssign => (BinaryOp::Div, "/=", "operator/"),
            AssignOp::AddAssign => (BinaryOp::Add, "+=", "operator+"),
            AssignOp::SubAssign => (BinaryOp::Sub, "-=", "operator-"),
            _ => return None,
        };
        if !self.is_matrix(l) {
            if !self.is_matrix(r)
                || (op == BinaryOp::Add && matches!(l, Value::Null))
                || (op == BinaryOp::Mul && matches!(l, Value::Null | Value::Num(_)))
                || matches!(l, Value::List(_) | Value::Resource(_) | Value::Icon(_))
                || self.is_vector(l)
                || self.is_pixloc(l)
                || self.is_generator(l)
                || self.is_icon_obj(l).is_some()
                || (matches!(l, Value::Ref(_)) && self.overload(l, overload))
            {
                return None;
            }
            let (reason, lhs) = match op {
                BinaryOp::Mul | BinaryOp::Div => {
                    // Unlike the binary form, `null /= matrix` is an error with `0` on the LHS.
                    let lhs = if op == BinaryOp::Div && matches!(l, Value::Null) { &Value::Num(0.0) } else { l };
                    ("Undefined operation", lhs)
                }
                _ => ("type mismatch", l),
            };
            return Some(self.vector_op_error(reason, symbol, lhs, r));
        }
        let id = l.as_ref().unwrap();
        Some(self.matrix_op(op, symbol, self.mat_of(id), l, r).map(|m| {
            self.set_mat(id, m);
            l.clone()
        }))
    }

    fn matrix_op(&self, op: BinaryOp, symbol: &str, m: Mat, l: &Value, r: &Value) -> RtResult<Mat> {
        match (op, r) {
            (BinaryOp::Mul, _) => self.matrix_times(m, r),
            (BinaryOp::Div, Value::Null) => Ok(m),
            (BinaryOp::Div, Value::Num(k)) if *k == 0.0 => err("Division by zero"),
            (BinaryOp::Div, Value::Num(k)) => Ok(m.map(|x| x / k)),
            (BinaryOp::Div, _) => match self.as_matrix(r).map(inverse) {
                Some(Some(n)) => Ok(mat_mul(m, n)),
                Some(None) => err("Invalid matrix"),
                None => self.vector_op_error("Undefined operation", symbol, l, r),
            },
            (BinaryOp::Add | BinaryOp::Sub, _) => {
                let sign = if op == BinaryOp::Add { 1.0 } else { -1.0 };
                let n = self.matrix_operand(r)?;
                Ok(std::array::from_fn(|i| m[i] + sign * n[i]))
            }
            (_, Value::Num(2.0)) => Ok(mat_mul(m, m)),
            (_, Value::Num(-1.0)) => inverse(m).map_or_else(|| err("Invalid matrix"), Ok),
            _ => self.vector_op_error("type mismatch", symbol, l, r),
        }
    }

    /// Anything that is no number, vector or matrix multiplies as 0, null leaves the matrix as it is.
    fn matrix_times(&self, m: Mat, factor: &Value) -> RtResult<Mat> {
        match factor {
            Value::Null => Ok(m),
            Value::Num(k) => Ok(m.map(|x| x * k)),
            Value::Ref(id) if self.is_vector(factor) => {
                self.scale_matrix_by_vector(m, self.vector_parts(*id).0, BinaryOp::Mul)
            }
            _ => Ok(self.as_matrix(factor).map_or([0.0; 6], |n| mat_mul(m, n))),
        }
    }

    pub(crate) fn native_matrix_turn(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "turn" if a.first().is_some_and(|v| self.is_matrix(v)) => {
                let m = mat_mul(self.mat_of(a[0].as_ref().unwrap()), mat_turn(num(a, 1, 0.0)));
                self.new_matrix(m)?
            }
            _ => return Ok(None),
        }))
    }

    pub(crate) fn native_matrix(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        if name != "matrix" {
            return Ok(None);
        }
        self.native_matrix_pos(a).map(Some)
    }

    pub(crate) fn native_matrix_pos(&mut self, a: &[Value]) -> RtResult<Value> {
        match a {
            [] | [Value::Null] => return self.new_matrix(IDENTITY),
            [value] if !matches!(value, Value::Num(_)) => return self.new_matrix(self.matrix_operand(value)?),
            [Value::Num(m0), Value::Num(m1), Value::Num(m2), Value::Num(m3), Value::Num(m4), Value::Num(m5)] => {
                return self.new_matrix([*m0, *m1, *m2, *m3, *m4, *m5]);
            }
            _ => {}
        }
        let Some((Value::Num(operation), args)) = a.split_last() else { return err("Unknown matrix operation") };
        let operation = *operation as i32;
        let modify = operation & 128 != 0;
        let target = if modify {
            match args.first().filter(|v| self.is_matrix(v)) {
                Some(v) => Some(v.clone()),
                None => return err("Invalid matrix"),
            }
        } else {
            None
        };
        let first = args.first().unwrap_or(&Value::Null);
        let wrong_count = || err("Wrong number of arguments in matrix operation");
        let matrix = match operation & !128 {
            0 if modify => match args.get(1) {
                Some(value) => self.matrix_operand(value)?,
                None => return err("Invalid matrix"),
            },
            0 if !args.is_empty() => self.matrix_operand(first)?,
            0 => return err("Invalid matrix"),
            1 if args.len() == 2 => {
                self.matrix_times(self.matrix_operand(first)?, &args[1])?
            }
            op @ (2 | 3) if args.len() >= 2 => {
                let m = self.matrix_operand(first)?;
                let other = self.matrix_operand(&args[1])?;
                let sign = if op == 2 { 1.0 } else { -1.0 };
                std::array::from_fn(|i| m[i] + sign * other[i])
            }
            4 if args.len() == 1 => {
                let Some(m) = inverse(self.matrix_operand(first)?) else { return err("Invalid matrix") };
                m
            }
            5 if args.len() <= 2 && !args.is_empty() => {
                let base = if args.len() == 2 { self.matrix_operand(first)? } else { IDENTITY };
                mat_mul(base, mat_turn(num(args, args.len() - 1, 0.0)))
            }
            5 if args.is_empty() => return err("Invalid matrix"),
            op @ (6 | 7) if args.len() <= 3 => {
                let first_is_base = self.matrix_operand(first).is_ok();
                let has_base = modify || args.len() == 3
                    || (first_is_base && (args.len() == 2 || op == 7));
                let base = if has_base { self.matrix_operand(first)? } else { IDENTITY };
                let index = usize::from(has_base);
                let x = num(args, index, 0.0);
                let y = match args.get(index + 1) {
                    Some(v) => v.as_num().unwrap_or(0.0),
                    None => x,
                };
                let transform = if op == 6 { mat_scale(x, y) } else { mat_translate(x, y) };
                mat_mul(base, transform)
            }
            8 if args.len() == 3 => {
                mat_interpolate(self.matrix_operand(first)?, self.matrix_operand(&args[1])?, num(args, 2, 0.0))
            }
            1..=8 => return wrong_count(),
            _ if modify => return err("Invalid matrix"),
            _ => return err("Unknown matrix operation"),
        };
        if let Some(target) = target {
            self.set_mat(target.as_ref().unwrap(), matrix);
            Ok(target)
        } else {
            self.new_matrix(matrix)
        }
    }

    pub(crate) fn matrix_method(&mut self, ty_path: &str, src: &Value, id: ObjId, name: &str, args: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match (ty_path, name) {
            (p, m) if (p == "/matrix" || self.is_subtype_path(id, "/matrix"))
                && matches!(m, "New" | "Turn" | "Scale" | "Translate" | "Multiply" | "Invert" | "Add" | "Subtract" | "Interpolate") =>
            {
                let cur = self.mat_of(id);
                let n = |i: usize, d: f32| args.get(i).and_then(|v| v.as_num()).unwrap_or(d);
                let other = args.first().unwrap_or(&Value::Null);
                if m == "Interpolate" {
                    return self.new_matrix(mat_interpolate(cur, self.matrix_operand(other)?, n(1, 0.0))).map(Some);
                }
                if m == "New" {
                    match args {
                        [_, _, _, _, _, _] => {
                            for (sym, v) in MAT_SYMS.into_iter().zip(args) {
                                self.gc_assign_own_sym(id, sym, v.clone());
                            }
                        }
                        [] | [Value::Null, ..] => {
                            for (sym, default) in MAT_SYMS.into_iter().zip(IDENTITY) {
                                let missing = self.obj(id).is_some_and(|o| {
                                    o.vars.get_own_sym(sym).is_none()
                                        && matches!(o.vars.get_sym(sym), None | Some(Value::Null))
                                });
                                if missing {
                                    self.gc_assign_own_sym(id, sym, Value::Num(default));
                                }
                            }
                        }
                        _ => {
                            let mat = self.matrix_operand(other)?;
                            self.set_mat(id, mat);
                        }
                    }
                    return Ok(Some(Value::Null));
                }
                let axis_y = |x| args.get(1).filter(|v| !matches!(v, Value::Null)).and_then(Value::as_num).unwrap_or(x);
                let next = match m {
                    "Turn" => mat_mul(cur, mat_turn(n(0, 0.0))),
                    "Scale" => {
                        let x = n(0, 1.0);
                        mat_mul(cur, mat_scale(x, axis_y(x)))
                    }
                    "Translate" => {
                        let x = n(0, 0.0);
                        mat_mul(cur, mat_translate(x, axis_y(x)))
                    }
                    "Multiply" => self.matrix_times(cur, other)?,
                    "Add" | "Subtract" => {
                        let o = self.matrix_operand(other)?;
                        let sign = if m == "Add" { 1.0 } else { -1.0 };
                        std::array::from_fn(|i| cur[i] + sign * o[i])
                    }
                    _ => match inverse(cur) {
                        Some(m) => m,
                        None => return err("Invalid matrix"),
                    },
                };
                self.set_mat(id, next);
                src.clone()
            }
            _ => return Ok(None),
        }))
    }

}

#[cfg(test)]
mod tests {
    use crate::{run_headless_case, HeadlessConfig};

    fn assert_dm_log(src: &str, expected: &[&str]) {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("matrix_test.dme");
        std::fs::write(&dme, src).unwrap();
        for vm_enabled in [true, false] {
            let res = run_headless_case(
                &dme,
                &HeadlessConfig {
                    vm_enabled,
                    gc_verify: true,
                    max_ticks: 10,
                    trusted: true,
                    lenient: false,
                },
            )
            .unwrap();
            assert_eq!(res.exit_code, 0, "vm={vm_enabled} failed");
            let expected_vec: Vec<String> = expected.iter().map(|s| (*s).to_owned()).collect();
            assert_eq!(res.world_log, expected_vec, "vm={vm_enabled} mismatch");
        }
    }

    #[test]
    fn matrix_null_operands_scale_translate_and_new_match_byond_516() {
        let src = r#"
/proc/show_mat(matrix/M)
	return "[round(M.a, 0.001)] [round(M.b, 0.001)] [round(M.c, 0.001)] [round(M.d, 0.001)] [round(M.e, 0.001)] [round(M.f, 0.001)]"

/proc/show_raw(matrix/M)
	return "[M.a],[M.b],[M.c],[M.d],[M.e],[M.f]"

/proc/try_case(code)
	try
		var/matrix/A = matrix(2, 0, 1, 0, 3, 2)
		switch(code)
			if(1) return show_mat(matrix(null, MATRIX_INVERT))
			if(2) return show_mat(matrix(null, MATRIX_INVERT | MATRIX_MODIFY))
			if(3) return show_mat(matrix(1, MATRIX_INVERT))
			if(4) return show_mat(matrix(null, A, 0.5, MATRIX_INTERPOLATE))
			if(5) return show_mat(matrix(A, null, 0.5, MATRIX_INTERPOLATE))
			if(6) return show_mat(matrix(1, A, 0.5, MATRIX_INTERPOLATE))
			if(7) return show_mat(matrix(A, "bad", 0.5, MATRIX_INTERPOLATE))
			if(8)
				var/matrix/R = matrix(A, null, MATRIX_COPY | MATRIX_MODIFY)
				return "[R == A] [show_mat(A)]"
			if(9) return show_mat(matrix(null, A, MATRIX_COPY | MATRIX_MODIFY))
			if(10) return show_mat(matrix(null, 2, MATRIX_SCALE))
			if(11) return show_mat(matrix(2, null, MATRIX_SCALE))
			if(12) return show_mat(matrix(2, MATRIX_SCALE))
			if(13) return show_mat(matrix(null, 5, MATRIX_TRANSLATE))
			if(14) return show_mat(matrix(5, null, MATRIX_TRANSLATE))
			if(15) return show_mat(matrix(5, MATRIX_TRANSLATE))
			if(16)
				var/matrix/m4 = new /matrix(, 0, 0, 0, 0.8, 0)
				return show_raw(m4)
			if(17)
				var/matrix/m5 = new /matrix(null, null, null, null, null, null)
				return show_raw(m5)
			if(18)
				var/matrix/m6 = new /matrix(2, 0, 1, 0, 3, 2)
				return show_raw(m6)
			if(19)
				var/matrix/m7 = new /matrix(null)
				return show_raw(m7)
	catch(var/exception/e)
		return "ERR"

/world/New()
	for(var/i in 1 to 19)
		world.log << "[i]: [try_case(i)]"
	del world
"#;
        assert_dm_log(
            src,
            &[
                "1: 1 0 0 0 1 0",
                "2: ERR",
                "3: ERR",
                "4: 1.5 0 0.5 0 2 1",
                "5: 1.5 0 0.5 0 2 1",
                "6: ERR",
                "7: ERR",
                "8: 1 1 0 0 0 1 0",
                "9: ERR",
                "10: 2 0 0 0 2 0",
                "11: 2 0 0 0 0 0",
                "12: 2 0 0 0 2 0",
                "13: 1 0 5 0 1 5",
                "14: 1 0 5 0 1 0",
                "15: 1 0 5 0 1 5",
                "16: ,0,0,0,0.8,0",
                "17: ,,,,,",
                "18: 2,0,1,0,3,2",
                "19: 1,0,0,0,1,0",
            ],
        );
    }

    #[test]
    fn matrix_operators_take_lists_and_change_the_left_matrix_in_place() {
        let src = r#"
/proc/show(matrix/M)
	return istype(M) ? "[M.a] [M.b] [M.c] [M.d] [M.e] [M.f]" : "[M]"

/proc/try_case(code)
	var/n
	var/matrix/M = matrix(1, 2, 3, 4, 5, 6)
	var/matrix/same = M
	try
		switch(code)
			if(1) return show(matrix(list(2, 1, 3, 0, 4, 5)))
			if(2) return show(M * list(2, 0, 0, 0, 2, 0))
			if(3) return show(M * list(1, 2))
			if(4) return show(M * n)
			if(5) return show(M / matrix(2, 0, 0, 0, 2, 0))
			if(6) return show(M / matrix(1, 2, 3, 2, 4, 6))
			if(7) return show(M ** 2)
			if(8) return show(2 * M)
			if(9) M *= 2
			if(10) M /= 2
			if(11) M += n
			if(12) M -= list(1, 1, 1, 1, 1, 1)
			if(13) M += 5
			if(14) return show(new /matrix(1, 2))
		return "[M == same] [show(same)]"
	catch(var/exception/e)
		return e.name

/world/New()
	for(var/i in 1 to 14)
		world.log << "[i]: [try_case(i)]"
	del world
"#;
        assert_dm_log(
            src,
            &[
                "1: 2 1 3 0 4 5",
                "2: 2 4 6 8 10 12",
                "3: 0 0 0 0 0 0",
                "4: 1 2 3 4 5 6",
                "5: 0.5 1 1.5 2 2.5 3",
                "6: Invalid matrix",
                "7: 9 12 18 24 33 48",
                "8: 0",
                "9: 1 2 4 6 8 10 12",
                "10: 1 0.5 1 1.5 2 2.5 3",
                "11: 1 2 2 3 4 6 6",
                "12: 1 0 1 2 3 4 5",
                "13: Invalid matrix",
                "14: Invalid matrix",
            ],
        );
    }

    #[test]
    fn matrix_gc_overwrite_and_verbatim_new_pass_gc_verify() {
        let src = r#"
/datum/d
/matrix/sub_def
	a = 99
	e = 88

/proc/show_mat(matrix/M)
	return "[M.a] [M.b] [M.c] [M.d] [M.e] [M.f]"

/world/New()
	var/matrix/M = matrix(1, 2, 3, 4, 5, 6)
	M.a = new /datum/d
	M.b = list(1, 2)
	M *= 2
	world.log << "mul: [show_mat(M)]"

	M.a = new /datum/d
	M.e = "non_num"
	world.log << "non_num_mul: [show_mat(M * 2)]"
	world.log << "non_num_add: [show_mat(M + null)]"

	M.New(new /datum/d, list(3), matrix(7, 8, 9, 10, 11, 12), null, 5, 6)
	world.log << "new6: [istype(M.a, /datum/d)] [islist(M.b)] [istype(M.c, /matrix)] [isnull(M.d)] [M.e] [M.f]"
	M.New(list(2, 1, 3, 0, 4, 5))
	world.log << "new1: [show_mat(M)]"

	var/matrix/M2 = new /matrix(matrix(1, 0, 0, 0, 1, 0), new /datum/d, list(4), "s", 5, 6)
	world.log << "ctor6: [istype(M2.a, /matrix)] [istype(M2.b, /datum/d)] [islist(M2.c)] [M2.d] [M2.e] [M2.f]"
	M2 += matrix()
	world.log << "ctor6_add: [show_mat(M2)]"

	var/matrix/sub_def/S1 = new()
	var/matrix/sub_def/S2 = new(null)
	world.log << "sub_def: [show_mat(S1)] | [show_mat(S2)]"
	del world
"#;
        assert_dm_log(
            src,
            &[
                "mul: 0 0 6 8 10 12",
                "non_num_mul: 0 0 12 16 0 24",
                "non_num_add: 1 0 6 8 1 12",
                "new6: 1 1 1 1 5 6",
                "new1: 2 1 3 0 4 5",
                "ctor6: 1 1 1 s 5 6",
                "ctor6_add: 1 0 0 0 6 6",
                "sub_def: 99 0 0 0 88 0 | 99 0 0 0 88 0",
            ],
        );
    }

    #[test]
    fn new_matrix_identity_allocates_zero_own_vars_and_non_identity_uses_cached_layout() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("mat_own.dme");
        std::fs::write(&dme, "/world/New()\n").unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = crate::interp::Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        let id_val = vm.new_matrix(super::IDENTITY).unwrap();
        let id = id_val.as_ref().unwrap();
        assert_eq!(vm.obj(id).unwrap().vars.own.len(), 0, "IDENTITY matrix should allocate zero own vars");
        assert_eq!(vm.mat_of(id), super::IDENTITY);
        assert_eq!(vm.obj(id).unwrap().vars.get_sym(crate::interp::sym::A).and_then(crate::value::Value::as_num), Some(1.0));
        assert_eq!(vm.obj(id).unwrap().vars.get_sym(crate::interp::sym::E).and_then(crate::value::Value::as_num), Some(1.0));

        // Scale/translate only stores the non-default fields (matching VarStore::insert_sym elision).
        let s1 = vm.new_matrix([2.0, 0.0, 3.0, 0.0, 4.0, 5.0]).unwrap().as_ref().unwrap();
        let s2 = vm.new_matrix([5.0, 0.0, -2.0, 0.0, 6.0, 7.0]).unwrap().as_ref().unwrap();
        assert_eq!(vm.obj(s1).unwrap().vars.own.len(), 4);
        assert_eq!(vm.mat_of(s1), [2.0, 0.0, 3.0, 0.0, 4.0, 5.0]);
        assert_eq!(vm.mat_of(s2), [5.0, 0.0, -2.0, 0.0, 6.0, 7.0]);
        assert!(
            std::rc::Rc::ptr_eq(vm.obj(s1).unwrap().vars.own.layout(), vm.obj(s2).unwrap().vars.own.layout()),
            "same-mask matrices must share the cached VarLayout"
        );

        // Full 6-slot non-default matrices share the cached 6-slot [a,b,c,d,e,f] VarLayout.
        let m1 = vm.new_matrix([2.0, 1.0, 3.0, -1.0, 4.0, 5.0]).unwrap().as_ref().unwrap();
        let m2 = vm.new_matrix([0.0, 2.0, -2.0, -3.0, 0.0, 7.0]).unwrap().as_ref().unwrap();
        assert_eq!(vm.obj(m1).unwrap().vars.own.len(), 6);
        assert_eq!(vm.mat_of(m1), [2.0, 1.0, 3.0, -1.0, 4.0, 5.0]);
        assert_eq!(vm.mat_of(m2), [0.0, 2.0, -2.0, -3.0, 0.0, 7.0]);
        assert!(
            std::rc::Rc::ptr_eq(vm.obj(m1).unwrap().vars.own.layout(), vm.obj(m2).unwrap().vars.own.layout()),
            "non-identity 6-slot matrices must share the cached 6-slot VarLayout"
        );
    }
}
