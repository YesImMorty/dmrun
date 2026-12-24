use crate::interp::*;
use crate::value::*;
use super::rand::{rand_below, rand_unit};
use super::util::{arg, num};

/// Degree trig preserving exact 90-degree cardinal values as BYOND does.
pub(crate) fn deg_sin_cos(deg: f32) -> (f32, f32) {
    let d = (deg as f64).rem_euclid(360.0);
    if d == 0.0 {
        (0.0, 1.0)
    } else if d == 90.0 {
        (1.0, 0.0)
    } else if d == 180.0 {
        (0.0, -1.0)
    } else if d == 270.0 {
        (-1.0, 0.0)
    } else {
        let (s, c) = (deg as f64).to_radians().sin_cos();
        (s as f32, c as f32)
    }
}

fn deg_atan2(x: f32, y: f32) -> f32 {
    if x.abs() < 1e-10 && y.abs() < 1e-10 {
        return 0.0;
    }
    let y = if y == 0.0 { 0.0 } else { y };
    f64::from(y.atan2(x)).to_degrees() as f32
}

fn dice_integer(text: &str) -> (i32, &str) {
    let trimmed = text.trim_start_matches(|c: char| c.is_ascii_whitespace());
    let sign = usize::from(trimmed.starts_with(['+', '-']));
    let digits = trimmed[sign..].bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return (0, text);
    }
    let end = sign + digits;
    let value = trimmed[..end].parse().unwrap_or(if trimmed.starts_with('-') { i32::MIN } else { i32::MAX });
    (value, &trimmed[end..])
}

fn dice_expression(text: &str) -> RtResult<(i32, i32, i32)> {
    let (first, rest) = dice_integer(text);
    let Some(dice) = rest.strip_prefix('d') else {
        return if rest.is_empty() { Ok((1, first, 0)) } else { err("Invalid dice value.") };
    };
    let (sides, rest) = dice_integer(dice);
    let (offset, rest) = if let Some(add) = rest.strip_prefix('+') {
        dice_integer(add)
    } else {
        dice_integer(rest)
    };
    if rest.is_empty() { Ok((first, sides, offset)) } else { err("Invalid dice value.") }
}

/// Halves go up, and only the result is rounded to a float.
pub(crate) fn round_to(x: f32, to: f32) -> f32 {
    let to = f64::from(to);
    ((f64::from(x) / to + 0.5).floor() * to) as f32
}

/// `min`/`max` over separate numeric arguments, None when any other type is involved.
#[inline]
pub(crate) fn numeric_extremum(max: bool, args: &[Value]) -> Option<Value> {
    let (last, rest) = args.split_last()?;
    if !matches!(last, Value::Num(_) | Value::Null) {
        return None;
    }
    let mut best = last;
    for v in rest.iter().rev() {
        if number_beats(max, v, best)? {
            best = v;
        }
    }
    Some(best.clone())
}

/// Null compares as 0, except that a tie between them always leaves the 0.
#[inline]
pub(crate) fn number_beats(max: bool, v: &Value, best: &Value) -> Option<bool> {
    let beats = |v: f32, best: f32| if max { v > best } else { v < best };
    Some(match (v, best) {
        (Value::Num(v), Value::Num(best)) => beats(*v, *best),
        (Value::Num(v), Value::Null) => *v == 0.0 || beats(*v, 0.0),
        (Value::Null, Value::Num(best)) => beats(0.0, *best),
        (Value::Null, Value::Null) => false,
        _ => return None,
    })
}

/// The return value chooses a bound only when the input lies outside it.
/// The ordering comparison also gives BYOND's behavior for NaN bounds.
#[inline]
pub(crate) fn clamp_number(value: f32, first: f32, second: f32) -> f32 {
    let lower = if second < first { second } else { first };
    let upper = if first < second { second } else { first };
    if value < lower { lower } else if value > upper { upper } else { value }
}

