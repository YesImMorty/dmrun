use dmrun_client_core::animate::{CoreAnimSlice, CoreAnimTrack};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

#[inline]
fn fp_mix(h: &mut u64, v: u64) {
    *h ^= v;
    *h = h.wrapping_mul(0x0000_0100_0000_01B3);
}

#[inline]
fn fp_mix_bytes(h: &mut u64, bytes: &[u8]) {
    fp_mix(h, bytes.len() as u64);
    for &b in bytes {
        fp_mix(h, u64::from(b));
    }
}

fn fp_mix_json(h: &mut u64, v: &Value) {
    match v {
        Value::Null => fp_mix(h, 0),
        Value::Bool(b) => fp_mix(h, 1 + u64::from(*b)),
        Value::Number(n) => {
            fp_mix(h, 3);
            if let Some(f) = n.as_f64() {
                fp_mix(h, f.to_bits());
            } else {
                fp_mix_bytes(h, n.to_string().as_bytes());
            }
        }
        Value::String(s) => {
            fp_mix(h, 4);
            fp_mix_bytes(h, s.as_bytes());
        }
        Value::Array(arr) => {
            fp_mix(h, 5);
            fp_mix(h, arr.len() as u64);
            for item in arr {
                fp_mix_json(h, item);
            }
        }
        Value::Object(map) => {
            fp_mix(h, 6);
            fp_mix(h, map.len() as u64);
            for (k, val) in map {
                fp_mix_bytes(h, k.as_bytes());
                fp_mix_json(h, val);
            }
        }
    }
}

fn anim_tracks_fingerprint(raw: &[AnimTrack]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    fp_mix(&mut h, raw.len() as u64);
    for tr in raw {
        fp_mix(&mut h, tr.s.to_bits());
        fp_mix(&mut h, tr.l.map_or(u64::MAX, |v| v as u32 as u64));
        fp_mix(&mut h, tr.parallel.map_or(2, u64::from));
        if let Some(ref m) = tr.mode {
            fp_mix(&mut h, 1);
            fp_mix_bytes(&mut h, m.as_bytes());
        } else {
            fp_mix(&mut h, 0);
        }
        fp_mix(&mut h, tr.st.len() as u64);
        for st in &tr.st {
            fp_mix(&mut h, u64::from(st.t.to_bits()));
            fp_mix(&mut h, u64::from(st.e));
            fp_mix(&mut h, st.f.map_or(u64::MAX, u64::from));
            fp_mix(&mut h, st.v.len() as u64);
            for item in &st.v {
                fp_mix_json(&mut h, item);
            }
        }
    }
    h
}

/// Lazily pre-parsed `CoreAnimTrack` cache attached to `App` and `AppearanceFilter`.
///
/// Transparent to `PartialEq` / `Debug` / `serde` so `sample_app_at` and `sample_filter_at`
/// parse JSON `AnimTrack`s at most once per appearance instead of allocating at 60–240 Hz.
/// Preserves the already-parsed `Arc<[CoreAnimTrack]>` across `Clone` while still detecting
/// struct-update replacement (`App { an: Some(new), ..old }`) via a lightweight content fingerprint.
#[doc(hidden)]
#[derive(Default)]
pub struct CachedCoreTracks(OnceLock<(AtomicUsize, usize, u64, Arc<[CoreAnimTrack]>)>);

impl CachedCoreTracks {
    #[inline]
    pub(crate) fn get_or_init<'a, F>(&'a self, raw: &[AnimTrack], f: F) -> std::borrow::Cow<'a, [CoreAnimTrack]>
    where
        F: FnOnce() -> Arc<[CoreAnimTrack]>,
    {
        let key_ptr = raw.as_ptr() as usize;
        let key_len = raw.len();
        if let Some((cached_ptr, cached_len, cached_fp, tracks)) = self.0.get() {
            if cached_ptr.load(Ordering::Relaxed) == key_ptr && *cached_len == key_len {
                return std::borrow::Cow::Borrowed(tracks.as_ref());
            }
            if *cached_len == key_len && anim_tracks_fingerprint(raw) == *cached_fp {
                cached_ptr.store(key_ptr, Ordering::Relaxed);
                return std::borrow::Cow::Borrowed(tracks.as_ref());
            }
            // Fallback only if a caller replaced `an` via struct-update (`..other`) or mutation after sampling.
            return std::borrow::Cow::Owned(f().to_vec());
        }
        let (_, _, _, tracks) = self.0.get_or_init(|| {
            (
                AtomicUsize::new(key_ptr),
                key_len,
                anim_tracks_fingerprint(raw),
                f(),
            )
        });
        std::borrow::Cow::Borrowed(tracks.as_ref())
    }
}

impl Clone for CachedCoreTracks {
    #[inline]
    fn clone(&self) -> Self {
        let lock = OnceLock::new();
        if let Some((_, len, fp, tracks)) = self.0.get() {
            let _ = lock.set((AtomicUsize::new(0), *len, *fp, Arc::clone(tracks)));
        }
        Self(lock)
    }
}

impl PartialEq for CachedCoreTracks {
    #[inline]
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl std::fmt::Debug for CachedCoreTracks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CachedCoreTracks")
    }
}

/// Lazily pre-parsed `CoreAnimSlice` cache attached to `App`.
#[doc(hidden)]
#[derive(Default)]
pub struct CachedCoreSlice(OnceLock<Option<CoreAnimSlice>>);

impl CachedCoreSlice {
    #[inline]
    pub(crate) fn get_or_init<F>(&self, f: F) -> Option<CoreAnimSlice>
    where
        F: FnOnce() -> Option<CoreAnimSlice>,
    {
        *self.0.get_or_init(f)
    }
}

impl Clone for CachedCoreSlice {
    #[inline]
    fn clone(&self) -> Self {
        let lock = OnceLock::new();
        if let Some(&val) = self.0.get() {
            let _ = lock.set(val);
        }
        Self(lock)
    }
}

impl PartialEq for CachedCoreSlice {
    #[inline]
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl std::fmt::Debug for CachedCoreSlice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CachedCoreSlice")
    }
}

/// Leniently interpret a JSON integer or finite JSON float (as emitted by DM's `push_json_f32`)
/// as an `i64`.
#[inline]
pub fn json_as_i64(v: &Value) -> Option<i64> {
    if let Some(i) = v.as_i64() {
        Some(i)
    } else if let Some(u) = v.as_u64() {
        i64::try_from(u).ok()
    } else if let Some(f) = v.as_f64() {
        if f.is_finite() {
            Some(f.round() as i64)
        } else {
            None
        }
    } else {
        None
    }
}

/// Leniently interpret a JSON integer or finite JSON float as a `u64`.
#[inline]
pub fn json_as_u64(v: &Value) -> Option<u64> {
    if let Some(u) = v.as_u64() {
        Some(u)
    } else if let Some(i) = v.as_i64() {
        u64::try_from(i).ok()
    } else if let Some(f) = v.as_f64() {
        if f.is_finite() && f >= 0.0 {
            Some(f.round() as u64)
        } else {
            None
        }
    } else {
        None
    }
}

fn de_opt_u8<'de, D>(deserializer: D) -> Result<Option<u8>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(deserializer)?;
    let Some(v) = val else { return Ok(None) };
    match v {
        Value::Null => Ok(None),
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                Ok(Some(u.min(u8::MAX as u64) as u8))
            } else if let Some(i) = n.as_i64() {
                Ok(Some(i.clamp(0, u8::MAX as i64) as u8))
            } else if let Some(f) = n.as_f64().filter(|f| f.is_finite()) {
                Ok(Some(f.round().clamp(0.0, 255.0) as u8))
            } else {
                Err(serde::de::Error::custom("non-finite float for u8"))
            }
        }
        other => Err(serde::de::Error::custom(format!(
            "expected integer or float for u8, got {other}"
        ))),
    }
}

fn de_opt_u8_or_bool<'de, D>(deserializer: D) -> Result<Option<u8>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(deserializer)?;
    let Some(v) = val else { return Ok(None) };
    match v {
        Value::Null => Ok(None),
        Value::Bool(b) => Ok(Some(u8::from(b))),
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                Ok(Some(u.min(u8::MAX as u64) as u8))
            } else if let Some(i) = n.as_i64() {
                Ok(Some(i.clamp(0, u8::MAX as i64) as u8))
            } else if let Some(f) = n.as_f64().filter(|f| f.is_finite()) {
                Ok(Some(f.round().clamp(0.0, 255.0) as u8))
            } else {
                Ok(None)
            }
        }
        _ => Ok(None),
    }
}

fn de_opt_i32<'de, D>(deserializer: D) -> Result<Option<i32>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(deserializer)?;
    let Some(v) = val else { return Ok(None) };
    match v {
        Value::Null => Ok(None),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(Some(i.clamp(i32::MIN as i64, i32::MAX as i64) as i32))
            } else if let Some(u) = n.as_u64() {
                Ok(Some(u.min(i32::MAX as u64) as i32))
            } else if let Some(f) = n.as_f64().filter(|f| f.is_finite()) {
                Ok(Some(f.round().clamp(i32::MIN as f64, i32::MAX as f64) as i32))
            } else {
                Err(serde::de::Error::custom("non-finite float for i32"))
            }
        }
        other => Err(serde::de::Error::custom(format!(
            "expected integer or float for i32, got {other}"
        ))),
    }
}

