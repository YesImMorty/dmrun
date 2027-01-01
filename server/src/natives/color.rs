use crate::interp::*;
use crate::value::*;

// BYOND's color spaces (COLORSPACE_RGB/HSV/HSL/HCY). HCY uses Rec. 601 luma.
const LUMA: [f32; 3] = [0.299, 0.587, 0.114];

/// The fully saturated color of a hue in degrees, channels 0..1.
fn hue_rgb(h: f32) -> [f32; 3] {
    let h6 = h.rem_euclid(360.0) / 60.0;
    [((h6 - 3.0).abs() - 1.0).clamp(0.0, 1.0), (2.0 - (h6 - 2.0).abs()).clamp(0.0, 1.0), (2.0 - (h6 - 4.0).abs()).clamp(0.0, 1.0)]
}

fn luma(c: [f32; 3]) -> f32 {
    c[0] * LUMA[0] + c[1] * LUMA[1] + c[2] * LUMA[2]
}

fn weighted_luma(c: [f64; 3]) -> f64 {
    c[0] * f64::from(LUMA[0]) + c[1] * f64::from(LUMA[1]) + c[2] * f64::from(LUMA[2])
}

fn hcy_to_rgb(hue: [f32; 3], chroma: f32, y: f32, hue_luma: f32) -> [f32; 3] {
    let scale = if y < hue_luma { y / hue_luma } else { (1.0 - y) / (1.0 - hue_luma) };
    hue.map(|h| (h - hue_luma) * (chroma * scale) + y)
}

/// Channels 0..1 from three components in `space` (hue in degrees, the rest 0..100).
fn space_to_rgb(space: i32, x: f32, y: f32, z: f32) -> [f32; 3] {
    let (s, v) = ((y / 100.0).clamp(0.0, 1.0), (z / 100.0).clamp(0.0, 1.0));
    let hue = hue_rgb(x);
    match space {
        1 => hue.map(|h| ((h - 1.0) * s + 1.0) * v),
        2 => {
            let c = (1.0 - (2.0 * v - 1.0).abs()) * s;
            hue.map(|h| (h - 0.5) * c + v)
        }
        3 => hcy_to_rgb(hue, s, v, luma(hue)),
        _ => [x / 255.0, y / 255.0, z / 255.0],
    }
}

pub(super) fn color_bytes(color: &str) -> Option<([u8; 3], Option<u8>)> {
    if let Some(hex) = color.strip_prefix('#') {
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let rgba = crate::icons::parse_color(color)?;
        return Some(([rgba.r, rgba.g, rgba.b], matches!(hex.len(), 4 | 8).then_some(rgba.a)));
    }
    let channels = match color.to_ascii_lowercase().as_str() {
        "black" => [0, 0, 0],
        "silver" => [192, 192, 192],
        "gray" | "grey" => [128, 128, 128],
        "white" => [255, 255, 255],
        "maroon" => [128, 0, 0],
        "red" => [255, 0, 0],
        "purple" => [128, 0, 128],
        "fuchsia" | "magenta" => [255, 0, 255],
        "green" => [0, 192, 0],
        "lime" => [0, 255, 0],
        "olive" | "gold" => [128, 128, 0],
        "yellow" => [255, 255, 0],
        "navy" => [0, 0, 128],
        "blue" => [0, 0, 255],
        "teal" => [0, 128, 128],
        "aqua" | "cyan" => [0, 255, 255],
        "none" | "transparent" => return Some(([0; 3], Some(0))),
        _ => return None,
    };
    Some((channels, None))
}

const HEX_LUT: &[u8; 16] = b"0123456789abcdef";

#[inline]
fn format_hex_color(r: u8, g: u8, b: u8, alpha: Option<u8>) -> Value {
    let mut buf = [0u8; 9];
    buf[0] = b'#';
    buf[1] = HEX_LUT[(r >> 4) as usize];
    buf[2] = HEX_LUT[(r & 0x0f) as usize];
    buf[3] = HEX_LUT[(g >> 4) as usize];
    buf[4] = HEX_LUT[(g & 0x0f) as usize];
    buf[5] = HEX_LUT[(b >> 4) as usize];
    buf[6] = HEX_LUT[(b & 0x0f) as usize];
    let len = if let Some(a) = alpha {
        buf[7] = HEX_LUT[(a >> 4) as usize];
        buf[8] = HEX_LUT[(a & 0x0f) as usize];
        9
    } else {
        7
    };
    // SAFETY: buf[..len] contains only ASCII hex digits and '#'.
    Value::str(unsafe { std::str::from_utf8_unchecked(&buf[..len]) })
}

