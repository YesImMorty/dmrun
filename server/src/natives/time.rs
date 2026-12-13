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

pub fn time2text(ts: f64, fmt: &str) -> String {
    // Under a day = a time of day today.
    let ts = if ts < 864_000.0 { (realtime_ds() / 864_000.0).floor() * 864_000.0 + ts } else { ts };
    let secs = (ts / 10.0).floor() as i64;
    let days = secs.div_euclid(86_400) + 10_957; // days since 1970-01-01
    let sod = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let wd = ((days + 3).rem_euclid(7)) as usize; // 1970-01-01 was a Thursday
    let (hh, mm, ss) = (sod / 3600, (sod / 60) % 60, sod % 60);
    let mut out = String::new();
    let b = fmt.as_bytes();
    let mut i = 0;
    let tok = |s: &str, i: usize| fmt[i..].starts_with(s);
    while i < b.len() {
        let (rep, n): (String, usize) = if tok("YYYY", i) {
            (format!("{y:04}"), 4)
        } else if tok("YY", i) {
            (format!("{:02}", y % 100), 2)
        } else if tok("Month", i) {
            (MONTHS[m as usize - 1].to_string(), 5)
        } else if tok("MMMM", i) {
            (MONTHS[m as usize - 1].to_string(), 4)
        } else if tok("MMM", i) {
            (MONTHS[m as usize - 1][..3].to_string(), 3)
        } else if tok("MM", i) {
            (format!("{m:02}"), 2)
        } else if tok("Day", i) {
            (DAYS[wd].to_string(), 3)
        } else if tok("DDDD", i) {
            (DAYS[wd].to_string(), 4)
        } else if tok("DDD", i) {
            (DAYS[wd][..3].to_string(), 3)
        } else if tok("DD", i) {
            (format!("{d:02}"), 2)
        } else if tok("hh", i) {
            (format!("{hh:02}"), 2)
        } else if tok("mm", i) {
            (format!("{mm:02}"), 2)
        } else if tok("ss", i) {
            (format!("{ss:02}"), 2)
        } else {
            let c = fmt[i..].chars().next().unwrap();
            (c.to_string(), c.len_utf8())
        };
        out.push_str(&rep);
        i += n;
    }
    out
}

impl Vm {

    pub(crate) fn ext_time(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "time2text" => {
                let fmt = match a.get(1) {
                    Some(Value::Text(t)) => t.flat().to_string(),
                    _ => "DDD MMM DD hh:mm:ss YYYY".to_string(),
                };
                let tz = a.get(2).and_then(Value::as_num).map(|n| n as f64).unwrap_or_else(timezone_hours);
                Value::str(&time2text_tz(num(a, 0, 0.0) as f64, &fmt, tz))
            }
            _ => return Ok(None),
        }))
    }

}