fn de_opt_u32<'de, D>(deserializer: D) -> Result<Option<u32>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(deserializer)?;
    let Some(v) = val else { return Ok(None) };
    match v {
        Value::Null => Ok(None),
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                Ok(Some(u.min(u32::MAX as u64) as u32))
            } else if let Some(i) = n.as_i64() {
                Ok(Some(i as i32 as u32))
            } else if let Some(f) = n.as_f64().filter(|f| f.is_finite()) {
                if f < 0.0 {
                    Ok(Some((f.round() as i64) as u32))
                } else {
                    Ok(Some(f.round().clamp(0.0, u32::MAX as f64) as u32))
                }
            } else {
                Err(serde::de::Error::custom("non-finite float for u32"))
            }
        }
        other => Err(serde::de::Error::custom(format!(
            "expected integer or float for u32, got {other}"
        ))),
    }
}

fn de_opt_u64<'de, D>(deserializer: D) -> Result<Option<u64>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(deserializer)?;
    let Some(v) = val else { return Ok(None) };
    match v {
        Value::Null => Ok(None),
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                Ok(Some(u))
            } else if let Some(i) = n.as_i64() {
                Ok(Some(i.max(0) as u64))
            } else if let Some(f) = n.as_f64().filter(|f| f.is_finite()) {
                Ok(Some(f.round().max(0.0) as u64))
            } else {
                Err(serde::de::Error::custom("non-finite float for u64"))
            }
        }
        other => Err(serde::de::Error::custom(format!(
            "expected integer or float for u64, got {other}"
        ))),
    }
}

fn de_opt_bool<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(deserializer)?;
    let Some(v) = val else { return Ok(None) };
    match v {
        Value::Null => Ok(None),
        Value::Bool(b) => Ok(Some(b)),
        Value::Number(n) => Ok(Some(n.as_f64().unwrap_or(0.0) != 0.0)),
        other => Err(serde::de::Error::custom(format!(
            "expected bool or number, got {other}"
        ))),
    }
}

fn de_u64<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(de_opt_u64(deserializer)?.unwrap_or(0))
}

fn de_u32<'de, D>(deserializer: D) -> Result<u32, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(de_opt_u32(deserializer)?.unwrap_or(0))
}

fn de_opt_u8_clamped<'de, D>(deserializer: D) -> Result<Option<u8>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(de_opt_i32(deserializer)?.map(|v| v.clamp(0, 255) as u8))
}

fn de_i32<'de, D>(deserializer: D) -> Result<i32, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(de_opt_i32(deserializer)?.unwrap_or(0))
}

fn de_opt_f32<'de, D>(deserializer: D) -> Result<Option<f32>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(deserializer)?;
    let Some(v) = val else { return Ok(None) };
    match v {
        Value::Null => Ok(None),
        Value::Number(n) => Ok(Some(n.as_f64().unwrap_or(0.0) as f32)),
        other => Err(serde::de::Error::custom(format!(
            "expected number for f32, got {other}"
        ))),
    }
}

fn de_f32_or_zero<'de, D>(deserializer: D) -> Result<f32, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(de_opt_f32(deserializer)?.unwrap_or(0.0))
}

/// 2D BYOND affine matrix `[a, b, c, d, e, f]` where `x' = a*x + b*y + c`, `y' = d*x + e*y + f`.
pub type WireTransform = [f32; 6];

/// Color string (`"#rrggbb"` / `"#rrggbbaa"`) or BYOND color matrix (9..=20 floats or 3..=5 hex rows).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum WireColor {
    Hex(String),
    Matrix(Vec<WireColorEntry>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum WireColorEntry {
    Num(f32),
    Str(String),
    Null,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ThresholdValue {
    Color(WireColor),
    Num(f32),
}

fn de_lenient_opt_string<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(deserializer)?;
    Ok(match val {
        Some(Value::String(s)) => Some(s),
        _ => None,
    })
}

fn de_lenient_opt_f32<'de, D>(deserializer: D) -> Result<Option<f32>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(deserializer)?;
    Ok(match val {
        Some(Value::Number(n)) => n
            .as_f64()
            .filter(|f| f.is_finite())
            .map(|f| f as f32),
        Some(Value::String(s)) => s.trim().parse::<f32>().ok().filter(|f| f.is_finite()),
        _ => None,
    })
}

fn de_lenient_opt_u32<'de, D>(deserializer: D) -> Result<Option<u32>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(deserializer)?;
    Ok(match val {
        Some(Value::Number(n)) => {
            if let Some(u) = n.as_u64() {
                Some(u.min(u32::MAX as u64) as u32)
            } else if let Some(i) = n.as_i64() {
                Some(i as i32 as u32)
            } else if let Some(f) = n.as_f64().filter(|f| f.is_finite()) {
                if f < 0.0 {
                    Some((f.round() as i64) as u32)
                } else {
                    Some(f.round().clamp(0.0, u32::MAX as f64) as u32)
                }
            } else {
                None
            }
        }
        Some(Value::String(s)) => s
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|f| f.is_finite())
            .map(|f| f.round().clamp(0.0, u32::MAX as f64) as u32),
        _ => None,
    })
}

fn de_lenient_opt_u8<'de, D>(deserializer: D) -> Result<Option<u8>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(deserializer)?;
    Ok(match val {
        Some(Value::Number(n)) => {
            if let Some(u) = n.as_u64() {
                Some(u.min(u8::MAX as u64) as u8)
            } else if let Some(i) = n.as_i64() {
                Some(i.clamp(0, u8::MAX as i64) as u8)
            } else if let Some(f) = n.as_f64().filter(|f| f.is_finite()) {
                Some(f.round().clamp(0.0, 255.0) as u8)
            } else {
                None
            }
        }
        Some(Value::String(s)) => s
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|f| f.is_finite())
            .map(|f| f.round().clamp(0.0, 255.0) as u8),
        _ => None,
    })
}

fn de_lenient_opt_transform<'de, D>(deserializer: D) -> Result<Option<WireTransform>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(deserializer)?;
    let Some(Value::Array(arr)) = val else {
        return Ok(None);
    };
    if arr.len() != 6 {
        return Ok(None);
    }
    let mut out = [0.0f32; 6];
    for (slot, item) in out.iter_mut().zip(arr.iter()) {
        let Some(f) = item.as_f64().filter(|f| f.is_finite()) else {
            return Ok(None);
        };
        *slot = f as f32;
    }
    Ok(Some(out))
}

fn parse_lenient_wire_color(v: Value) -> Option<WireColor> {
    match v {
        Value::String(s) => Some(WireColor::Hex(s)),
        Value::Array(arr) => {
            let entries: Vec<WireColorEntry> = arr
                .into_iter()
                .map(|item| match item {
                    Value::Number(n) => match n.as_f64().filter(|f| f.is_finite()) {
                        Some(f) => WireColorEntry::Num(f as f32),
                        None => WireColorEntry::Null,
                    },
                    Value::String(s) => WireColorEntry::Str(s),
                    _ => WireColorEntry::Null,
                })
                .collect();
            Some(WireColor::Matrix(entries))
        }
        _ => None,
    }
}

fn de_lenient_opt_wire_color<'de, D>(deserializer: D) -> Result<Option<WireColor>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(deserializer)?;
    Ok(val.and_then(parse_lenient_wire_color))
}

fn de_lenient_opt_threshold<'de, D>(deserializer: D) -> Result<Option<ThresholdValue>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(deserializer)?;
    Ok(match val {
        Some(Value::Number(n)) => n
            .as_f64()
            .filter(|f| f.is_finite())
            .map(|f| ThresholdValue::Num(f as f32)),
        Some(other) => parse_lenient_wire_color(other).map(ThresholdValue::Color),
        None => None,
    })
}