/// Convert byte RGB channels into the requested color space on the stack (zero allocs).
#[inline]
fn rgb_channels_in_space(channels: [u8; 3], space: i32) -> [f32; 3] {
    let bytes = channels.map(f32::from);
    if space == 0 {
        return bytes;
    }
    let [red, green, blue] = bytes;
    let max = red.max(green).max(blue);
    let min = red.min(green).min(blue);
    let chroma = max - min;
    let hue = if chroma == 0.0 {
        0.0
    } else {
        let ratio = |difference| f64::from(difference) / f64::from(chroma);
        let sector = if max == red {
            ratio(green - blue)
        } else if max == green {
            ratio(blue - red) + 2.0
        } else {
            ratio(red - green) + 4.0
        };
        (sector.rem_euclid(6.0) * 60.0) as f32
    };
    match space {
        1 => [hue, if max > 0.0 { chroma / max * 100.0 } else { 0.0 }, max / 255.0 * 100.0],
        2 => {
            let sum = max + min;
            let saturation = if chroma > 0.0 { chroma / (255.0 - (sum - 255.0).abs()) * 100.0 } else { 0.0 };
            [hue, saturation, sum / 510.0 * 100.0]
        }
        3 => {
            // The inverse conversion uses the original Rec. 601 weights.
            // Keep the luma and chroma calculations wide until each result
            // has been converted to float and scaled to a percentage.
            let y = weighted_luma(bytes.map(|channel| f64::from(channel) / 255.0));
            let c = if chroma == 0.0 {
                0.0
            } else {
                let z = weighted_luma(bytes.map(|channel| f64::from(channel - min) / f64::from(chroma)));
                let scale = if y < z { z / y } else { (1.0 - z) / (1.0 - y) };
                (f64::from(chroma) / 255.0 * scale) as f32
            };
            [hue, c * 100.0, y as f32 * 100.0]
        }
        _ => bytes,
    }
}

/// rgb2num(): the color's components in space, plus alpha when it has one.
fn rgb2num(color: &str, space: i32) -> Option<Value> {
    let (channels, alpha) = color_bytes(color)?;
    let [c0, c1, c2] = rgb_channels_in_space(channels, space);
    let mut out = Vec::with_capacity(if alpha.is_some() { 4 } else { 3 });
    out.push(Value::Num(c0));
    out.push(Value::Num(c1));
    out.push(Value::Num(c2));
    if let Some(a) = alpha {
        out.push(Value::Num(f32::from(a)));
    }
    Some(Value::list(out))
}

#[inline]
fn eval_rgb(x: f32, y: f32, z: f32, alpha: Option<f32>, space: i32) -> Value {
    let byte = |v: f32| (v * 255.0).clamp(0.0, 255.0).round() as u8;
    let [r, g, b] = match space {
        1 | 2 => space_to_rgb(space, x, y, z).map(byte),
        3 => {
            let hue = hue_rgb(x);
            // BYOND's forward HCY conversion uses a different green weight
            // from rgb2num, and clips after applying the raw chroma.
            let hue_luma = hue[0] * 0.299 + hue[1] * 0.557 + hue[2] * 0.114;
            hcy_to_rgb(hue, y / 100.0, (z / 100.0).clamp(0.0, 1.0), hue_luma).map(byte)
        }
        _ => [x, y, z].map(|v| v as u8),
    };
    format_hex_color(r, g, b, alpha.map(|a| a as u8))
}

