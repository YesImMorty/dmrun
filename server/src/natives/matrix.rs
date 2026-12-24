use crate::interp::*;
use crate::value::*;
use super::util::num;

/// Affine 2D transform as BYOND stores it: x' = a*x + b*y + c, y' = d*x + e*y + f.
pub type Mat = [f32; 6];
pub(crate) const IDENTITY: Mat = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0];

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
            v if self.is_matrix(v) => Ok(self.mat_of(v.as_ref().unwrap())),
            _ => err("Invalid matrix"),
        }
    }

    pub fn is_matrix(&self, v: &Value) -> bool {
        self.obj_has_type_flag(v, tflags::MATRIX)
    }

    pub fn mat_of(&self, id: ObjId) -> Mat {
        let o = self.obj(id).unwrap();
        let g = |k: &str, d: f32| o.vars.get(&self.syms, k).and_then(|v| v.as_num()).unwrap_or(d);
        [g("a", 1.0), g("b", 0.0), g("c", 0.0), g("d", 0.0), g("e", 1.0), g("f", 0.0)]
    }

    pub fn set_mat(&mut self, id: ObjId, m: Mat) {
        for (k, v) in ["a", "b", "c", "d", "e", "f"].iter().zip(m) {
            let sym = self.intern(k);
            self.obj_mut(id).unwrap().vars.insert_sym(sym, Value::Num(v));
        }
    }

    pub fn new_matrix(&mut self, m: Mat) -> RtResult<Value> {
        let r = self.new_builtin("/matrix", &[])?;
        self.set_mat(r.as_ref().unwrap(), m);
        Ok(r)
    }

    pub(crate) fn scale_matrix_by_vector(&self, id: ObjId, v: [f32; 3], op: dm::ast::BinaryOp) -> RtResult<Mat> {
        let divide = op == dm::ast::BinaryOp::Div;
        if divide && (v[0] == 0.0 || v[1] == 0.0) { return err("Division by zero"); }
        let mut m = self.mat_of(id);
        for (row, k) in m.chunks_exact_mut(3).zip(v) {
            for elem in row {
                *elem = if divide { *elem / k } else { *elem * k };
            }
        }
        Ok(m)
    }

    /// `matrix * matrix`, `matrix * n`, `matrix + matrix`, ...
    pub fn matrix_binop(&mut self, op: dm::ast::BinaryOp, l: &Value, r: &Value) -> Option<RtResult<Value>> {
        use dm::ast::BinaryOp::*;
        if !self.is_matrix(l) && !self.is_matrix(r) {
            return None;
        }
        let lm = l.as_ref().filter(|_| self.is_matrix(l)).map(|id| self.mat_of(id));
        let rm = r.as_ref().filter(|_| self.is_matrix(r)).map(|id| self.mat_of(id));
        let res = match (op, lm, rm, l.as_num(), r.as_num()) {
            (Mul, Some(a), Some(b), _, _) => mat_mul(a, b),
            (Mul, Some(a), None, _, Some(k)) | (Mul, None, Some(a), Some(k), _) => a.map(|x| x * k),
            (Div, Some(a), None, _, Some(k)) if k != 0.0 => a.map(|x| x / k),
            (Add, Some(a), Some(b), _, _) => [0, 1, 2, 3, 4, 5].map(|i| a[i] + b[i]),
            (Sub, Some(a), Some(b), _, _) => [0, 1, 2, 3, 4, 5].map(|i| a[i] - b[i]),
            _ => return Some(err("bad matrix operation")),
        };
        Some(self.new_matrix(res))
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
        match a {
            [] | [Value::Null] => return self.new_matrix(IDENTITY).map(Some),
            [value] if !matches!(value, Value::Num(_)) => return self.new_matrix(self.matrix_operand(value)?).map(Some),
            [Value::Num(m0), Value::Num(m1), Value::Num(m2), Value::Num(m3), Value::Num(m4), Value::Num(m5)] => {
                return self.new_matrix([*m0, *m1, *m2, *m3, *m4, *m5]).map(Some);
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
                let m = self.matrix_operand(first)?;
                match args[1] {
                    Value::Num(factor) => m.map(|x| x * factor),
                    _ => mat_mul(m, self.matrix_operand(&args[1])?),
                }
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
                let first_is_base = self.is_matrix(first) || matches!(first, Value::Null);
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
            Ok(Some(target))
        } else {
            self.new_matrix(matrix).map(Some)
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
                    if matches!(other, Value::Null) {
                        return err("Cannot read null.a");
                    }
                    return self.new_matrix(mat_interpolate(cur, self.matrix_operand(other)?, n(1, 0.0))).map(Some);
                }
                if m == "New" {
                    match args {
                        [v, ..] if self.is_matrix(v) => {
                            let mat = self.mat_of(v.as_ref().unwrap());
                            self.set_mat(id, mat);
                        }
                        args if args.len() >= 2 => {
                            for (i, &k) in ["a", "b", "c", "d", "e", "f"].iter().enumerate() {
                                let sym = self.intern(k);
                                let val = match args.get(i) {
                                    Some(Value::Null) => Value::Null,
                                    Some(v) => Value::Num(v.as_num().unwrap_or(0.0)),
                                    None => Value::Num(IDENTITY[i]),
                                };
                                self.obj_mut(id).unwrap().vars.insert_sym(sym, val);
                            }
                        }
                        _ => self.set_mat(id, IDENTITY),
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
                    "Multiply" => match args.first() {
                        Some(v) if self.is_matrix(v) => mat_mul(cur, self.mat_of(v.as_ref().unwrap())),
                        _ => cur.map(|x| x * n(0, 1.0)),
                    },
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
}