/// Wire appearance filter (`app.filters[]`).
///
/// Uses resilient per-field deserializers so unexpected `null`s, non-6-element `transform`
/// arrays, or dynamic DM value types degrade gracefully to `None` instead of breaking view decode.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AppearanceFilter {
    #[serde(rename = "type", default, deserialize_with = "de_lenient_opt_string")]
    pub filter_type: Option<String>,
    #[serde(default, deserialize_with = "de_lenient_opt_f32")]
    pub x: Option<f32>,
    #[serde(default, deserialize_with = "de_lenient_opt_f32")]
    pub y: Option<f32>,
    #[serde(default, deserialize_with = "de_lenient_opt_u32")]
    pub flags: Option<u32>,
    #[serde(default, deserialize_with = "de_lenient_opt_f32")]
    pub size: Option<f32>,
    #[serde(default, deserialize_with = "de_lenient_opt_f32")]
    pub offset: Option<f32>,
    #[serde(default, deserialize_with = "de_lenient_opt_string")]
    pub icon: Option<String>,
    #[serde(default, deserialize_with = "de_lenient_opt_string")]
    pub render_source: Option<String>,
    #[serde(default, deserialize_with = "de_lenient_opt_u8")]
    pub blend_mode: Option<u8>,
    #[serde(default, deserialize_with = "de_lenient_opt_transform")]
    pub transform: Option<WireTransform>,
    #[serde(default, deserialize_with = "de_lenient_opt_wire_color")]
    pub color: Option<WireColor>,
    #[serde(default, deserialize_with = "de_lenient_opt_u8")]
    pub space: Option<u8>,
    #[serde(default, deserialize_with = "de_lenient_opt_threshold")]
    pub threshold: Option<ThresholdValue>,
    #[serde(default, deserialize_with = "de_lenient_opt_f32")]
    pub alpha: Option<f32>,
    #[serde(default, deserialize_with = "de_lenient_opt_f32")]
    pub repeat: Option<f32>,
    #[serde(default, deserialize_with = "de_lenient_opt_f32")]
    pub radius: Option<f32>,
    #[serde(default, deserialize_with = "de_lenient_opt_f32")]
    pub falloff: Option<f32>,
    #[serde(default, deserialize_with = "de_lenient_opt_f32")]
    pub density: Option<f32>,
    #[serde(default, deserialize_with = "de_lenient_opt_f32")]
    pub factor: Option<f32>,
    #[serde(default)]
    pub an: Option<Vec<AnimTrack>>,
    #[doc(hidden)]
    #[serde(skip)]
    pub cached_an: CachedCoreTracks,
}

/// Animation track / step definitions (`app.an`, `app.as`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AnimStep {
    #[serde(default, deserialize_with = "de_f32_or_zero")]
    pub t: f32,
    #[serde(default, deserialize_with = "de_u32")]
    pub e: u32,
    #[serde(default, deserialize_with = "de_opt_u32")]
    pub f: Option<u32>,
    #[serde(default)]
    pub v: Vec<Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AnimTrack {
    #[serde(default)]
    pub s: f64,
    #[serde(default)]
    pub st: Vec<AnimStep>,
    #[serde(default, deserialize_with = "de_opt_i32")]
    pub l: Option<i32>,
    #[serde(default, deserialize_with = "de_opt_bool")]
    pub parallel: Option<bool>,
    #[serde(default)]
    pub mode: Option<String>,
}

/// DMRun appearance tree matching `client/src/protocol.ts` and `server/src/appearance.rs`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct App {
    #[serde(default, deserialize_with="de_flag", skip_serializing_if="Option::is_none")]
    pub density: Option<bool>,
    #[serde(default, deserialize_with="de_flag", skip_serializing_if="Option::is_none")]
    pub opacity: Option<bool>,
    /// Icon file path (`icons/...dmi`).
    #[serde(default)]
    pub i: Option<String>,
    /// Icon state name.
    #[serde(default)]
    pub s: Option<String>,
    /// Direction bitmask (`1=N, 2=S, 4=E, 8=W, ...`).
    #[serde(default, deserialize_with = "de_opt_u8")]
    pub d: Option<u8>,
    /// Layer (negative = float layer relative to parent).
    #[serde(default)]
    pub l: Option<f32>,
    /// Plane (`<= -32767` = `FLOAT_PLANE`, inherits parent).
    #[serde(default, deserialize_with = "de_opt_i32")]
    pub p: Option<i32>,
    /// `pixel_x` (includes physical `step_x`).
    #[serde(default)]
    pub x: Option<f32>,
    /// `pixel_y` (includes physical `step_y`).
    #[serde(default)]
    pub y: Option<f32>,
    /// Physical `step_x`/`step_y` already folded into `x`/`y`.
    #[serde(default)]
    pub step: Option<[f32; 2]>,
    /// `pixel_w`.
    #[serde(default)]
    pub w: Option<f32>,
    /// `pixel_z`.
    #[serde(default)]
    pub z: Option<f32>,
    /// Alpha `0..=255`.
    #[serde(default)]
    pub a: Option<f32>,
    /// Color tint or 4x5 color matrix.
    #[serde(default)]
    pub c: Option<WireColor>,
    /// `appearance_flags` (`RESET_COLOR=2, RESET_ALPHA=4, RESET_TRANSFORM=8, KEEP_TOGETHER=32, KEEP_APART=64`).
    #[serde(default, deserialize_with = "de_opt_u32")]
    pub f: Option<u32>,
    /// `blend_mode` (`0=default, 1=overlay, 2=add, 3=subtract, 4=multiply, 5=inset`).
    #[serde(default, deserialize_with = "de_opt_u8")]
    pub b: Option<u8>,
    /// `render_source`.
    #[serde(default)]
    pub rs: Option<String>,
    /// `render_target`.
    #[serde(default)]
    pub rt: Option<String>,
    /// 2D affine `transform`.
    #[serde(default)]
    pub tr: Option<WireTransform>,
    /// Appearance filters.
    #[serde(default)]
    pub filters: Option<Vec<AppearanceFilter>>,
    /// `mouse_opacity` (`0`, `1`, `2`).
    #[serde(default, deserialize_with = "de_opt_u8")]
    pub m: Option<u8>,
    /// `maptext` HTML.
    #[serde(default)]
    pub mt: Option<String>,
    /// Animation tracks.
    #[serde(default)]
    pub an: Option<Vec<AnimTrack>>,
    /// Animation slice metadata.
    #[serde(rename = "as", default)]
    pub anim_slice: Option<Value>,
    /// Particle emitter spec.
    #[serde(default)]
    pub particles: Option<Value>,
    /// Eligible for surface memory snapshot.
    #[serde(default, deserialize_with = "de_opt_bool")]
    pub surface: Option<bool>,
    /// Visual-contents particle owner ID.
    #[serde(default, deserialize_with = "de_opt_u64")]
    pub oid: Option<u64>,
    /// Visual-contents click target ID.
    #[serde(default, deserialize_with = "de_opt_u64")]
    pub vi: Option<u64>,
    /// Visual-contents turf tracking ID (independent of `VIS_INHERIT_ID` / click `vi`).
    #[serde(
        default,
        deserialize_with = "de_opt_u64",
        skip_serializing_if = "Option::is_none"
    )]
    pub ti: Option<u64>,
    /// Physical tile+step anchor `[x, y]` for turf-projected `vis_contents` (excludes visual `pixel_x/y/w/z`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub va: Option<[f32; 2]>,
    /// Visual-contents movable glide speed (`px/tick`, `0` = auto, `-1` = `NO_STEPS`).
    #[serde(default, deserialize_with = "de_lenient_opt_f32")]
    pub gs: Option<f32>,
    /// Active BYOND `mouse_drag_pointer` indicator (`1` when draggable).
    #[serde(
        default,
        deserialize_with = "de_opt_u8_or_bool",
        skip_serializing_if = "Option::is_none"
    )]
    pub dp: Option<u8>,
    /// `maptext_width`, `maptext_height`, `maptext_x`, `maptext_y`.
    #[serde(default)]
    pub mw: Option<f32>,
    #[serde(default)]
    pub mh: Option<f32>,
    #[serde(default)]
    pub mx: Option<f32>,
    #[serde(default)]
    pub my: Option<f32>,
    /// Overlays.
    #[serde(default)]
    pub o: Option<Vec<App>>,
    /// Underlays.
    #[serde(default)]
    pub u: Option<Vec<App>>,
    /// Lazily pre-parsed `an` animation tracks (zero JSON parsing/allocations per render frame).
    #[doc(hidden)]
    #[serde(skip)]
    pub cached_an: CachedCoreTracks,
    /// Lazily pre-parsed `anim_slice` metadata.
    #[doc(hidden)]
    #[serde(skip)]
    pub cached_slice: CachedCoreSlice,
}

/// Per-atom mutable pose override updated by compact `PoseDelta` packets and fractional
/// eye-step patching without calling `Arc::make_mut(&mut row.app)` on shared appearance slots.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PoseOverride {
    pub dir: Option<u8>,
    pub pixel_x: Option<f32>,
    pub pixel_y: Option<f32>,
    pub step: Option<[f32; 2]>,
}

/// Decoded world atom row from `view.atoms` / `view_delta.atoms`.
///
/// Preserves all 12 positional fields including `loc_plane` at index 11 (Bug 8:
/// `FLOAT_PLANE` images in `client.images` must inherit their `loc`'s effective plane!).
#[derive(Debug, Clone, PartialEq)]
pub struct AtomRow {
    pub id: u64,
    pub x: i32,
    pub y: i32,
    /// `0 = turf`, `1 = obj/movable`, `2 = mob`.
    pub rank: u8,
    pub name: Arc<str>,
    pub app: Arc<App>,
    /// Pixels per tick (`0` = auto, `-1` = `NO_STEPS`).
    pub glide: Option<f32>,
    /// Visual/click loc ID for `client.images`.
    pub loc: Option<u64>,
    pub anchor_x: Option<f32>,
    pub anchor_y: Option<f32>,
    pub loc_mouse: Option<u8>,
    /// Index 11: effective plane of `loc` for `FLOAT_PLANE` images.
    pub loc_plane: Option<i32>,
    /// Mutable per-atom pose override (`PoseDelta` / fractional eye step) kept off `Arc<App>`.
    pub pose: Option<PoseOverride>,
}