fn eval_gradient_stops(
    mut stops: smallvec::SmallVec<[(Option<f32>, [f32; 4]); 8]>,
    looped: bool,
    alpha: bool,
    space: i32,
    index: f32,
) -> RtResult<Value> {
    if stops.is_empty() {
        return err("bad gradient");
    }
    // Missing positions: the first is 0, the last max(1, prior max), others evenly between known ones.
    let n = stops.len();
    if stops[0].0.is_none() {
        stops[0].0 = Some(0.0);
    }
    if n > 1 && stops[n - 1].0.is_none() {
        let hi_known = stops[..n - 1].iter().filter_map(|s| s.0).fold(1.0f32, f32::max);
        stops[n - 1].0 = Some(hi_known);
    }
    let mut i = 0;
    while i < n {
        if stops[i].0.is_some() {
            i += 1;
            continue;
        }
        let (a, pa) = (i - 1, stops[i - 1].0.unwrap());
        let b = (i..n).find(|j| stops[*j].0.is_some()).unwrap_or(n - 1);
        let pb = stops[b].0.unwrap_or(pa);
        let denom = (b - a) as f32;
        for (k, slot) in stops.iter_mut().enumerate().take(b).skip(i) {
            slot.0 = Some(pa + (pb - pa) * (k - a) as f32 / denom);
        }
        i = b;
    }
    let lo = stops[0].0.unwrap_or(0.0);
    let hi = stops[n - 1].0.unwrap_or(0.0);
    let mut x = index;
    if looped && hi > lo {
        x = lo + (x - lo).rem_euclid(hi - lo);
    }
    let color = if x <= lo || n == 1 {
        stops[0].1
    } else if x >= hi {
        stops[n - 1].1
    } else {
        let j = (1..n).find(|j| x <= stops[*j].0.unwrap_or(0.0)).unwrap_or(n - 1);
        let p0 = stops[j - 1].0.unwrap_or(0.0);
        let p1 = stops[j].0.unwrap_or(0.0);
        let t = if p1 > p0 { (x - p0) / (p1 - p0) } else { 1.0 };
        let (c0, c1) = (stops[j - 1].1, stops[j].1);
        let mix = |a: f32, b: f32| a + (b - a) * t;
        let a = mix(c0[3], c1[3]);
        if space == 0 {
            [mix(c0[0], c1[0]), mix(c0[1], c1[1]), mix(c0[2], c1[2]), a]
        } else {
            let h0 = rgb_channels_in_space([c0[0] as u8, c0[1] as u8, c0[2] as u8], space);
            let h1 = rgb_channels_in_space([c1[0] as u8, c1[1] as u8, c1[2] as u8], space);
            // Hue takes the shorter way around.
            let mut dh = h1[0] - h0[0];
            if dh > 180.0 {
                dh -= 360.0;
            } else if dh < -180.0 {
                dh += 360.0;
            }
            let rgb = space_to_rgb(space, h0[0] + dh * t, mix(h0[1], h1[1]), mix(h0[2], h1[2]));
            [rgb[0] * 255.0, rgb[1] * 255.0, rgb[2] * 255.0, a]
        }
    };
    let b = |v: f32| if space == 3 { v.round().clamp(0.0, 255.0) as u8 } else { (v + 1e-3).floor().clamp(0.0, 255.0) as u8 };
    let a_byte = b(color[3]);
    Ok(format_hex_color(b(color[0]), b(color[1]), b(color[2]), (alpha || a_byte < 255).then_some(a_byte)))
}

impl Vm {
    fn parse_gradient_items(
        &self,
        items: &[Value],
        space: &mut i32,
        from_list: Option<&DmList>,
    ) -> (smallvec::SmallVec<[(Option<f32>, [f32; 4]); 8]>, bool, bool) {
        let mut looped = false;
        let mut alpha = false;
        let mut next_pos: Option<f32> = None;
        let mut stops = smallvec::SmallVec::<[(Option<f32>, [f32; 4]); 8]>::new();
        for it in items {
            if let Some(list) = from_list {
                if let Value::Text(t) = it {
                    if t.as_str() == "space" {
                        if let Some(sp) = list.assoc.get(&it.key()) {
                            *space = sp.as_num().unwrap_or(0.0) as i32;
                            continue;
                        }
                    }
                }
            }
            match it {
                Value::Num(n) => next_pos = Some(*n),
                Value::Text(t) => {
                    let s = t.as_str();
                    if s == "loop" {
                        looped = true;
                    } else if let Some(([r, g, b], a)) = color_bytes(s) {
                        alpha |= a.is_some();
                        stops.push((
                            next_pos.take(),
                            [f32::from(r), f32::from(g), f32::from(b), f32::from(a.unwrap_or(255))],
                        ));
                    } else if next_pos.is_some() {
                        stops.push((next_pos.take(), [0.0, 0.0, 0.0, 0.0]));
                    }
                }
                _ => {
                    if next_pos.is_some() {
                        stops.push((next_pos.take(), [0.0, 0.0, 0.0, 0.0]));
                    }
                }
            }
        }
        if let Some(pos) = next_pos {
            stops.push((Some(pos), [0.0, 0.0, 0.0, 0.0]));
        }
        (stops, looped, alpha)
    }