#[inline]
pub(crate) fn dm_sqrt(x: f32) -> RtResult<f32> {
    if x < 0.0 {
        return if x.is_infinite() {
            err("illegal: sqrt(-inf)")
        } else {
            err(format!("illegal: sqrt({:.6})", x))
        };
    }
    Ok(x.sqrt())
}

#[inline]
pub(crate) fn dm_sign(x: f32) -> f32 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    }
}

#[inline]
pub(crate) fn dm_lerp(a: f32, b: f32, factor: f32) -> f32 {
    if factor == 0.0 { a } else if factor == 1.0 { b } else { a + (b - a) * factor }
}

#[inline]
pub(crate) fn dm_trunc(x: f32) -> f32 {
    x.trunc()
}

#[inline]
pub(crate) fn dm_fract(x: f32) -> f32 {
    if x.is_infinite() { 0.0 } else { x.fract() }
}

#[inline]
pub(crate) fn dm_tan(deg: f32) -> f32 {
    let d = (deg as f64).rem_euclid(360.0);
    if d == 0.0 || d == 180.0 {
        0.0
    } else if d == 90.0 {
        f32::NEG_INFINITY
    } else if d == 270.0 {
        f32::INFINITY
    } else {
        let (s, c) = (deg as f64).to_radians().sin_cos();
        (s / c) as f32
    }
}

#[inline]
pub(crate) fn dm_arctan(x: f32) -> f32 {
    f64::from(x).atan().to_degrees() as f32
}

#[inline]
pub(crate) fn dm_arctan2(x: f32, y: f32) -> f32 {
    deg_atan2(x, y)
}

#[inline]
pub(crate) fn dm_log(first: f32, second: Option<f32>) -> RtResult<f32> {
    match second {
        Some(second) => {
            if first <= 0.0 || first == 1.0 || second <= 0.0 {
                return err(format!("log({},{}) is not computable", crate::text::fmt_num(first), crate::text::fmt_num(second)));
            }
            Ok(second.ln() / first.ln())
        }
        None => {
            if first <= 0.0 {
                return err(format!("log({}) is not computable", crate::text::fmt_num(first)));
            }
            Ok(first.ln())
        }
    }
}

fn mix(a: f32, b: f32, factor: f32) -> f32 {
    dm_lerp(a, b, factor)
}

enum ClampBounds<'a> {
    Number(&'a Value, &'a Value),
    Text(&'a crate::text::Text, Option<&'a crate::text::Text>),
    Vector([f32; 3], [f32; 3], usize),
    Pixloc((f32, f32, i32), (f32, f32, i32)),
    Null,
}

impl Vm {

    fn math_operand(&self, value: &Value) -> String {
        match value {
            Value::Null => "null".into(),
            Value::Text(text) => format!("\"{}\"", text.as_str()),
            Value::List(_) => "/list (/list)".into(),
            Value::Path(id) => format!("{0} ({0})", self.type_path(*id)),
            Value::Ref(id) if !(self.is_vector(value) || self.is_pixloc(value)) => {
                let flat = self.flat(value);
                let path = self.type_path_of(value).unwrap_or_default();
                if self.kind(value) == Some(Kind::Turf) {
                    let (x, y, z) = self.obj(*id).unwrap().xyz;
                    format!("the {flat} ({x},{y},{z}) ({path})")
                } else if self.kind(value).is_some_and(Kind::is_atom) && !crate::text::classify_name(&flat).0 {
                    format!("the {flat} ({path})")
                } else {
                    format!("{flat} ({path})")
                }
            }
            _ => self.flat(value).to_string(),
        }
    }

    fn compare_error<T>(&self, left: &Value, right: &Value) -> RtResult<T> {
        err(format!("type mismatch: cannot compare {} to {}", self.math_operand(left), self.math_operand(right)))
    }