impl AtomRow {
    #[inline]
    pub fn effective_dir(&self) -> Option<u8> {
        match self.pose {
            Some(p) => p.dir,
            None => self.app.d,
        }
    }

    #[inline]
    pub fn effective_px(&self) -> Option<f32> {
        match self.pose {
            Some(p) => p.pixel_x,
            None => self.app.x,
        }
    }

    #[inline]
    pub fn effective_py(&self) -> Option<f32> {
        match self.pose {
            Some(p) => p.pixel_y,
            None => self.app.y,
        }
    }

    #[inline]
    pub fn effective_step(&self) -> Option<[f32; 2]> {
        match self.pose {
            Some(p) => p.step,
            None => self.app.step,
        }
    }

    #[inline]
    pub fn effective_step_x(&self) -> f32 {
        self.effective_step().map_or(0.0, |s| s[0])
    }

    #[inline]
    pub fn effective_step_y(&self) -> f32 {
        self.effective_step().map_or(0.0, |s| s[1])
    }
}

pub use dmrun_client_core::view_delta::PoseDelta;

/// Decoded HUD screen object `[id, screen_loc, name, app]`.
#[derive(Debug, Clone, PartialEq)]
pub struct ScreenObjRow {
    pub id: u64,
    pub screen_loc: Arc<str>,
    pub name: Arc<str>,
    pub app: Arc<App>,
}

/// Element of `atom_runs` / `screen_runs`: either a raw object ID or `[start, length]`
/// slice copied from the previous frame's order array.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderRun {
    Id(u64),
    Range { start: usize, len: usize },
}

/// Bitmask recording which optional fields were explicitly present when a `SoundCue`
/// was deserialized from wire JSON.
///
/// Transparent to `PartialEq` so direct Rust struct literals (`..Default::default()`)
/// compare equal to deserialized cues with identical field values, and respected by
/// `SoundCue`'s `Serialize` implementation so recorded POV replays preserve partial
/// `SOUND_UPDATE` omission semantics.
#[doc(hidden)]
#[derive(Clone, Copy, Default)]
pub struct SoundCueFields(u16);

impl SoundCueFields {
    const DESERIALIZED: u16 = 1 << 0;
    const CHANNEL: u16 = 1 << 1;
    const VOLUME: u16 = 1 << 2;
    const REPEAT: u16 = 1 << 3;
    const WAIT: u16 = 1 << 4;
    const FREQUENCY: u16 = 1 << 5;
    const PAN: u16 = 1 << 6;
    const PRIORITY: u16 = 1 << 7;
    const STATUS: u16 = 1 << 8;
    const X: u16 = 1 << 9;
    const Y: u16 = 1 << 10;
    const Z: u16 = 1 << 11;
    const FALLOFF: u16 = 1 << 12;
    const OFFSET: u16 = 1 << 13;
    const ENVIRONMENT: u16 = 1 << 14;

    #[inline]
    pub const fn is_deserialized(self) -> bool {
        (self.0 & Self::DESERIALIZED) != 0
    }

    #[inline]
    pub const fn has_channel(self) -> bool {
        (self.0 & Self::CHANNEL) != 0
    }

    #[inline]
    pub const fn has_volume(self) -> bool {
        (self.0 & Self::VOLUME) != 0
    }

    #[inline]
    pub const fn has_repeat(self) -> bool {
        (self.0 & Self::REPEAT) != 0
    }

    #[inline]
    pub const fn has_wait(self) -> bool {
        (self.0 & Self::WAIT) != 0
    }

    #[inline]
    pub const fn has_frequency(self) -> bool {
        (self.0 & Self::FREQUENCY) != 0
    }

    #[inline]
    pub const fn has_pan(self) -> bool {
        (self.0 & Self::PAN) != 0
    }

    #[inline]
    pub const fn has_priority(self) -> bool {
        (self.0 & Self::PRIORITY) != 0
    }

    #[inline]
    pub const fn has_status(self) -> bool {
        (self.0 & Self::STATUS) != 0
    }

    #[inline]
    pub const fn has_x(self) -> bool {
        (self.0 & Self::X) != 0
    }

    #[inline]
    pub const fn has_y(self) -> bool {
        (self.0 & Self::Y) != 0
    }

    #[inline]
    pub const fn has_z(self) -> bool {
        (self.0 & Self::Z) != 0
    }

    #[inline]
    pub const fn has_pos(self) -> bool {
        (self.0 & (Self::X | Self::Y | Self::Z)) != 0
    }

    #[inline]
    pub const fn has_falloff(self) -> bool {
        (self.0 & Self::FALLOFF) != 0
    }

    #[inline]
    pub const fn has_offset(self) -> bool {
        (self.0 & Self::OFFSET) != 0
    }

    #[inline]
    pub const fn has_environment(self) -> bool {
        (self.0 & Self::ENVIRONMENT) != 0
    }
}

impl PartialEq for SoundCueFields {
    #[inline]
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl std::fmt::Debug for SoundCueFields {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SoundCueFields({:#06x})", self.0)
    }
}

/// Sound cue delivered by `{ t: "sound", ... }`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SoundCue {
    pub category: Option<String>,
    pub file: Option<String>,
    pub channel: i32,
    pub volume: f32,
    pub repeat: i32,
    pub wait: bool,
    pub frequency: f32,
    pub pan: f32,
    pub priority: u8,
    pub status: u32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub falloff: f32,
    pub offset: f32,
    pub environment: i32,
    /// Presence bitmask populated during JSON deserialization so partial `SOUND_UPDATE`
    /// cues preserve omitted channel parameters instead of clobbering them with defaults.
    #[doc(hidden)]
    pub present_fields: SoundCueFields,
}

#[derive(Deserialize)]
struct RawSoundCue {
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    file: Option<String>,
    #[serde(default, deserialize_with = "de_opt_i32")]
    channel: Option<i32>,
    #[serde(default, deserialize_with = "de_opt_f32")]
    volume: Option<f32>,
    #[serde(default, deserialize_with = "de_opt_i32")]
    repeat: Option<i32>,
    #[serde(default, deserialize_with = "de_opt_bool")]
    wait: Option<bool>,
    #[serde(default, deserialize_with = "de_opt_f32")]
    frequency: Option<f32>,
    #[serde(default, deserialize_with = "de_opt_f32")]
    pan: Option<f32>,
    #[serde(default, deserialize_with = "de_opt_u8_clamped")]
    priority: Option<u8>,
    #[serde(default, deserialize_with = "de_opt_u32")]
    status: Option<u32>,
    #[serde(default, deserialize_with = "de_opt_f32")]
    x: Option<f32>,
    #[serde(default, deserialize_with = "de_opt_f32")]
    y: Option<f32>,
    #[serde(default, deserialize_with = "de_opt_f32")]
    z: Option<f32>,
    #[serde(default, deserialize_with = "de_opt_f32")]
    falloff: Option<f32>,
    #[serde(default, deserialize_with = "de_opt_f32")]
    offset: Option<f32>,
    #[serde(default, deserialize_with = "de_opt_i32")]
    environment: Option<i32>,
}

impl<'de> Deserialize<'de> for SoundCue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = RawSoundCue::deserialize(deserializer)?;
        let mut mask = SoundCueFields::DESERIALIZED;
        if raw.channel.is_some() {
            mask |= SoundCueFields::CHANNEL;
        }
        if raw.volume.is_some() {
            mask |= SoundCueFields::VOLUME;
        }
        if raw.repeat.is_some() {
            mask |= SoundCueFields::REPEAT;
        }
        if raw.wait.is_some() {
            mask |= SoundCueFields::WAIT;
        }
        if raw.frequency.is_some() {
            mask |= SoundCueFields::FREQUENCY;
        }
        if raw.pan.is_some() {
            mask |= SoundCueFields::PAN;
        }
        if raw.priority.is_some() {
            mask |= SoundCueFields::PRIORITY;
        }
        if raw.status.is_some() {
            mask |= SoundCueFields::STATUS;
        }
        if raw.x.is_some() {
            mask |= SoundCueFields::X;
        }
        if raw.y.is_some() {
            mask |= SoundCueFields::Y;
        }
        if raw.z.is_some() {
            mask |= SoundCueFields::Z;
        }
        if raw.falloff.is_some() {
            mask |= SoundCueFields::FALLOFF;
        }
        if raw.offset.is_some() {
            mask |= SoundCueFields::OFFSET;
        }
        if raw.environment.is_some() {
            mask |= SoundCueFields::ENVIRONMENT;
        }
        Ok(Self {
            category: raw.category,
            file: raw.file,
            channel: raw.channel.unwrap_or(0),
            volume: raw.volume.unwrap_or_else(default_volume),
            repeat: raw.repeat.unwrap_or(0),
            wait: raw.wait.unwrap_or(false),
            frequency: raw.frequency.unwrap_or(0.0),
            pan: raw.pan.unwrap_or(0.0),
            priority: raw.priority.unwrap_or(0),
            status: raw.status.unwrap_or(0),
            x: raw.x.unwrap_or(0.0),
            y: raw.y.unwrap_or(0.0),
            z: raw.z.unwrap_or(0.0),
            falloff: raw.falloff.unwrap_or(0.0),
            offset: raw.offset.unwrap_or(0.0),
            environment: raw.environment.unwrap_or(0),
            present_fields: SoundCueFields(mask),
        })
    }
}

