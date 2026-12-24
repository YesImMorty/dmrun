use std::time::{SystemTime, UNIX_EPOCH};
use crate::interp::*;
use crate::value::*;
use super::util::num;

const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// BYOND time 0 is 2000-01-01 00:00:00 UTC; units are deciseconds.
pub(crate) const BYOND_EPOCH_UNIX: f64 = 946_684_800.0;

pub fn realtime_ds() -> f64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
    (now - BYOND_EPOCH_UNIX) * 10.0
}

/// The server's offset from UTC in hours (world.timezone), from `date +%z`.
pub fn timezone_hours() -> f64 {
    static TZ: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    *TZ.get_or_init(|| {
        let out = std::process::Command::new("date").arg("+%z").output().ok();
        let s = out.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
        let (sign, digits) = match s.strip_prefix('-') {
            Some(d) => (-1.0, d.to_string()),
            None => (1.0, s.trim_start_matches('+').to_string()),
        };
        if digits.len() != 4 {
            return 0.0;
        }
        let h: f64 = digits[..2].parse().unwrap_or(0.0);
        let m: f64 = digits[2..].parse().unwrap_or(0.0);
        sign * (h + m / 60.0)
    })
}

/// time2text(t, fmt, tz): t is UTC; values under a week (world.timeofday)
/// count from today's UTC midnight; tz (hours, default world.timezone) is added.
pub fn time2text_tz(t: f64, fmt: &str, tz: f64) -> String {
    let abs = if (0.0..7.0 * 864_000.0).contains(&t) { (realtime_ds() / 864_000.0).floor() * 864_000.0 + t } else { t };
    time2text(abs + tz * 36_000.0, fmt)
}

pub fn timeofday_ds() -> f64 {
    realtime_ds() % 864_000.0
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[inline]
fn push_2d(out: &mut String, v: u32) {
    out.push((b'0' + ((v / 10) % 10) as u8) as char);
    out.push((b'0' + (v % 10) as u8) as char);
}

#[inline]
fn push_4d(out: &mut String, y: i64) {
    if (0..10_000).contains(&y) {
        let y = y as u32;
        out.push((b'0' + (y / 1000) as u8) as char);
        out.push((b'0' + ((y / 100) % 10) as u8) as char);
        out.push((b'0' + ((y / 10) % 10) as u8) as char);
        out.push((b'0' + (y % 10) as u8) as char);
    } else {
        use std::fmt::Write as _;
        let _ = write!(out, "{y:04}");
    }
}

pub fn time2text(ts: f64, fmt: &str) -> String {
    // Under a day = a time of day today.
    let ts = if ts < 864_000.0 { (realtime_ds() / 864_000.0).floor() * 864_000.0 + ts } else { ts };
    let secs = (ts / 10.0).floor() as i64;
    let days = secs.div_euclid(86_400) + 10_957; // days since 1970-01-01
    let sod = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let wd = ((days + 3).rem_euclid(7)) as usize; // 1970-01-01 was a Thursday
    let (hh, mm, ss) = ((sod / 3600) as u32, ((sod / 60) % 60) as u32, (sod % 60) as u32);
    let mut out = String::with_capacity(fmt.len() + 16);
    let b = fmt.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let rest = &b[i..];
        match rest[0] {
            b'Y' if rest.starts_with(b"YYYY") => {
                push_4d(&mut out, y);
                i += 4;
            }
            b'Y' if rest.starts_with(b"YY") => {
                push_2d(&mut out, y.rem_euclid(100) as u32);
                i += 2;
            }
            b'M' if rest.starts_with(b"Month") => {
                out.push_str(MONTHS[m as usize - 1]);
                i += 5;
            }
            b'M' if rest.starts_with(b"MMM") => {
                out.push_str(&MONTHS[m as usize - 1][..3]);
                i += 3;
            }
            b'M' if rest.starts_with(b"MM") => {
                push_2d(&mut out, m);
                i += 2;
            }
            b'D' if rest.starts_with(b"Day") => {
                out.push_str(DAYS[wd]);
                i += 3;
            }
            b'D' if rest.starts_with(b"DDD") => {
                out.push_str(&DAYS[wd][..3]);
                i += 3;
            }
            b'D' if rest.starts_with(b"DD") => {
                push_2d(&mut out, d);
                i += 2;
            }
            b'h' if rest.starts_with(b"hh") => {
                push_2d(&mut out, hh);
                i += 2;
            }
            b'm' if rest.starts_with(b"mm") => {
                push_2d(&mut out, mm);
                i += 2;
            }
            b's' if rest.starts_with(b"ss") => {
                push_2d(&mut out, ss);
                i += 2;
            }
            c if c < 0x80 => {
                out.push(c as char);
                i += 1;
            }
            _ => {
                let c = fmt[i..].chars().next().unwrap();
                out.push(c);
                i += c.len_utf8();
            }
        }
    }
    out
}

impl Vm {
    #[inline]
    pub(crate) fn native_time2text(&self, a: &[Value]) -> Value {
        let fmt = match a.get(1) {
            Some(Value::Text(t)) => t.as_str(),
            _ => "DDD MMM DD hh:mm:ss YYYY",
        };
        let tz = a.get(2).and_then(Value::as_num).map(|n| n as f64).unwrap_or_else(timezone_hours);
        Value::str(&time2text_tz(num(a, 0, 0.0) as f64, fmt, tz))
    }

}

#[cfg(test)]
mod tests {
    use super::time2text_tz;

    #[test]
    fn time2text_omits_invented_quad_tokens() {
        let out = time2text_tz(7.0 * 864_000.0 + 10.0, "YYYY YY Month MMMM MMM MM Day DDDD DDD DD hh mm ss", 0.0);
        assert_eq!(out, "2000 00 January JanM Jan 01 Saturday SatD Sat 08 00 00 01");
    }
}