    fn clamp_bounds<'a>(&self, lower: &'a Value, upper: &'a Value) -> RtResult<ClampBounds<'a>> {
        Ok(match (lower, upper) {
            (Value::Null, Value::Num(n)) if n.is_nan() => ClampBounds::Null,
            (Value::Num(_), Value::Num(_) | Value::Null) | (Value::Null, Value::Num(_)) => {
                ClampBounds::Number(lower, upper)
            }
            (Value::Text(a), Value::Text(b)) => {
                if a.as_str() <= b.as_str() { ClampBounds::Text(a, Some(b)) } else { ClampBounds::Text(b, Some(a)) }
            }
            (Value::Text(a), Value::Null) => ClampBounds::Text(a, None),
            (Value::Null, _) => ClampBounds::Null,
            (a, b) if self.is_vector(a) && self.is_vector(b) => {
                let (a, alen) = self.vector_parts(a.as_ref().unwrap());
                let (b, blen) = self.vector_parts(b.as_ref().unwrap());
                ClampBounds::Vector(a, b, alen.max(blen))
            }
            (a, b) if self.is_pixloc(a) && self.is_pixloc(b) => {
                ClampBounds::Pixloc(self.pixloc_parts(a.as_ref().unwrap()), self.pixloc_parts(b.as_ref().unwrap()))
            }
            (a, Value::Null) if self.is_vector(a) || self.is_pixloc(a) => ClampBounds::Null,
            _ => return self.compare_error(lower, upper),
        })
    }

    fn clamp_value(&mut self, value: &Value, bounds: &ClampBounds<'_>) -> RtResult<Value> {
        Ok(match bounds {
            ClampBounds::Number(first, second) => {
                let p = first.as_num().unwrap();
                let q = second.as_num().unwrap();
                let (lo, lower) = if q < p { (q, *second) } else { (p, *first) };
                let (hi, upper) = if p < q { (q, *second) } else { (p, *first) };
                let Some(n) = value.as_num() else {
                    let target = if matches!(lower, Value::Null) {
                        if matches!(first, Value::Null) { *second } else { *first }
                    } else {
                        lower
                    };
                    return self.compare_error(value, target);
                };
                let is_null = matches!(value, Value::Null);
                if p == 0.0 && q == 0.0 && !n.is_nan() {
                    Value::Num(0.0)
                } else if n < lo || is_null && n == lo {
                    lower.clone()
                } else if n > hi || is_null && n == hi {
                    upper.clone()
                } else {
                    value.clone()
                }
            }
            ClampBounds::Text(lower, Some(upper)) => match value {
                Value::Null => Value::Null,
                Value::Text(text) if text.as_str() < lower.as_str() => Value::Text((*lower).clone()),
                Value::Text(text) if text.as_str() > upper.as_str() => Value::Text((*upper).clone()),
                Value::Text(_) => value.clone(),
                _ => return self.compare_error(value, &Value::Text((*lower).clone())),
            },
            ClampBounds::Text(upper, None) => match value {
                Value::Null => Value::Null,
                Value::Num(n) if *n < 0.0 => Value::Null,
                Value::Text(text) if text.as_str() > upper.as_str() => Value::Text((*upper).clone()),
                Value::Text(_) => value.clone(),
                Value::Num(_) => return self.compare_error(value, &Value::Text((*upper).clone())),
                _ => return self.compare_error(value, &Value::Null),
            },
            ClampBounds::Vector(lower, upper, len) if self.is_vector(value) => {
                let (base, value_len) = self.vector_parts(value.as_ref().unwrap());
                self.new_vector(std::array::from_fn(|i| clamp_number(base[i], lower[i], upper[i])), value_len.max(*len))?
            }
            ClampBounds::Pixloc(lower, upper) if self.is_pixloc(value) => {
                let (x, y, z) = self.pixloc_parts(value.as_ref().unwrap());
                self.new_pixloc(clamp_number(x, lower.0, upper.0), clamp_number(y, lower.1, upper.1), z)?
            }
            ClampBounds::Vector(..) | ClampBounds::Pixloc(..) if matches!(value, Value::Null) => Value::Null,
            ClampBounds::Null => match value {
                Value::Num(n) if *n == 0.0 || n.is_nan() => value.clone(),
                Value::Num(_) | Value::Null | Value::Text(_) => Value::Null,
                _ if self.is_vector(value) || self.is_pixloc(value) => Value::Null,
                _ => return self.compare_error(value, &Value::Null),
            },
            ClampBounds::Vector(a, b, len) => {
                let lower = (0..*len).map(|i| crate::text::fmt_num(a[i].min(b[i]))).collect::<Vec<_>>().join(",");
                return err(format!("type mismatch: cannot compare {} to vector({lower})", self.math_operand(value)));
            }
            ClampBounds::Pixloc(a, b) => {
                let x = crate::text::fmt_num(a.0.min(b.0));
                let y = crate::text::fmt_num(a.1.min(b.1));
                return err(format!("type mismatch: cannot compare {} to pixloc({x},{y},{})", self.math_operand(value), a.2));
            }
        })
    }