    fn eval_gradient_slice(&self, items: &[Value], mut space: i32, index: f32) -> RtResult<Value> {
        let (stops, looped, alpha) = if let [Value::List(l)] = items {
            let l = l.borrow();
            self.parse_gradient_items(&l.items, &mut space, Some(&l))
        } else {
            self.parse_gradient_items(items, &mut space, None)
        };
        eval_gradient_stops(stops, looped, alpha, space, index)
    }

    /// Zero-alloc positional fast path for `gradient(stop, ..., index)` / `gradient(list, index)`.
    pub(crate) fn native_gradient_pos(&self, args: &[Value]) -> RtResult<Value> {
        let Some((last, rest)) = args.split_last() else {
            return err("missing index");
        };
        let Value::Num(index) = *last else {
            return err("missing index");
        };
        self.eval_gradient_slice(rest, 0, index)
    }

    /// gradient(stop, stop, ..., index) or gradient(list(...), index): colors
    /// with optional numeric positions before them, "loop", and a color space
    /// (named `space`, or a "space" key in the list).
    pub(crate) fn native_gradient(&self, args: Vec<(Option<String>, Value)>) -> RtResult<Value> {
        let mut space = 0;
        let mut named_index: Option<Value> = None;
        let mut positional: smallvec::SmallVec<[Value; 8]> = smallvec::SmallVec::new();
        for (name, v) in args {
            match name.as_deref() {
                Some("space") => space = v.as_num().unwrap_or(0.0) as i32,
                Some("index") => named_index = Some(v),
                Some(_) => {}
                None => positional.push(v),
            }
        }
        let is_single_list = positional.len() == 1 && matches!(positional[0], Value::List(_));
        let index = if let Some(v) = named_index.filter(|_| !is_single_list) {
            v.as_num().unwrap_or(0.0)
        } else {
            match positional.pop() {
                Some(Value::Num(n)) => n,
                _ => return err("missing index"),
            }
        };
        self.eval_gradient_slice(&positional, space, index)
    }

    /// Zero-alloc positional fast path for `rgb(R, G, B [, A [, space]])`.
    #[inline]
    pub(crate) fn native_rgb_pos(&self, args: &[Value]) -> Value {
        let x = args.first().and_then(Value::as_num).unwrap_or(0.0);
        let y = args.get(1).and_then(Value::as_num).unwrap_or(0.0);
        let z = args.get(2).and_then(Value::as_num).unwrap_or(0.0);
        // BYOND 516.1694: explicit `null` as the 4th argument omits alpha instead of treating it as 0.
        let alpha = args.get(3).and_then(|v| (!matches!(v, Value::Null)).then(|| v.as_num().unwrap_or(0.0)));
        let space = args.get(4).and_then(Value::as_num).unwrap_or(0.0) as i32;
        eval_rgb(x, y, z, alpha, space)
    }

