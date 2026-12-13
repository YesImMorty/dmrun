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

/// rgb2num(): the color's components in space, plus alpha when it has one.
fn rgb2num(color: &str, space: i32) -> Option<Value> {
    let (channels, alpha) = color_bytes(color)?;
    let bytes = channels.map(f32::from);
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
    let mut out: Vec<f32> = match space {
        1 => vec![hue, if max > 0.0 { chroma / max * 100.0 } else { 0.0 }, max / 255.0 * 100.0],
        2 => {
            let sum = max + min;
            let saturation = if chroma > 0.0 { chroma / (255.0 - (sum - 255.0).abs()) * 100.0 } else { 0.0 };
            vec![hue, saturation, sum / 510.0 * 100.0]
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
            vec![hue, c * 100.0, y as f32 * 100.0]
        }
        _ => bytes.to_vec(),
    };
    out.extend(alpha.map(f32::from));
    Some(Value::list(out.into_iter().map(Value::Num).collect()))
}

impl Vm {
    /// gradient(stop, stop, ..., index) or gradient(list(...), index): colors
    /// with optional numeric positions before them, "loop", and a color space
    /// (named `space`, or a "space" key in the list).
    pub(crate) fn native_gradient(&self, args: Vec<(Option<String>, Value)>) -> Value {
        let mut space = 0;
        let mut items: Vec<Value> = Vec::new();
        let mut positional: Vec<Value> = Vec::new();
        for (name, v) in args {
            match name.as_deref() {
                Some("space") => space = v.as_num().unwrap_or(0.0) as i32,
                Some("index") => positional.push(v),
                Some(_) => {}
                None => positional.push(v),
            }
        }
        let Some(index) = positional.pop().and_then(|v| v.as_num()) else { return Value::Null };
        if let [Value::List(l)] = positional.as_slice() {
            let l = l.borrow();
            for it in &l.items {
                match (self.flat(it).as_ref(), l.assoc.get(&it.key())) {
                    ("space", Some(sp)) => space = sp.as_num().unwrap_or(0.0) as i32,
                    _ => items.push(it.clone()),
                }
            }
        } else {
            items = positional;
        }
        // Stops: (position if given, rgba).
        let mut looped = false;
        let mut stops: Vec<(Option<f32>, [f32; 4])> = Vec::new();
        let mut alpha = false;
        let mut next_pos = None;
        for it in items {
            match it {
                Value::Num(n) => next_pos = Some(n),
                v => {
                    let t = self.flat(&v).to_string();
                    if t == "loop" {
                        looped = true;
                        continue;
                    }
                    let Some(Value::List(c)) = rgb2num(&t, 0) else { continue };
                    let c: Vec<f32> = c.borrow().items.iter().filter_map(|x| x.as_num()).collect();
                    if c.len() < 3 {
                        continue;
                    }
                    alpha |= c.len() > 3;
                    stops.push((next_pos.take(), [c[0], c[1], c[2], c.get(3).copied().unwrap_or(255.0)]));
                }
            }
        }
        if stops.is_empty() {
            return Value::Null;
        }
        // Missing positions: the first is 0, the last 1, others evenly between known ones.
        let n = stops.len();
        let mut pos: Vec<Option<f32>> = stops.iter().map(|s| s.0).collect();
        if pos[0].is_none() {
            pos[0] = Some(0.0);
        }
        if n > 1 && pos[n - 1].is_none() {
            pos[n - 1] = Some(pos[..n - 1].iter().flatten().fold(1.0f32, |a, b| a.max(*b)));
        }
        let mut i = 0;
        while i < n {
            if pos[i].is_some() {
                i += 1;
                continue;
            }
            let (a, pa) = (i - 1, pos[i - 1].unwrap());
            let b = (i..n).find(|j| pos[*j].is_some()).unwrap_or(n - 1);
            let pb = pos[b].unwrap_or(pa);
            for (k, slot) in pos.iter_mut().enumerate().take(b).skip(i) {
                *slot = Some(pa + (pb - pa) * (k - a) as f32 / (b - a) as f32);
            }
            i = b;
        }
        let pos: Vec<f32> = pos.into_iter().map(|p| p.unwrap_or(0.0)).collect();
        let (lo, hi) = (pos[0], pos[n - 1]);
        let mut x = index;
        if looped && hi > lo {
            x = lo + (x - lo).rem_euclid(hi - lo);
        }
        let color = if x <= lo || n == 1 {
            stops[0].1
        } else if x >= hi {
            stops[n - 1].1
        } else {
            let j = (1..n).find(|j| x <= pos[*j]).unwrap_or(n - 1);
            let (p0, p1) = (pos[j - 1], pos[j]);
            let t = if p1 > p0 { (x - p0) / (p1 - p0) } else { 1.0 };
            let (c0, c1) = (stops[j - 1].1, stops[j].1);
            let mix = |a: f32, b: f32| a + (b - a) * t;
            let a = mix(c0[3], c1[3]);
            if space == 0 {
                [mix(c0[0], c1[0]), mix(c0[1], c1[1]), mix(c0[2], c1[2]), a]
            } else {
                let conv = |c: [f32; 4]| -> Vec<f32> {
                    match rgb2num(&format!("#{:02x}{:02x}{:02x}", c[0] as u8, c[1] as u8, c[2] as u8), space) {
                        Some(Value::List(l)) => l.borrow().items.iter().filter_map(|v| v.as_num()).collect(),
                        _ => vec![0.0; 3],
                    }
                };
                let (h0, h1) = (conv(c0), conv(c1));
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
        if alpha {
            Value::str(&format!("#{:02x}{:02x}{:02x}{:02x}", b(color[0]), b(color[1]), b(color[2]), b(color[3])))
        } else {
            Value::str(&format!("#{:02x}{:02x}{:02x}", b(color[0]), b(color[1]), b(color[2])))
        }
    }

    /// rgb(R, G, B, A, space), or named components: r/g/b, h/s/v, h/s/l, h/c/y.
    pub(crate) fn native_rgb(&self, args: Vec<(Option<String>, Value)>) -> Value {
        let mut comp: [Option<f32>; 3] = [None; 3];
        let (mut alpha, mut space, mut named_space) = (None, None, None);
        let mut pos = 0;
        for (name, value) in args {
            let n = value.as_num();
            match name.as_deref() {
                None => {
                    match pos {
                        0..=2 => comp[pos] = n,
                        3 => alpha = Some(n.unwrap_or(0.0)),
                        4 => space = n,
                        _ => {}
                    }
                    pos += 1;
                }
                Some("r" | "red" | "h" | "hue") => comp[0] = n,
                Some("g" | "green" | "s" | "saturation" | "c" | "chroma") => {
                    if matches!(name.as_deref(), Some("c" | "chroma")) {
                        named_space = Some(3.0);
                    }
                    comp[1] = n;
                }
                Some(k @ ("b" | "blue" | "v" | "value" | "l" | "luminance" | "y" | "luma")) => {
                    named_space = named_space.or(match k {
                        "v" | "value" => Some(1.0),
                        "l" | "luminance" => Some(2.0),
                        "y" | "luma" => Some(3.0),
                        _ => None,
                    });
                    comp[2] = n;
                }
                Some("a" | "alpha") => alpha = n,
                Some("space") => space = n,
                Some(_) => {}
            }
        }
        let space = space.or(named_space).unwrap_or(0.0) as i32;
        let [x, y, z] = comp.map(|c| c.unwrap_or(0.0));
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
        match alpha {
            Some(a) => Value::str(&format!("#{r:02x}{g:02x}{b:02x}{:02x}", a as u8)),
            None => Value::str(&format!("#{r:02x}{g:02x}{b:02x}")),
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