    fn clamp(&mut self, args: &[Value]) -> RtResult<Value> {
        let (value, lower, upper) = (arg(args, 0), arg(args, 1), arg(args, 2));
        let bounds = self.clamp_bounds(&lower, &upper)?;
        let Value::List(list) = &value else {
            return self.clamp_value(&value, &bounds);
        };
        if list.borrow().has_index_hooks() {
            return self.clamp_value(&value, &bounds);
        }
        let count = list.borrow().items.len();
        // BYOND modifies items from right to left and keeps the association
        // table, including associations of replaced keys.
        for index in (0..count).rev() {
            let previous = list.borrow().items[index].clone();
            let next = self.clamp_value(&previous, &bounds)?;
            self.gc_list_retain_item(list, &next);
            list.borrow_mut().items[index] = next;
            self.gc_list_release_item(list, &previous);
        }
        Ok(value)
    }

    pub(crate) fn native_lerp(&mut self, args: &[Value]) -> RtResult<Value> {
        let a = args.first().unwrap_or(&Value::Null);
        let b = args.get(1).unwrap_or(&Value::Null);
        let factor = args.get(2).unwrap_or(&Value::Null);
        let Some(t) = factor.as_num() else {
            return err(format!("lerp factor {} not a num", self.math_operand(factor)));
        };
        if let (Some(an), Some(bn)) = (a.as_num(), b.as_num()) {
            return Ok(Value::Num(dm_lerp(an, bn, t)));
        }
        let describe_pair = |vm: &Self| format!("{} and {}", vm.math_operand(a), vm.math_operand(b));
        if a.as_num().is_some() {
            // a was numeric, b was not
        } else if self.is_vector(a) {
            if self.is_vector(b) {
                let (av, alen) = self.vector_parts(a.as_ref().unwrap());
                let (bv, blen) = self.vector_parts(b.as_ref().unwrap());
                return self.new_vector(std::array::from_fn(|i| mix(av[i], bv[i], t)), alen.max(blen));
            }
        } else if self.kind(a) == Some(Kind::Turf) || self.is_pixloc(a) {
            let parts = |vm: &Self, value: &Value| {
                let id = value.as_ref()?;
                if vm.is_pixloc(value) { Some(vm.pixloc_parts(id)) }
                else if vm.kind(value) == Some(Kind::Turf) { vm.atom_pixloc(id) }
                else { None }
            };
            if let (Some((ax, ay, az)), Some((bx, by, bz))) = (parts(self, a), parts(self, b)) {
                if az != bz {
                    return err(format!("can't lerp (z mismatch)  {}", describe_pair(self)));
                }
                return self.new_pixloc(mix(ax, bx, t), mix(ay, by, t), az);
            }
        } else if self.is_matrix(a) && self.is_matrix(b) {
            let (am, bm) = (self.mat_of(a.as_ref().unwrap()), self.mat_of(b.as_ref().unwrap()));
            return self.new_matrix(super::matrix::mat_interpolate(am, bm, t));
        } else {
            return err(format!("can't lerp {}", describe_pair(self)));
        }
        err(format!("type mismatch in lerp {}", describe_pair(self)))
    }