impl Serialize for SoundCue {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(None)?;
        let deser = self.present_fields.is_deserialized();
        if let Some(ref cat) = self.category {
            map.serialize_entry("category", cat)?;
        }
        if let Some(ref file) = self.file {
            map.serialize_entry("file", file)?;
        }
        if if deser {
            self.present_fields.has_channel()
        } else {
            self.channel != 0
        } {
            map.serialize_entry("channel", &self.channel)?;
        }
        if !deser || self.present_fields.has_volume() {
            map.serialize_entry("volume", &self.volume)?;
        }
        if if deser {
            self.present_fields.has_repeat()
        } else {
            self.repeat != 0
        } {
            map.serialize_entry("repeat", &self.repeat)?;
        }
        if if deser {
            self.present_fields.has_wait()
        } else {
            self.wait
        } {
            map.serialize_entry("wait", &self.wait)?;
        }
        if if deser {
            self.present_fields.has_frequency()
        } else {
            self.frequency != 0.0
        } {
            map.serialize_entry("frequency", &self.frequency)?;
        }
        if if deser {
            self.present_fields.has_pan()
        } else {
            self.pan != 0.0
        } {
            map.serialize_entry("pan", &self.pan)?;
        }
        if if deser {
            self.present_fields.has_priority()
        } else {
            self.priority != 0
        } {
            map.serialize_entry("priority", &self.priority)?;
        }
        if if deser {
            self.present_fields.has_status()
        } else {
            self.status != 0
        } {
            map.serialize_entry("status", &self.status)?;
        }
        if if deser {
            self.present_fields.has_x()
        } else {
            self.x != 0.0
        } {
            map.serialize_entry("x", &self.x)?;
        }
        if if deser {
            self.present_fields.has_y()
        } else {
            self.y != 0.0
        } {
            map.serialize_entry("y", &self.y)?;
        }
        if if deser {
            self.present_fields.has_z()
        } else {
            self.z != 0.0
        } {
            map.serialize_entry("z", &self.z)?;
        }
        if if deser {
            self.present_fields.has_falloff()
        } else {
            self.falloff != 0.0
        } {
            map.serialize_entry("falloff", &self.falloff)?;
        }
        if if deser {
            self.present_fields.has_offset()
        } else {
            self.offset != 0.0
        } {
            map.serialize_entry("offset", &self.offset)?;
        }
        if if deser {
            self.present_fields.has_environment()
        } else {
            self.environment != 0
        } {
            map.serialize_entry("environment", &self.environment)?;
        }
        map.end()
    }
}

fn default_volume() -> f32 {
    100.0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatPanel {
    pub name: String,
    pub lines: Vec<(String, String, Option<u64>)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptMsg {
    pub id: u64,
    pub kind: String,
    pub message: String,
    pub title: String,
    pub choices: Vec<String>,
    pub labels: Vec<String>,
    pub cancelable: bool,
    pub default: Option<String>,
    pub upload_token: Option<String>,
    pub max_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlickMsg {
    pub id: u64,
    pub kind: String,
    pub value: String,
    pub icon: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WingetMsg {
    pub id: u64,
    pub controls: Vec<String>,
    pub props: Vec<String>,
}

/// Custom map pointer cursor payload (`client.mouse_pointer_icon`), matching
/// `client/src/map-cursor.ts::MapCursorSpec`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MapCursorSpec {
    pub icon: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(default, rename = "hotspotX", skip_serializing_if = "Option::is_none")]
    pub hotspot_x: Option<f32>,
    #[serde(default, rename = "hotspotY", skip_serializing_if = "Option::is_none")]
    pub hotspot_y: Option<f32>,
}

/// Verb entry inside a right-click `context_menu` item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextMenuVerb {
    #[serde(default, deserialize_with = "de_u64")]
    pub holder: u64,
    #[serde(default)]
    pub proc: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub cat: String,
}

/// Atom entry inside a right-click `context_menu` payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextMenuItem {
    #[serde(default, deserialize_with = "de_u64")]
    pub id: u64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub verbs: Vec<ContextMenuVerb>,
}

/// Server-to-client right-click context menu payload (`t: "context_menu"`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextMenuMsg {
    #[serde(default, deserialize_with = "de_u64")]
    pub request: u64,
    #[serde(default, deserialize_with = "de_i32")]
    pub x: i32,
    #[serde(default, deserialize_with = "de_i32")]
    pub y: i32,
    #[serde(default)]
    pub items: Vec<ContextMenuItem>,
}

/// Server `client.MeasureText(text, style, width)` request (`t: "measure"`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeasureMsg {
    pub id: u64,
    pub text: String,
    pub style: String,
    pub width: f32,
}

/// Server `client.RenderIcon(object)` request (`t: "render_icon"`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RenderIconMsg {
    pub id: u64,
    pub app: App,
}

/// One active playing sound entry reported back in `client.SoundQuery()` replies
/// (matches `client/src/sound.ts::SoundState` and `server/src/natives/dispatch_method.rs`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SoundQueryState {
    pub file: String,
    pub channel: i32,
    pub repeat: i32,
    pub status: u32,
    pub offset: f64,
    pub len: f64,
    pub wait: f64,
}

/// Returns `true` when a DMRun server packet tag `"t"` belongs to the UI/Shell domain and
/// should be forwarded verbatim to the Unified Native UI Shell (`UiBridgeHandle`).
pub fn is_ui_bridge_packet_tag(tag: &str) -> bool {
    matches!(
        tag,
        "skin"
            | "browse"
            | "browse_rsc"
            | "output"
            | "msg"
            | "out"
            | "chat"
            | "winset"
            | "winclone"
            | "winget"
            | "cache_scope"
            | "world_cache_scope"
            | "font_resource"
            | "inspect_reply"
            | "statpanels"
            | "verbs"
            | "prompt"
            | "context_menu"
            | "popup_mode"
            | "map_cursor"
            | "link"
            | "ftp"
            | "run"
            | "render_icon"
            | "measure"
            | "reboot"
            | "replaced"
            | "denied"
            | "reload_skin"
            | "reload_assets"
            | "locale"
            | "byond_ad"
    )
}

/// Returns `true` when a raw JSON server message should be forwarded verbatim to `UiBridgeHandle`.
pub fn is_ui_bridge_packet(val: &Value) -> bool {
    val.get("t")
        .and_then(Value::as_str)
        .is_some_and(is_ui_bridge_packet_tag)
}

/// Parsed server-to-client DMRun protocol packet.
#[derive(Debug, Clone)]
pub enum ServerPacket {
    /// Raw JSON `view` or `view_delta` frame ready for `ViewAppearances::decode_packet`.
    RawView(Value),
    ChatOutput {
        control: Option<String>,
        text: String,
    },
    Browse {
        options: String,
        html: String,
    },
    BrowseRsc {
        name: String,
        url: Option<String>,
        data: Option<String>,
    },
    CacheScope {
        id: String,
        world: bool,
    },
    FontResource {
        file: String,
        name: String,
    },
    Winset {
        control: String,
        params: String,
    },
    Winclone {
        src: String,
        id: String,
    },
    Winget(WingetMsg),
    Verbs(Vec<String>),
    StatPanels {
        active: Option<String>,
        panels: Vec<StatPanel>,
    },
    Sound(SoundCue),
    Preload {
        file: String,
        keep_time: i32,
    },
    Skin(Value),
    Ping {
        id: u64,
        ts: f64,
    },
    Pong {
        id: u64,
        ts: f64,
    },
    Prompt(PromptMsg),
    Reboot,
    Replaced,
    Flick(FlickMsg),
    Animate(Value),
    Token {
        key: String,
        token: String,
    },
    Denied {
        reason: String,
        message: Option<String>,
    },
    Clock {
        wt: f64,
        tl: f64,
    },
    MapFormat {
        format: i32,
    },
    Link(String),
    MapCursor(Option<MapCursorSpec>),
    ContextMenu(ContextMenuMsg),
    PopupMode {
        enabled: bool,
    },
    Measure(MeasureMsg),
    SoundQuery {
        id: u64,
    },
    RenderIcon(RenderIconMsg),
    Locale(String),
    ReloadAssets {
        paths: Vec<String>,
        rev: u64,
    },
    ReloadSkin {
        rev: u64,
    },
    Ftp {
        url: String,
        name: String,
    },
    Run {
        url: String,
        name: String,
    },
    Stats(Value),
    Unknown(String, Value),
}

