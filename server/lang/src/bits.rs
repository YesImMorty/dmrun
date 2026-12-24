const MASK: i32 = 0xFF_FFFF;

#[inline(always)]
pub fn and(a: f32, b: f32) -> f32 {
    (int24(a) & int24(b)) as f32
}

#[inline(always)]
pub fn or(a: f32, b: f32) -> f32 {
    (int24(a) | int24(b)) as f32
}

#[inline(always)]
pub fn xor(a: f32, b: f32) -> f32 {
    (int24(a) ^ int24(b)) as f32
}

#[inline(always)]
pub fn not(n: f32) -> f32 {
    (!int24(n) & MASK) as f32
}

#[inline(always)]
fn shift_count(count: f32) -> u32 {
    if count <= 0.0 || count.is_nan() {
        0
    } else if count <= u32::MAX as f32 {
        (count as i64 as u32) & 31
    } else {
        31
    }
}

#[inline(always)]
pub fn shl(n: f32, count: f32) -> f32 {
    ((int24(n) << shift_count(count)) & MASK) as f32
}

#[inline(always)]
pub fn shr(n: f32, count: f32) -> f32 {
    (int24(n) >> shift_count(count)) as f32
}

/// `n <<= count`, whose count saturates at 24 bits.
pub fn assign_shl(n: f32, count: f32) -> f32 {
    ((int24(n) << count24(count)) & MASK) as f32
}

/// `n >>= count`, which shifts all 32 bits, so a negative number keeps its upper ones.
pub fn assign_shr(n: f32, count: f32) -> f32 {
    ((int32(n) as u32 >> count24(count)) as i32 & MASK) as f32
}

/// The compiler folds `~`, `<<` and `>>` by rules of its own: here a negative number counts as 0.
pub fn fold_not(n: f32) -> f32 {
    (!(n as u32) as i32 & MASK) as f32
}

pub fn fold_shl(n: f32, count: f32) -> f32 {
    (((n as u32) << count24(count)) as i32 & MASK) as f32
}

pub fn fold_shr(n: f32, count: f32) -> f32 {
    (int24(n) >> count24(count)) as f32
}

/// `a % b` on 32 bit integers, reporting BYOND's division-by-zero and `i32::MIN % -1` errors.
#[inline(always)]
pub fn rem_checked(a: f32, b: f32) -> Result<f32, &'static str> {
    let ib = whole32(b);
    if ib == 0 {
        return Err("Division by zero");
    }
    let ia = whole32(a);
    if ia == i32::MIN && ib == -1 {
        return Err("illegal numerical operation");
    }
    Ok((ia % ib) as f32)
}

/// `a % b` on 32 bit integers, None when the operation raises a runtime error.
#[inline(always)]
pub fn rem(a: f32, b: f32) -> Option<f32> {
    rem_checked(a, b).ok()
}

/// The 32 bit integer BYOND prints and divides: like `int32`, but nan is the smallest one.
#[inline(always)]
pub fn whole32(n: f32) -> i32 {
    if n.is_nan() { i32::MIN } else { int32(n) }
}

/// The magnitude of a number as an unsigned 32 bit integer, with the same saturation.
pub fn whole_u32(n: f32) -> u32 {
    let whole = (n as i64).unsigned_abs();
    if whole > 1 << 32 { u32::MAX } else { whole as u32 }
}

/// The low 24 bits of a number.
#[inline(always)]
pub fn int24(n: f32) -> i32 {
    int32(n) & MASK
}

/// Past 32 bits BYOND saturates the magnitude instead of wrapping.
#[inline(always)]
fn int32(n: f32) -> i32 {
    let whole = n as i64;
    if whole.unsigned_abs() > 1 << 31 {
        return if whole > 0 { i32::MAX } else { -i32::MAX };
    }
    whole as i32
}

fn count24(count: f32) -> u32 {
    (count as u32).min(MASK as u32) & 31
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_operands_saturate_and_shift_counts_wrap_at_32() {
        for (n, expected) in [
            (-3.0, 0xFF_FFFD), (-1.5, 0xFF_FFFF), (2.9, 2), (16_777_218.0, 2), (2_147_483_520.0, 0xFF_FF80),
            (2_147_483_648.0, 0), (2_147_483_904.0, 0xFF_FFFF), (f32::INFINITY, 0xFF_FFFF),
            (-2_147_483_648.0, 0), (-2_147_483_904.0, 1), (f32::NEG_INFINITY, 1), (f32::NAN, 0),
        ] {
            assert_eq!(int24(n), expected, "{n}");
            assert_eq!(not(n), (0xFF_FFFF - expected) as f32, "~{n}");
        }
        for (count, left, right) in [
            (1.0, 10.0, 2.0), (31.0, 0.0, 0.0), (32.0, 5.0, 5.0), (33.0, 10.0, 2.0), (-1.0, 5.0, 5.0),
            (1.5, 10.0, 2.0), (2_147_483_904.0, 5.0, 5.0), (4_294_967_296.0, 5.0, 5.0),
            (4_294_967_808.0, 0.0, 0.0), (1e10, 0.0, 0.0), (-1e10, 5.0, 5.0), (f32::NAN, 5.0, 5.0),
        ] {
            assert_eq!((shl(5.0, count), shr(5.0, count)), (left, right), "{count}");
        }
    }

    #[test]
    fn compound_and_folded_shifts_have_their_own_rules() {
        assert_eq!((shl(5.0, 16_777_218.0), shr(5.0, 16_777_218.0)), (20.0, 1.0));
        assert_eq!((assign_shl(5.0, 16_777_218.0), fold_shl(5.0, 16_777_218.0)), (0.0, 0.0));
        assert_eq!((shr(-1.0, 24.0), assign_shr(-1.0, 24.0), fold_shr(-1.0, 24.0)), (0.0, 255.0, 0.0));
        assert_eq!((shl(-3.0, 1.0), assign_shl(-3.0, 1.0), fold_shl(-3.0, 1.0)), (16_777_210.0, 16_777_210.0, 0.0));
        assert_eq!((not(-3.0), fold_not(-3.0)), (2.0, 16_777_215.0));
        assert_eq!((not(2_147_483_904.0), fold_not(2_147_483_904.0)), (0.0, 16_776_959.0));
    }

    #[test]
    fn rem_checked_reports_div_zero_and_i32_min_neg_one() {
        assert_eq!(rem_checked(2_147_483_648.0, 7.0), Ok(-2.0));
        assert_eq!(rem_checked(5_000_000_000.0, 7.0), Ok(1.0));
        for divisor in [0.0, 0.5, -0.5] {
            assert_eq!(rem_checked(7.0, divisor), Err("Division by zero"));
            assert_eq!(rem(7.0, divisor), None);
        }
        for dividend in [2_147_483_648.0, -2_147_483_648.0, f32::NAN] {
            assert_eq!(rem_checked(dividend, -1.0), Err("illegal numerical operation"));
            assert_eq!(rem(dividend, -1.0), None);
        }
        assert_eq!(rem_checked(f32::INFINITY, -1.0), Ok(0.0));
        assert_eq!(rem_checked(f32::NEG_INFINITY, -1.0), Ok(0.0));
    }
}