    #[inline]
    pub(crate) fn native_sign(&mut self, a: &[Value]) -> RtResult<Value> {
        if let Some(v) = a.first() {
            if let Some(n) = v.as_num() {
                return Ok(Value::Num(dm_sign(n)));
            }
            if self.is_vector(v) {
                let (vals, len) = self.vector_parts(v.as_ref().unwrap());
                return self.new_vector(vals.map(dm_sign), len);
            }
        }
        Ok(Value::Num(dm_sign(num(a, 0, 0.0))))
    }

    #[inline]
    pub(crate) fn native_trunc(&mut self, a: &[Value]) -> RtResult<Value> {
        if let Some(v) = a.first() {
            if let Some(n) = v.as_num() {
                return Ok(Value::Num(dm_trunc(n)));
            }
            if self.is_vector(v) {
                let (values, len) = self.vector_parts(v.as_ref().unwrap());
                return self.new_vector(values.map(dm_trunc), len);
            }
        }
        Ok(Value::Num(dm_trunc(num(a, 0, 0.0))))
    }

    #[inline]
    pub(crate) fn native_arctan(&self, a: &[Value]) -> Value {
        let angle = if a.len() >= 2 {
            dm_arctan2(num(a, 0, 0.0), num(a, 1, 0.0))
        } else if let Some(first) = a.first().filter(|v| self.is_vector(v)) {
            let ([x, y, _], _) = self.vector_parts(first.as_ref().unwrap());
            dm_arctan2(x, y)
        } else {
            dm_arctan(num(a, 0, 0.0))
        };
        Value::Num(angle)
    }

    #[inline]
    pub(crate) fn native_log(&self, a: &[Value]) -> RtResult<Value> {
        let first = num(a, 0, 0.0);
        let second = (a.len() >= 2).then(|| num(a, 1, 0.0));
        dm_log(first, second).map(Value::Num)
    }