impl ServerPacket {
    /// Parse any DMRun JSON server packet (handles both canonical tags like `"msg"`/`"output"`
    /// and legacy/alias tags like `"out"`/`"chat"`/`"browse_rsc"`/`"animate"`).
    pub fn from_json_str(text: &str) -> Result<Self, serde_json::Error> {
        let v: Value = serde_json::from_str(text)?;
        Ok(Self::from_value(v))
    }

    pub fn from_value(v: Value) -> Self {
        let tag = v
            .get("t")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        match tag.as_str() {
            "view" | "view_delta" => Self::RawView(v),
            "msg" | "out" | "chat" => Self::ChatOutput {
                control: v.get("control").and_then(Value::as_str).map(str::to_owned),
                text: v
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            },
            "output" => Self::ChatOutput {
                control: v.get("control").and_then(Value::as_str).map(str::to_owned),
                text: v
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            },
            "browse" => Self::Browse {
                options: v
                    .get("options")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                html: v
                    .get("html")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            },
            "browse_rsc" => Self::BrowseRsc {
                name: v
                    .get("name")
                    .or_else(|| v.get("file"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                url: v.get("url").and_then(Value::as_str).map(str::to_owned),
                data: v.get("data").and_then(Value::as_str).map(str::to_owned),
            },
            "cache_scope" | "world_cache_scope" => Self::CacheScope {
                id: v
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                world: tag == "world_cache_scope",
            },
            "font_resource" => Self::FontResource {
                file: v
                    .get("file")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                name: v
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            },
            "winset" => Self::Winset {
                control: v
                    .get("control")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                params: v
                    .get("params")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            },
            "winclone" => Self::Winclone {
                src: v
                    .get("src")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                id: v
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            },
            "winget" => {
                let id = v.get("id").and_then(json_as_u64).unwrap_or(0);
                let controls = v
                    .get("controls")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                let props = v
                    .get("props")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                Self::Winget(WingetMsg {
                    id,
                    controls,
                    props,
                })
            }
            "verbs" => {
                let list = v
                    .get("list")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                Self::Verbs(list)
            }
            "statpanels" => {
                let active = v.get("active").and_then(Value::as_str).map(str::to_owned);
                let mut panels = Vec::new();
                if let Some(arr) = v.get("panels").and_then(Value::as_array) {
                    for p in arr {
                        let name = p
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("Status")
                            .to_string();
                        let mut lines = Vec::new();
                        if let Some(larr) = p.get("lines").and_then(Value::as_array) {
                            for line in larr {
                                if let Some(tuple) = line.as_array() {
                                    let k = tuple
                                        .first()
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_string();
                                    let val = tuple
                                        .get(1)
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_string();
                                    let id = tuple.get(2).and_then(json_as_u64);
                                    lines.push((k, val, id));
                                }
                            }
                        }
                        panels.push(StatPanel { name, lines });
                    }
                }
                Self::StatPanels { active, panels }
            }
            "sound" => {
                let cue = serde_json::from_value::<SoundCue>(v).unwrap_or_default();
                Self::Sound(cue)
            }
            "preload" => Self::Preload {
                file: v
                    .get("file")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                keep_time: v
                    .get("keep_time")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .clamp(i32::MIN as i64, i32::MAX as i64) as i32,
            },
            "skin" => Self::Skin(v.get("skin").cloned().unwrap_or(Value::Null)),
            "ping" => Self::Ping {
                id: v.get("id").and_then(json_as_u64).unwrap_or(0),
                ts: v.get("ts").and_then(Value::as_f64).unwrap_or(0.0),
            },
            "pong" => Self::Pong {
                id: v.get("id").and_then(json_as_u64).unwrap_or(0),
                ts: v.get("ts").and_then(Value::as_f64).unwrap_or(0.0),
            },
            "prompt" => {
                let choices = v
                    .get("choices")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                let labels = v
                    .get("labels")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                Self::Prompt(PromptMsg {
                    id: v.get("id").and_then(json_as_u64).unwrap_or(0),
                    kind: v
                        .get("kind")
                        .and_then(Value::as_str)
                        .unwrap_or("text")
                        .to_string(),
                    message: v
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    title: v
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("Prompt")
                        .to_string(),
                    choices,
                    labels,
                    cancelable: v
                        .get("cancelable")
                        .and_then(Value::as_bool)
                        .unwrap_or(true),
                    default: v.get("default").and_then(Value::as_str).map(str::to_owned),
                    upload_token: v
                        .get("upload_token")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    max_bytes: v.get("max_bytes").and_then(json_as_u64),
                })
            }
            "reboot" => Self::Reboot,
            "replaced" => Self::Replaced,
            "flick" => Self::Flick(FlickMsg {
                id: v.get("id").and_then(json_as_u64).unwrap_or(0),
                kind: v
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("state")
                    .to_string(),
                value: v
                    .get("value")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                icon: v.get("icon").and_then(Value::as_str).map(str::to_owned),
            }),
            "animate" => Self::Animate(v),
            "token" => Self::Token {
                key: v
                    .get("key")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                token: v
                    .get("token")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            },
            "denied" => Self::Denied {
                reason: v
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or("denied")
                    .to_string(),
                message: v.get("message").and_then(Value::as_str).map(str::to_owned),
            },
            "clock" => Self::Clock {
                wt: v.get("wt").and_then(Value::as_f64).unwrap_or(0.0),
                tl: v.get("tl").and_then(Value::as_f64).unwrap_or(0.5),
            },
            "map_format" => Self::MapFormat {
                format: v.get("format").and_then(json_as_i64).unwrap_or(0) as i32,
            },
            "link" => Self::Link(
                v.get("url")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            ),
            "map_cursor" => {
                let spec = match v.get("cursor") {
                    Some(Value::String(icon)) if !icon.trim().is_empty() => Some(MapCursorSpec {
                        icon: icon.clone(),
                        state: None,
                        hotspot_x: None,
                        hotspot_y: None,
                    }),
                    Some(obj @ Value::Object(_)) => {
                        serde_json::from_value::<MapCursorSpec>(obj.clone()).ok()
                    }
                    _ => None,
                };
                Self::MapCursor(spec)
            }
            "context_menu" => {
                let parsed = serde_json::from_value::<ContextMenuMsg>(v).unwrap_or(ContextMenuMsg {
                    request: 0,
                    x: 0,
                    y: 0,
                    items: Vec::new(),
                });
                Self::ContextMenu(parsed)
            }
            "popup_mode" => {
                let enabled = match v.get("enabled") {
                    Some(Value::Bool(b)) => *b,
                    Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0) != 0.0,
                    _ => false,
                };
                Self::PopupMode { enabled }
            }
            "measure" => Self::Measure(MeasureMsg {
                id: v.get("id").and_then(json_as_u64).unwrap_or(0),
                text: v
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                style: v
                    .get("style")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                width: v.get("width").and_then(Value::as_f64).unwrap_or(0.0) as f32,
            }),
            "soundquery" => Self::SoundQuery {
                id: v.get("id").and_then(json_as_u64).unwrap_or(0),
            },
            "render_icon" => {
                let id = v.get("id").and_then(json_as_u64).unwrap_or(0);
                let app = v
                    .get("app")
                    .cloned()
                    .and_then(|a| serde_json::from_value::<App>(a).ok())
                    .unwrap_or_default();
                Self::RenderIcon(RenderIconMsg { id, app })
            }
            "locale" => Self::Locale(
                v.get("locale")
                    .and_then(Value::as_str)
                    .unwrap_or("en")
                    .to_string(),
            ),
            "reload_assets" => {
                let paths = v
                    .get("paths")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                let rev = v.get("rev").and_then(json_as_u64).unwrap_or(0);
                Self::ReloadAssets { paths, rev }
            }
            "reload_skin" => Self::ReloadSkin {
                rev: v.get("rev").and_then(json_as_u64).unwrap_or(0),
            },
            "ftp" => Self::Ftp {
                url: v
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                name: v
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            },
            "run" => Self::Run {
                url: v
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                name: v
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            },
            "stats" => Self::Stats(v),
            _ => Self::Unknown(tag, v),
        }
    }
}

/// Outbound client-to-server JSON packets matching `client/src/main.ts`.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "t")]
pub enum ClientPacket {
    #[serde(rename = "ping")]
    Ping { id: u64, ts: f64 },
    #[serde(rename = "pong")]
    Pong { id: u64, ts: f64 },
    #[serde(rename = "winget_reply")]
    WingetReply {
        id: u64,
        values: serde_json::Map<String, Value>,
    },
    #[serde(rename = "move")]
    Move { dir: u8, seq: u32 },
    #[serde(rename = "click")]
    Click {
        id: u64,
        ix: i32,
        iy: i32,
        button: &'static str,
        shift: bool,
        ctrl: bool,
        alt: bool,
        sl: String,
        double: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        control: Option<String>,
    },
    #[serde(rename = "mouse_down")]
    MouseDown {
        id: u64,
        ix: i32,
        iy: i32,
        button: &'static str,
        shift: bool,
        ctrl: bool,
        alt: bool,
        sl: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        control: Option<String>,
    },
    #[serde(rename = "mouse_drag")]
    MouseDrag {
        id: u64,
        ix: i32,
        iy: i32,
        button: &'static str,
        shift: bool,
        ctrl: bool,
        alt: bool,
        sl: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        control: Option<String>,
    },
    #[serde(rename = "mouse_drop")]
    MouseDrop {
        id: u64,
        ix: i32,
        iy: i32,
        button: &'static str,
        shift: bool,
        ctrl: bool,
        alt: bool,
        sl: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        control: Option<String>,
    },
    #[serde(rename = "mouse_up")]
    MouseUp {
        id: u64,
        ix: i32,
        iy: i32,
        button: &'static str,
        shift: bool,
        ctrl: bool,
        alt: bool,
        sl: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        control: Option<String>,
    },
    #[serde(rename = "mouse_entered")]
    MouseEntered {
        id: u64,
        ix: i32,
        iy: i32,
        #[serde(skip_serializing_if = "Option::is_none")]
        vx: Option<i32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        vy: Option<i32>,
        button: &'static str,
        shift: bool,
        ctrl: bool,
        alt: bool,
        sl: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        control: Option<String>,
    },
    #[serde(rename = "mouse_exited")]
    MouseExited {
        id: u64,
        ix: i32,
        iy: i32,
        #[serde(skip_serializing_if = "Option::is_none")]
        vx: Option<i32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        vy: Option<i32>,
        button: &'static str,
        shift: bool,
        ctrl: bool,
        alt: bool,
        sl: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        control: Option<String>,
    },
    #[serde(rename = "mouse_move")]
    MouseMove {
        id: u64,
        ix: i32,
        iy: i32,
        #[serde(skip_serializing_if = "Option::is_none")]
        vx: Option<i32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        vy: Option<i32>,
        button: &'static str,
        shift: bool,
        ctrl: bool,
        alt: bool,
        sl: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        control: Option<String>,
    },
    #[serde(rename = "mouse_wheel")]
    MouseWheel {
        id: u64,
        dx: f32,
        dy: f32,
        ix: i32,
        iy: i32,
        shift: bool,
        ctrl: bool,
        alt: bool,
        sl: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        control: Option<String>,
    },
    #[serde(rename = "cmd")]
    Cmd { verb: String, arg: String },
    #[serde(rename = "command")]
    Command { text: String },
    #[serde(rename = "topic")]
    Topic { href: String },
    #[serde(rename = "prompt_reply")]
    PromptReply { id: u64, value: Option<String> },
    #[serde(rename = "statpanel")]
    StatPanel { name: String },
    #[serde(rename = "inspect")]
    Inspect { id: u64 },
    #[serde(rename = "telemetry")]
    Telemetry,
    #[serde(rename = "stat_click")]
    StatClick { id: u64 },
    #[serde(rename = "context_menu")]
    ContextMenuRequest {
        request: u64,
        id: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        tile: Option<[i32; 2]>,
        x: i32,
        y: i32,
    },
    #[serde(rename = "invoke_obj_verb")]
    InvokeObjVerb {
        id: u64,
        proc: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        holder: Option<u64>,
    },
    #[serde(rename = "locale")]
    Locale { locale: String },
    #[serde(rename = "sight")]
    Sight { shade: bool },
    #[serde(rename = "byond_ad_done")]
    ByondAdDone,
}

impl ClientPacket {
    /// Build the exact `winget_reply` expected by DMRun server's `client.MeasureText()`.
    pub fn measure_reply(id: u64, width: f64, height: f64) -> Self {
        let mut values = serde_json::Map::new();
        let w = width.max(0.0).round() as i64;
        let h = height.max(0.0).round() as i64;
        values.insert("size".to_string(), Value::String(format!("{w}x{h}")));
        Self::WingetReply { id, values }
    }