    /// rgb(R, G, B, A, space), or named components: r/g/b, h/s/v, h/s/l, h/c/y.
    pub(crate) fn native_rgb(&self, args: Vec<(Option<String>, Value)>) -> Value {
        let mut comp: [Option<f32>; 3] = [None; 3];
        let (mut alpha, mut space, mut named_space) = (None, None, None);
        let mut filled: u8 = 0;
        for (name, value) in args {
            let n = value.as_num();
            match name.as_deref() {
                None => {
                    if let Some(slot) = (0..5u8).find(|&s| (filled & (1 << s)) == 0) {
                        filled |= 1 << slot;
                        match slot {
                            0..=2 => comp[slot as usize] = n,
                            3 => alpha = (!matches!(value, Value::Null)).then(|| n.unwrap_or(0.0)),
                            4 => space = n,
                            _ => {}
                        }
                    }
                }
                Some("space") => {
                    filled |= 1 << 4;
                    space = n;
                }
                Some("luma") => {
                    filled |= 1 << 2;
                    named_space = named_space.or(Some(3.0));
                    comp[2] = n;
                }
                Some(key) => match key.as_bytes().first().map(u8::to_ascii_lowercase) {
                    Some(b'r' | b'h') => {
                        filled |= 1 << 0;
                        comp[0] = n;
                    }
                    Some(b'g' | b's') => {
                        filled |= 1 << 1;
                        comp[1] = n;
                    }
                    Some(b'c') => {
                        filled |= 1 << 1;
                        named_space = Some(3.0);
                        comp[1] = n;
                    }
                    Some(b'b') => {
                        filled |= 1 << 2;
                        comp[2] = n;
                    }
                    Some(b'v') => {
                        filled |= 1 << 2;
                        named_space = named_space.or(Some(1.0));
                        comp[2] = n;
                    }
                    Some(b'l') => {
                        filled |= 1 << 2;
                        named_space = named_space.or(Some(2.0));
                        comp[2] = n;
                    }
                    Some(b'y') => {
                        filled |= 1 << 2;
                        named_space = named_space.or(Some(3.0));
                        comp[2] = n;
                    }
                    Some(b'a') => {
                        filled |= 1 << 3;
                        alpha = (!matches!(value, Value::Null)).then_some(n).flatten();
                    }
                    _ => {}
                },
            }
        }
        let space = space.or(named_space).unwrap_or(0.0) as i32;
        let [x, y, z] = comp.map(|c| c.unwrap_or(0.0));
        eval_rgb(x, y, z, alpha, space)
    }

    #[inline]
    pub(crate) fn native_rgb2num_pos(&self, args: &[Value]) -> RtResult<Value> {
        let color = match args.first() {
            None | Some(Value::Null) => "white",
            Some(Value::Text(color)) => color.as_str(),
            _ => return err("bad color"),
        };
        let space = args.get(1).and_then(Value::as_num).unwrap_or(0.0) as i32;
        match rgb2num(color, space) {
            Some(value) => Ok(value),
            None => err("bad color"),
        }
    }

    pub(crate) fn native_rgb2num(&self, args: Vec<(Option<String>, Value)>) -> RtResult<Value> {
        let color = match args.first().map(|(_, value)| value) {
            None | Some(Value::Null) => "white",
            Some(Value::Text(color)) => color.as_str(),
            _ => return err("bad color"),
        };
        let space = args.iter().skip(1).find(|(name, _)| name.is_none() || name.as_deref() == Some("space"))
            .and_then(|(_, value)| value.as_num()).unwrap_or(0.0) as i32;
        match rgb2num(color, space) {
            Some(value) => Ok(value),
            None => err("bad color"),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{run_headless_case, HeadlessConfig};

    #[test]
    fn rgb_and_gradient_byond_parity() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("color_parity.dme");
        std::fs::write(
            &dme,
            r#"
/proc/try_grad(list/args)
	try
		return "[gradient(arglist(args))]"
	catch(var/exception/e)
		return "ERR:[e.name]"

/world/New()
	world.log << "[rgb(h=0, s=0, v=100, 50)] [rgb(r=1, g=2, b=3)] [rgb(red=1, green=2, blue=3)] [rgb(1, 2, 3)]"
	world.log << "[try_grad(list(0, "white", 0.5, new /datum(), 1, "white", 0.75))]"
	world.log << "[try_grad(list("red", "blue", "index"=0.5))]"
	world.log << "[try_grad(list("red", "blue", 0.5, "index"=0.25))]"
	world.log << "[try_grad(list("red", "blue", 0.5, "index"=1))]"
	world.log << "[try_grad(list("red", "blue"))]"
	world.log << "[try_grad(list(list(), 0.5))]"
	del(world)
"#,
        )
        .unwrap();
        for vm_enabled in [true, false] {
            let res = run_headless_case(
                &dme,
                &HeadlessConfig {
                    vm_enabled,
                    gc_verify: true,
                    max_ticks: 10,
                    trusted: true,
                    lenient: false,
                    ..HeadlessConfig::default()
                },
            )
            .unwrap();
            assert_eq!(
                res.world_log,
                vec![
                    "#ffffff32 #010203 #010203 #010203",
                    "#7f7f7f7f",
                    "#7f007f",
                    "#0000ff",
                    "#00000000",
                    "ERR:missing index",
                    "ERR:bad gradient",
                ],
                "vm_enabled={vm_enabled}"
            );
        }
    }
}