    pub(crate) fn global_math(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "rand" => match a.len() {
                0 => Value::Num(rand_unit()),
                _ => {
                    let (lo, hi) = if a.len() == 1 {
                        (0, num(a, 0, 0.0) as i32)
                    } else {
                        (num(a, 0, 0.0) as i32, num(a, 1, 0.0) as i32)
                    };
                    let span = i64::from(hi) - i64::from(lo) + 1;
                    let n = if span == 0 { 0 } else if span.unsigned_abs() > u32::MAX.into() {
                        (f64::from(rand_unit()) * span as f64) as i64
                    } else {
                        i64::from(rand_below(span.unsigned_abs() as u32)) * span.signum()
                    };
                    Value::Num((i64::from(lo) + n) as f32)
                }
            },
            "prob" => Value::bool(rand_unit() * 100.0 < num(&a, 0, 0.0)),
            // BYOND walks a list forwards but separate arguments from the last one.
            "min" | "max" => match a {
                [Value::List(l)] => {
                    let items = self.list_items_vec(l);
                    self.extremum(name == "max", items.iter())?
                }
                _ => self.extremum(name == "max", a.iter().rev())?,
            },
            "abs" => Value::Num(num(&a, 0, 0.0).abs()),
            "round" => {
                let x = num(&a, 0, 0.0);
                if a.len() > 1 {
                    let to = num(&a, 1, 0.0);
                    if to == 0.0 {
                        return err("Division by zero");
                    }
                    Value::Num(round_to(x, to))
                } else {
                    Value::Num(x.floor())
                }
            }
            "floor" => Value::Num(num(&a, 0, 0.0).floor()),
            "ceil" => Value::Num(num(&a, 0, 0.0).ceil()),
            "trunc" => self.native_trunc(a)?,
            "sqrt" => Value::Num(dm_sqrt(num(a, 0, 0.0))?),
            "sin" => Value::Num(deg_sin_cos(num(&a, 0, 0.0)).0),
            "cos" => Value::Num(deg_sin_cos(num(&a, 0, 0.0)).1),
            "clamp" => self.clamp(a)?,
            _ => return Ok(None),
        }))
    }

    pub(crate) fn ext_math(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "sign" => self.native_sign(a)?,
            "fract" => Value::Num(dm_fract(num(a, 0, 0.0))),
            "lerp" => self.native_lerp(a)?,
            "tan" => Value::Num(dm_tan(num(a, 0, 0.0))),
            "arcsin" => Value::Num(num(a, 0, 0.0).asin().to_degrees()),
            "arccos" => Value::Num(num(a, 0, 0.0).acos().to_degrees()),
            "arctan" => self.native_arctan(a),
            "log" => self.native_log(a)?,
            "isinf" => Value::bool(num(a, 0, 0.0).is_infinite()),
            "roll" => {
                let (count, sides, offset) = match a {
                    [Value::Text(text)] => dice_expression(text.as_str())?,
                    [value] => (1, value.as_num().unwrap_or(0.0) as i32, 0),
                    _ => (num(a, 0, 0.0) as i32, num(a, 1, 0.0) as i32, 0),
                };
                let count = count.max(0);
                let adjustment = dice_total(count, sides.unsigned_abs()) * i64::from(sides.signum());
                Value::Num((i64::from(count) + adjustment + i64::from(offset)) as f32)
            }
            _ => return Ok(None),
        }))
    }

    pub(crate) fn ext_noise(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            // noise_hash(nums... | list): a repeatable value in [0, 1) from the
            // numbers (BYOND's own hash is unpublished; this one is stable).
            "noise_hash" => {
                let mut nums: Vec<f32> = Vec::new();
                for v in a {
                    match v {
                        Value::Num(n) => nums.push(*n),
                        Value::List(l) => {
                            let backing = self.resolve_args_list(l);
                            nums.extend(backing.as_ref().unwrap_or(l).borrow().items.iter().filter_map(|x| x.as_num()));
                        }
                        _ => {}
                    }
                }
                let mut h: u64 = 0x9E37_79B9_7F4A_7C15;
                for n in nums {
                    h ^= n.to_bits() as u64;
                    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
                    h ^= h >> 31;
                }
                h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
                h ^= h >> 29;
                Value::Num(((h >> 40) as f32) / (1u64 << 24) as f32)
            }
            _ => return Ok(None),
        }))
    }

}

/// The sum of `count` rolls that start at 0.
fn dice_total(count: i32, sides: u32) -> i64 {
    if sides < 2 {
        return 0;
    }
    let single = count.min(MAX_SINGLE_ROLLS);
    let rolled: i64 = (0..single).map(|_| i64::from(rand_below(sides))).sum();
    let (rest, sides) = (f64::from(count - single), f64::from(sides));
    let spread = (rest * (sides * sides - 1.0) / 12.0).sqrt();
    // The sum of twelve rolls in 0 to 1 is close to a normal distribution.
    let noise = if rest > 0.0 { (0..12).map(|_| f64::from(rand_unit())).sum::<f64>() - 6.0 } else { 0.0 };
    let approx = (rest * (sides - 1.0) / 2.0 + spread * noise)
        .round()
        .clamp(0.0, rest * (sides - 1.0)) as i64;
    rolled + approx
}