    /// Build the exact `winget_reply` expected by DMRun server's `client.SoundQuery()`.
    pub fn soundquery_reply(id: u64, sounds: Vec<SoundQueryState>) -> Self {
        let mut values = serde_json::Map::new();
        values.insert(
            "sounds".to_string(),
            serde_json::to_value(sounds).unwrap_or_else(|_| Value::Array(Vec::new())),
        );
        Self::WingetReply { id, values }
    }

    /// Build the exact `winget_reply` expected by DMRun server's `client.RenderIcon()`.
    /// Accepts either raw base64 PNG or a `data:image/png;base64,...` data URL.
    pub fn render_icon_reply(id: u64, png_or_data_url: &str) -> Self {
        let raw_b64 = png_or_data_url
            .strip_prefix("data:image/png;base64,")
            .or_else(|| {
                png_or_data_url
                    .split_once(";base64,")
                    .map(|(_, rest)| rest)
            })
            .unwrap_or(png_or_data_url)
            .trim()
            .to_string();
        let mut values = serde_json::Map::new();
        values.insert("png".to_string(), Value::String(raw_b64));
        Self::WingetReply { id, values }
    }

    pub fn winget_reply(id: u64, values: serde_json::Map<String, Value>) -> Self {
        Self::WingetReply { id, values }
    }

    pub fn prompt_reply(id: u64, value: Option<String>) -> Self {
        Self::PromptReply { id, value }
    }

    pub fn topic(href: impl Into<String>) -> Self {
        Self::Topic { href: href.into() }
    }

    pub fn command(text: impl Into<String>) -> Self {
        Self::Command { text: text.into() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_and_filter_deserialize_dm_float_encoded_integers() {
        let raw = r#"{
            "i": "icons/mob/human.dmi",
            "s": "body",
            "d": 2.0,
            "p": 0.0,
            "f": 32.0,
            "b": 1.0,
            "m": 0.0,
            "a": 200.0,
            "oid": 42.0,
            "vi": 99.0,
            "surface": 1.0,
            "mw": 64.0,
            "mh": 32.0,
            "mx": -4.0,
            "my": 8.0,
            "filters": [{
                "type": "rays",
                "flags": 3.0,
                "blend_mode": 2.0,
                "space": 1.0,
                "size": 24.0
            }],
            "an": [{
                "s": 10.5,
                "l": -1.0,
                "st": [{"t": 2.0, "e": 4.0, "v": []}]
            }]
        }"#;
        let app: App = serde_json::from_str(raw).expect("float-encoded App JSON must deserialize");
        assert_eq!(app.i.as_deref(), Some("icons/mob/human.dmi"));
        assert_eq!(app.d, Some(2));
        assert_eq!(app.p, Some(0));
        assert_eq!(app.f, Some(32));
        assert_eq!(app.b, Some(1));
        assert_eq!(app.m, Some(0));
        assert_eq!(app.a, Some(200.0));
        assert_eq!(app.oid, Some(42));
        assert_eq!(app.vi, Some(99));
        assert_eq!(app.surface, Some(true));
        let flt = &app.filters.as_ref().unwrap()[0];
        assert_eq!(flt.flags, Some(3));
        assert_eq!(flt.blend_mode, Some(2));
        assert_eq!(flt.space, Some(1));
        let track = &app.an.as_ref().unwrap()[0];
        assert_eq!(track.l, Some(-1));
        assert_eq!(track.st[0].e, 4);

        // Also check SoundCue with float-encoded integers
        let sound_raw = r#"{"file":"sound/effects/beep.ogg","channel":1.0,"volume":75.0,"repeat":0.0,"wait":1.0,"status":4.0,"environment":-1.0}"#;
        let cue: SoundCue =
            serde_json::from_str(sound_raw).expect("float-encoded SoundCue JSON must deserialize");
        assert_eq!(cue.channel, 1);
        assert_eq!(cue.repeat, 0);
        assert!(cue.wait);
        assert_eq!(cue.status, 4);
        assert_eq!(cue.environment, -1);
        assert!(cue.present_fields.is_deserialized());
        assert!(cue.present_fields.has_repeat());
        assert!(!cue.present_fields.has_frequency());
        assert!(!cue.present_fields.has_pan());
        assert!(!cue.present_fields.has_pos());
        assert!(!cue.present_fields.has_falloff());

        // Partial SOUND_UPDATE JSON preserves omitted field flags across serialize roundtrip
        let partial: SoundCue =
            serde_json::from_str(r#"{"file":"","channel":100,"volume":45,"status":16}"#).unwrap();
        assert!(partial.present_fields.has_volume());
        assert!(!partial.present_fields.has_frequency());
        assert!(!partial.present_fields.has_repeat());
        let roundtrip: SoundCue =
            serde_json::from_str(&serde_json::to_string(&partial).unwrap()).unwrap();
        assert_eq!(roundtrip, partial);
        assert!(!roundtrip.present_fields.has_frequency());
        assert!(!roundtrip.present_fields.has_pos());
    }

    #[test]
    fn parses_all_extended_server_packets_and_reply_helpers() {
        // MapCursor (object + string + reset)
        match ServerPacket::from_json_str(
            r#"{"t":"map_cursor","cursor":{"icon":"icons/cursors.dmi","state":"target","hotspotX":16,"hotspotY":16}}"#,
        )
        .unwrap()
        {
            ServerPacket::MapCursor(Some(spec)) => {
                assert_eq!(spec.icon, "icons/cursors.dmi");
                assert_eq!(spec.state.as_deref(), Some("target"));
                assert_eq!(spec.hotspot_x, Some(16.0));
                assert_eq!(spec.hotspot_y, Some(16.0));
            }
            other => panic!("unexpected map_cursor: {other:?}"),
        }
        assert!(matches!(
            ServerPacket::from_json_str(r#"{"t":"map_cursor","cursor":null}"#).unwrap(),
            ServerPacket::MapCursor(None)
        ));

        // ContextMenu + PopupMode
        match ServerPacket::from_json_str(
            r#"{"t":"context_menu","request":9,"x":120,"y":240,"items":[{"id":77,"name":"Airlock","icon":"icons/obj/doors.dmi","state":"closed","verbs":[{"holder":77,"proc":"examine","name":"Examine","cat":"Object"}]}]}"#,
        )
        .unwrap()
        {
            ServerPacket::ContextMenu(cm) => {
                assert_eq!(cm.request, 9);
                assert_eq!(cm.x, 120);
                assert_eq!(cm.y, 240);
                assert_eq!(cm.items.len(), 1);
                assert_eq!(cm.items[0].verbs[0].proc, "examine");
            }
            other => panic!("unexpected context_menu: {other:?}"),
        }
        assert!(matches!(
            ServerPacket::from_json_str(r#"{"t":"popup_mode","enabled":true}"#).unwrap(),
            ServerPacket::PopupMode { enabled: true }
        ));

        // Measure + SoundQuery + RenderIcon
        match ServerPacket::from_json_str(
            r#"{"t":"measure","id":5,"text":"<b>Hi</b>","style":"font-size:8px","width":64}"#,
        )
        .unwrap()
        {
            ServerPacket::Measure(m) => {
                assert_eq!(m.id, 5);
                assert_eq!(m.text, "<b>Hi</b>");
                assert_eq!(m.width, 64.0);
            }
            other => panic!("unexpected measure: {other:?}"),
        }
        assert!(matches!(
            ServerPacket::from_json_str(r#"{"t":"soundquery","id":11}"#).unwrap(),
            ServerPacket::SoundQuery { id: 11 }
        ));
        match ServerPacket::from_json_str(
            r#"{"t":"render_icon","id":12,"app":{"i":"icons/mob/human.dmi","s":"body"}}"#,
        )
        .unwrap()
        {
            ServerPacket::RenderIcon(ri) => {
                assert_eq!(ri.id, 12);
                assert_eq!(ri.app.i.as_deref(), Some("icons/mob/human.dmi"));
            }
            other => panic!("unexpected render_icon: {other:?}"),
        }

        // ReloadSkin + Ftp + Run + Link
        assert!(matches!(
            ServerPacket::from_json_str(r#"{"t":"reload_skin","rev":3}"#).unwrap(),
            ServerPacket::ReloadSkin { rev: 3 }
        ));
        assert!(matches!(
            ServerPacket::from_json_str(r#"{"t":"ftp","url":"/cache/a/log.txt","name":"log.txt"}"#)
                .unwrap(),
            ServerPacket::Ftp { ref url, ref name } if url == "/cache/a/log.txt" && name == "log.txt"
        ));
        assert!(matches!(
            ServerPacket::from_json_str(r#"{"t":"run","url":"/cache/a/help.html","name":"help.html"}"#)
                .unwrap(),
            ServerPacket::Run { ref url, ref name } if url == "/cache/a/help.html" && name == "help.html"
        ));

        // Client reply helpers serialize to server-expected winget_reply format
        let mr: Value = serde_json::to_value(ClientPacket::measure_reply(5, 84.4, 18.6)).unwrap();
        assert_eq!(mr["t"], "winget_reply");
        assert_eq!(mr["id"], 5);
        assert_eq!(mr["values"]["size"], "84x19");

        let rir: Value = serde_json::to_value(ClientPacket::render_icon_reply(
            12,
            "data:image/png;base64,iVBORw0KGgo=",
        ))
        .unwrap();
        assert_eq!(rir["t"], "winget_reply");
        assert_eq!(rir["values"]["png"], "iVBORw0KGgo=");

        let sqr: Value = serde_json::to_value(ClientPacket::soundquery_reply(
            11,
            vec![SoundQueryState {
                file: "sound/ambience/ambigen1.ogg".into(),
                channel: 1018,
                repeat: 1,
                status: 0,
                offset: 1.5,
                len: 12.0,
                wait: 0.0,
            }],
        ))
        .unwrap();
        assert_eq!(sqr["t"], "winget_reply");
        assert_eq!(sqr["values"]["sounds"][0]["channel"], 1018);

        assert!(is_ui_bridge_packet_tag("browse"));
        assert!(is_ui_bridge_packet_tag("context_menu"));
        assert!(is_ui_bridge_packet_tag("map_cursor"));
        assert!(!is_ui_bridge_packet_tag("view"));
        assert!(!is_ui_bridge_packet_tag("view_delta"));
    }

    #[test]
    fn appearance_filter_deserializes_resiliently_on_nulls_and_malformed_fields() {
        let raw = r##"[
            {
                "type": "alpha",
                "x": null,
                "y": "not_a_number",
                "flags": "bad",
                "size": 2.5,
                "offset": [1, 2],
                "icon": 0,
                "render_source": "*mask",
                "blend_mode": null,
                "transform": [1, 0, 0, 1],
                "color": 42,
                "space": false,
                "threshold": {"unexpected": true},
                "alpha": 128,
                "repeat": null,
                "radius": "3.5",
                "falloff": {},
                "density": null,
                "factor": "oops"
            },
            {
                "type": "color",
                "transform": [1, 0, 10, 0, 1, -5],
                "color": [1, 0, 0, 0, true, "#ff0000"],
                "threshold": "#112233",
                "flags": 3.0
            },
            {
                "type": "rays",
                "transform": [1, 0, "bad", 0, 1, 0]
            }
        ]"##;
        let filters: Vec<AppearanceFilter> =
            serde_json::from_str(raw).expect("lenient filter list must deserialize");
        assert_eq!(filters.len(), 3);

        assert_eq!(filters[0].filter_type.as_deref(), Some("alpha"));
        assert_eq!(filters[0].x, None);
        assert_eq!(filters[0].y, None);
        assert_eq!(filters[0].flags, None);
        assert_eq!(filters[0].size, Some(2.5));
        assert_eq!(filters[0].offset, None);
        assert_eq!(filters[0].icon, None);
        assert_eq!(filters[0].render_source.as_deref(), Some("*mask"));
        assert_eq!(filters[0].transform, None);
        assert_eq!(filters[0].color, None);
        assert_eq!(filters[0].space, None);
        assert_eq!(filters[0].threshold, None);
        assert_eq!(filters[0].alpha, Some(128.0));
        assert_eq!(filters[0].radius, Some(3.5));

        assert_eq!(filters[1].filter_type.as_deref(), Some("color"));
        assert_eq!(filters[1].transform, Some([1.0, 0.0, 10.0, 0.0, 1.0, -5.0]));
        assert_eq!(filters[1].flags, Some(3));
        assert!(matches!(filters[1].color, Some(WireColor::Matrix(ref v)) if v.len() == 6));
        assert!(matches!(
            filters[1].threshold,
            Some(ThresholdValue::Color(WireColor::Hex(ref s))) if s == "#112233"
        ));

        assert_eq!(filters[2].filter_type.as_deref(), Some("rays"));
        assert_eq!(filters[2].transform, None);
    }

    #[test]
    fn parse_preload_packet() {
        let pkt = ServerPacket::from_json_str(r#"{"t":"preload","file":"data/dmrun-rsc/abc-theme.ogg","keep_time":0}"#).unwrap();
        match pkt {
            ServerPacket::Preload { file, keep_time } => {
                assert_eq!(file, "data/dmrun-rsc/abc-theme.ogg");
                assert_eq!(keep_time, 0);
            }
            other => panic!("expected Preload packet, got {other:?}"),
        }
    }
}

fn de_flag<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_bool().or_else(|| v.as_i64().map(|n| n != 0)))
}

/// World pixels, origin at the bottom left of tile (1,1). None vs an empty emitter
/// list distinguishes legacy extraction from an explicitly dark scene.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct VisibleLight {
    #[serde(alias = "xPx", alias = "x")]
    pub x_px: f32,
    #[serde(alias = "yPx", alias = "y")]
    pub y_px: f32,
    #[serde(alias = "radiusPx", alias = "radius")]
    pub radius_px: f32,
    #[serde(alias = "bulbR", alias = "bulb", default)]
    pub bulb_r: f32,
    pub rgb: [u8; 3],
    #[serde(alias = "dirDeg", alias = "dir", default)]
    pub dir_deg: i16,
    #[serde(alias = "coneHalfDeg", alias = "cone", default)]
    pub cone_half_deg: u16,
}
impl VisibleLight {
    pub fn valid(&self) -> bool {
        self.x_px.is_finite()
            && self.y_px.is_finite()
            && self.radius_px.is_finite()
            && self.radius_px > 0.
            && self.bulb_r.is_finite()
    }
}