/// Past this many dice the rest is drawn at once, so a huge count can't hang the server.
const MAX_SINGLE_ROLLS: i32 = 4096;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_to_sends_halves_up_and_keeps_double_precision() {
        for (x, to, expected) in [
            (-2.5, 1.0, -2.0), (-0.5, 1.0, 0.0), (2.5, 1.0, 3.0), (-7.5, 5.0, -5.0), (7.0, -5.0, 5.0), (-7.0, -2.0, -8.0),
            (0.25, 0.1, 0.2), (1.15, 0.1, 1.1), (8388607.5, 0.01, 8388607.5), (3e38, 1e-3, 3e38),
        ] {
            assert_eq!(round_to(x, to), expected, "round({x}, {to})");
        }
    }

    #[test]
    fn numeric_extremum_walks_from_the_last_argument() {
        let (null, nan, num) = (Value::Null, Value::Num(f32::NAN), Value::Num);
        let pick = |max, args: &[Value]| numeric_extremum(max, args).unwrap();
        assert!(matches!(pick(true, &[null.clone(), num(-1.0)]), Value::Null));
        assert!(matches!(pick(false, &[num(1.0), null.clone()]), Value::Null));
        for max in [true, false] {
            for args in [[null.clone(), num(0.0)], [num(0.0), null.clone()]] {
                assert!(matches!(pick(max, &args), Value::Num(0.0)));
            }
            assert!(matches!(pick(max, &[nan.clone(), num(1.0)]), Value::Num(1.0)));
            assert!(matches!(pick(max, &[num(1.0), nan.clone()]), Value::Num(n) if n.is_nan()));
        }
        assert!(numeric_extremum(true, &[Value::str("a"), num(1.0)]).is_none());
        assert!(numeric_extremum(true, &[num(1.0), Value::str("a")]).is_none());
    }

    #[test]
    fn leaf_math_helpers_match_byond_edge_cases() {
        assert!(dm_sqrt(-1.0).is_err());
        assert!(dm_sqrt(f32::NEG_INFINITY).is_err());
        assert_eq!(dm_sqrt(-0.0).unwrap(), 0.0);
        assert_eq!(dm_sqrt(9.0).unwrap(), 3.0);
        assert!(dm_sqrt(f32::NAN).unwrap().is_nan());

        assert_eq!(dm_sign(f32::NAN), 0.0);
        assert_eq!(dm_sign(0.0), 0.0);
        assert_eq!(dm_sign(f32::INFINITY), 1.0);
        assert_eq!(dm_sign(f32::NEG_INFINITY), -1.0);

        assert_eq!(dm_fract(f32::INFINITY), 0.0);
        assert_eq!(dm_fract(f32::NEG_INFINITY), 0.0);
        assert!(dm_fract(f32::NAN).is_nan());
        assert_eq!(dm_fract(-1.5), -0.5);

        assert_eq!(dm_tan(0.0), 0.0);
        assert_eq!(dm_tan(180.0), 0.0);
        assert_eq!(dm_tan(90.0), f32::NEG_INFINITY);
        assert_eq!(dm_tan(270.0), f32::INFINITY);
        assert_eq!(dm_tan(-90.0), f32::INFINITY);
        assert!((dm_tan(45.0) - 1.0).abs() < 1e-6);

        assert_eq!(dm_arctan(3.0_f32.sqrt()), 60.0);
        assert_eq!(dm_lerp(10.0, 20.0, 0.25), 12.5);
        assert_eq!(dm_trunc(-3.9), -3.0);
        assert_eq!(dm_log(10.0, Some(100.0)).unwrap(), 2.0);
    }

    #[test]
    fn dice_total_stays_within_exact_bounds_past_threshold() {
        for (count, sides) in [
            (MAX_SINGLE_ROLLS + 1, 6),
            (MAX_SINGLE_ROLLS + 5, 2),
            (MAX_SINGLE_ROLLS + 100, 100),
            (i32::MAX, 6),
        ] {
            let max_total = i64::from(count) * i64::from(sides - 1);
            for _ in 0..64 {
                let total = dice_total(count, sides);
                assert!(
                    (0..=max_total).contains(&total),
                    "dice_total({count}, {sides}) = {total} outside 0..={max_total}"
                );
            }
        }
    }

}
