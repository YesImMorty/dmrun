use rand::Rng;
use sha2::{Digest, Sha256};

use super::encoding::{base32, base64};

pub fn file_seek_line(path: &str, line_arg: &str) -> String {
    let Ok(idx) = line_arg.trim().parse::<usize>() else { return String::new() };
    let Ok(bytes) = std::fs::read(path) else { return String::new() };
    let text = String::from_utf8_lossy(&bytes);
    text.lines().nth(idx).unwrap_or("").trim_end_matches('\r').to_string()
}

fn json_to_toml(v: &serde_json::Value) -> Option<toml::Value> {
    Some(match v {
        serde_json::Value::Null => return None,
        serde_json::Value::Bool(b) => toml::Value::Boolean(*b),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                toml::Value::Integer(i)
            } else {
                toml::Value::Float(n.as_f64()?)
            }
        }
        serde_json::Value::String(s) => toml::Value::String(s.clone()),
        serde_json::Value::Array(arr) => toml::Value::Array(arr.iter().filter_map(json_to_toml).collect()),
        serde_json::Value::Object(map) => {
            let mut tbl = toml::map::Map::new();
            for (k, val) in map {
                if let Some(tv) = json_to_toml(val) {
                    tbl.insert(k.clone(), tv);
                }
            }
            toml::Value::Table(tbl)
        }
    })
}

pub fn toml_encode(json: &str) -> String {
    let out = serde_json::from_str::<serde_json::Value>(json)
        .map_err(|e| e.to_string())
        .and_then(|v| json_to_toml(&v).ok_or_else(|| "cannot encode null as top-level TOML".to_string()))
        .and_then(|tv| toml::to_string(&tv).map_err(|e| e.to_string()));
    match out {
        Ok(content) => serde_json::json!({ "success": true, "content": content }).to_string(),
        Err(e) => serde_json::json!({ "success": false, "content": e }).to_string(),
    }
}

fn chacha20_block(key: &[u8; 32], counter: u32, nonce: &[u8; 12]) -> [u8; 64] {
    let mut state = [0u32; 16];
    state[0] = 0x6170_7865;
    state[1] = 0x3320_646e;
    state[2] = 0x7962_2d32;
    state[3] = 0x6b20_6574;
    for i in 0..8 {
        state[4 + i] = u32::from_le_bytes(key[i * 4..i * 4 + 4].try_into().unwrap());
    }
    state[12] = counter;
    for i in 0..3 {
        state[13 + i] = u32::from_le_bytes(nonce[i * 4..i * 4 + 4].try_into().unwrap());
    }
    let initial = state;
    macro_rules! qr {
        ($a:expr, $b:expr, $c:expr, $d:expr) => {
            state[$a] = state[$a].wrapping_add(state[$b]); state[$d] = (state[$d] ^ state[$a]).rotate_left(16);
            state[$c] = state[$c].wrapping_add(state[$d]); state[$b] = (state[$b] ^ state[$c]).rotate_left(12);
            state[$a] = state[$a].wrapping_add(state[$b]); state[$d] = (state[$d] ^ state[$a]).rotate_left(8);
            state[$c] = state[$c].wrapping_add(state[$d]); state[$b] = (state[$b] ^ state[$c]).rotate_left(7);
        };
    }
    for _ in 0..10 {
        qr!(0, 4, 8, 12); qr!(1, 5, 9, 13); qr!(2, 6, 10, 14); qr!(3, 7, 11, 15);
        qr!(0, 5, 10, 15); qr!(1, 6, 11, 12); qr!(2, 7, 8, 13); qr!(3, 4, 9, 14);
    }
    let mut out = [0u8; 64];
    for i in 0..16 {
        let word = state[i].wrapping_add(initial[i]).to_le_bytes();
        out[i * 4..i * 4 + 4].copy_from_slice(&word);
    }
    out
}

fn chacha20_bytes(key: &[u8; 32], n_bytes: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(n_bytes);
    let nonce = [0u8; 12];
    let mut counter = 0u32;
    while out.len() < n_bytes {
        let block = chacha20_block(key, counter, &nonce);
        let take = (n_bytes - out.len()).min(64);
        out.extend_from_slice(&block[..take]);
        counter = counter.wrapping_add(1);
    }
    out
}

fn format_rng_bytes(format: &str, n_bytes_arg: &str, key: [u8; 32]) -> String {
    let Ok(n) = n_bytes_arg.trim().parse::<usize>() else { return "ERROR: invalid byte count".into() };
    if n == 0 || n > 1024 * 1024 {
        return "ERROR: n_bytes must be a positive integer".into();
    }
    let raw = chacha20_bytes(&key, n);
    match format {
        "hex" => raw.iter().map(|b| format!("{b:02x}")).collect(),
        "alphanumeric" => {
            const AN: &[u8; 62] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
            raw.iter().map(|&b| AN[(b as usize) % 62] as char).collect()
        }
        "base32_rfc4648" => base32(&raw, false),
        "base32_rfc4648_pad" => base32(&raw, true),
        "base64" => base64(&raw),
        _ => format!("ERROR: unknown format {format}"),
    }
}

pub fn csprng_chacha20(format: &str, n_bytes: &str) -> String {
    let key: [u8; 32] = rand::random();
    format_rng_bytes(format, n_bytes, key)
}

pub fn prng_chacha20_seeded(format: &str, n_bytes: &str, seed: &str) -> String {
    let key: [u8; 32] = Sha256::digest(seed.as_bytes()).into();
    format_rng_bytes(format, n_bytes, key)
}

fn parse_hex_rgba(data: &str, count: usize) -> Result<Vec<lodepng::RGBA>, String> {
    let s = data.trim();
    let hex_byte = |b: &[u8]| -> Option<u8> {
        let hi = (b[0] as char).to_digit(16)?;
        let lo = (b[1] as char).to_digit(16)?;
        Some(((hi << 4) | lo) as u8)
    };
    let bytes = s.as_bytes();
    let mut pixels = Vec::with_capacity(count);
    if bytes.len() == count * 9 {
        for chunk in bytes.chunks_exact(9) {
            if chunk[0] != b'#' { return Err("expected '#' pixel prefix".into()); }
            pixels.push(lodepng::RGBA::new(
                hex_byte(&chunk[1..3]).ok_or("invalid hex")?,
                hex_byte(&chunk[3..5]).ok_or("invalid hex")?,
                hex_byte(&chunk[5..7]).ok_or("invalid hex")?,
                hex_byte(&chunk[7..9]).ok_or("invalid hex")?,
            ));
        }
        Ok(pixels)
    } else if bytes.len() == count * 7 {
        for chunk in bytes.chunks_exact(7) {
            if chunk[0] != b'#' { return Err("expected '#' pixel prefix".into()); }
            pixels.push(lodepng::RGBA::new(
                hex_byte(&chunk[1..3]).ok_or("invalid hex")?,
                hex_byte(&chunk[3..5]).ok_or("invalid hex")?,
                hex_byte(&chunk[5..7]).ok_or("invalid hex")?,
                255,
            ));
        }
        Ok(pixels)
    } else {
        Err(format!("data length {} does not match {} pixels", bytes.len(), count))
    }
}

pub fn dmi_create_png(path: &str, w_arg: &str, h_arg: &str, data: &str) -> String {
    let (Ok(w), Ok(h)) = (w_arg.trim().parse::<usize>(), h_arg.trim().parse::<usize>()) else {
        return "invalid PNG dimensions".into();
    };
    if w == 0 || h == 0 {
        return "PNG dimensions must be positive".into();
    }
    let Some(count) = w.checked_mul(h) else { return "dimensions overflow".into() };
    let pixels = match parse_hex_rgba(data, count) {
        Ok(p) => p,
        Err(e) => return e,
    };
    if let Some(parent) = std::path::Path::new(path).parent().filter(|p| !p.as_os_str().is_empty()) {
        if let Err(e) = std::fs::create_dir_all(parent) {
            return e.to_string();
        }
    }
    match lodepng::encode32_file(path, &pixels, w, h) {
        Ok(()) => { crate::icons::invalidate(path); String::new() }
        Err(e) => e.to_string(),
    }
}

pub fn dmi_resize_png(path: &str, w_arg: &str, h_arg: &str, resizetype: &str) -> String {
    let (Ok(nw), Ok(nh)) = (w_arg.trim().parse::<usize>(), h_arg.trim().parse::<usize>()) else {
        return "invalid PNG dimensions".into();
    };
    if nw == 0 || nh == 0 {
        return "PNG dimensions must be positive".into();
    }
    let raw = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => return e.to_string(),
    };
    let mut dec = lodepng::Decoder::new();
    let img = match dec.decode(&raw) {
        Ok(lodepng::Image::RGBA(b)) => b,
        Ok(_) => return "expected RGBA PNG".into(),
        Err(e) => return e.to_string(),
    };
    let desc = dec.info_png().text_keys().find(|(k, _)| *k == b"Description").and_then(|(_, v)| std::str::from_utf8(v).ok()).map(str::to_string);
    let nearest = resizetype.eq_ignore_ascii_case("nearest");
    let mut out = vec![lodepng::RGBA::new(0, 0, 0, 0); nw * nh];
    let (ow, oh) = (img.width, img.height);
    for y in 0..nh {
        for x in 0..nw {
            if nearest {
                let sx = (x * ow / nw).min(ow - 1);
                let sy = (y * oh / nh).min(oh - 1);
                out[y * nw + x] = img.buffer[sy * ow + sx];
            } else {
                let fx = ((x as f64 + 0.5) * ow as f64 / nw as f64 - 0.5).clamp(0.0, (ow - 1) as f64);
                let fy = ((y as f64 + 0.5) * oh as f64 / nh as f64 - 0.5).clamp(0.0, (oh - 1) as f64);
                let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
                let (x1, y1) = ((x0 + 1).min(ow - 1), (y0 + 1).min(oh - 1));
                let (tx, ty) = (fx - x0 as f64, fy - y0 as f64);
                let c00 = img.buffer[y0 * ow + x0];
                let c10 = img.buffer[y0 * ow + x1];
                let c01 = img.buffer[y1 * ow + x0];
                let c11 = img.buffer[y1 * ow + x1];
                let lerp = |a: u8, b: u8, c: u8, d: u8| -> u8 {
                    let top = a as f64 * (1.0 - tx) + b as f64 * tx;
                    let bot = c as f64 * (1.0 - tx) + d as f64 * tx;
                    (top * (1.0 - ty) + bot * ty).round().clamp(0.0, 255.0) as u8
                };
                out[y * nw + x] = lodepng::RGBA::new(
                    lerp(c00.r, c10.r, c01.r, c11.r),
                    lerp(c00.g, c10.g, c01.g, c11.g),
                    lerp(c00.b, c10.b, c01.b, c11.b),
                    lerp(c00.a, c10.a, c01.a, c11.a),
                );
            }
        }
    }
    let mut enc = lodepng::Encoder::new();
    enc.set_auto_convert(false);
    enc.set_text_compression(true);
    if let Some(d) = desc {
        if let Err(e) = enc.info_png_mut().add_text("Description", &d) {
            return e.to_string();
        }
    }
    match enc.encode_file(path, &out, nw, nh) {
        Ok(()) => { crate::icons::invalidate(path); String::new() }
        Err(e) => e.to_string(),
    }
}

pub fn dmi_inject_metadata(path: &str, meta_json: &str) -> String {
    let val: serde_json::Value = match serde_json::from_str(meta_json) {
        Ok(v) => v,
        Err(e) => return e.to_string(),
    };
    let Some(w) = val.get("width").and_then(|v| v.as_u64()) else { return "missing metadata width".into() };
    let Some(h) = val.get("height").and_then(|v| v.as_u64()) else { return "missing metadata height".into() };
    let mut desc = format!("# BEGIN DMI\nversion = 4.0\n\twidth = {w}\n\theight = {h}\n");
    if let Some(states) = val.get("states").and_then(|v| v.as_array()) {
        for st in states {
            let name = st.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let dirs = st.get("dirs").and_then(|v| v.as_u64()).unwrap_or(1);
            let delays: Vec<f64> = st.get("delays").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_f64()).collect()).unwrap_or_default();
            let frames = st.get("frames").and_then(|v| v.as_u64()).unwrap_or_else(|| delays.len().max(1) as u64);
            desc.push_str(&format!("state = \"{}\"\n\tdirs = {dirs}\n\tframes = {frames}\n", dm::dmi::escape_name(name)));
            if !delays.is_empty() && frames > 1 {
                let formatted: Vec<String> = delays.iter().map(|d| crate::text::fmt_num(*d as f32)).collect();
                desc.push_str(&format!("\tdelay = {}\n", formatted.join(",")));
            }
            if let Some(lp) = st.get("loop").and_then(|v| v.as_u64()).filter(|&n| n > 0) {
                desc.push_str(&format!("\tloop = {lp}\n"));
            }
            if st.get("rewind").is_some_and(|v| v == true || v == 1) {
                desc.push_str("\trewind = 1\n");
            }
            if st.get("movement").is_some_and(|v| v == true || v == 1) {
                desc.push_str("\tmovement = 1\n");
            }
        }
    }
    desc.push_str("# END DMI\n");
    let img = match lodepng::decode32_file(path) {
        Ok(i) => i,
        Err(e) => return e.to_string(),
    };
    let mut enc = lodepng::Encoder::new();
    enc.set_auto_convert(false);
    enc.set_text_compression(true);
    if let Err(e) = enc.info_png_mut().add_text("Description", &desc) {
        return e.to_string();
    }
    match enc.encode_file(path, &img.buffer, img.width, img.height) {
        Ok(()) => { crate::icons::invalidate(path); String::new() }
        Err(e) => e.to_string(),
    }
}

pub fn dmi_read_metadata_json(path: &str) -> String {
    match dm::dmi::Metadata::read_description(std::path::Path::new(path)) {
        Ok(meta) => serde_json::json!({
            "width": meta.width,
            "height": meta.height,
            "states": meta.states.iter().map(|st| {
                let mut obj = serde_json::json!({
                    "name": st.name,
                    "dirs": st.dirs.count(),
                });
                if let dm::dmi::Frames::Delays(d) = &st.frames {
                    obj["delays"] = serde_json::json!(d);
                }
                if st.rewind { obj["rewind"] = serde_json::json!(true); }
                if st.movement { obj["movement"] = serde_json::json!(true); }
                if st.loop_ > 0 { obj["loop"] = serde_json::json!(st.loop_); }
                obj
            }).collect::<Vec<_>>(),
        }).to_string(),
        Err(e) => e.to_string(),
    }
}

fn seeded_rng(seed: &str) -> rand::rngs::SmallRng {
    use rand::SeedableRng;
    let digest: [u8; 32] = Sha256::digest(seed.as_bytes()).into();
    rand::rngs::SmallRng::from_seed(digest)
}

pub fn noise_get_at_coordinates(seed: &str, x_arg: &str, y_arg: &str) -> String {
    let (Ok(x), Ok(y)) = (x_arg.trim().parse::<f64>(), y_arg.trim().parse::<f64>()) else { return "0".into() };
    let h = super::encoding::xxh64(seed.as_bytes(), 0);
    let grad = |ix: i64, iy: i64, dx: f64, dy: f64| -> f64 {
        let mut z = h ^ (ix as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (iy as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 30)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        let angle = (z as f64 / u64::MAX as f64) * std::f64::consts::TAU;
        angle.cos() * dx + angle.sin() * dy
    };
    let fade = |t: f64| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let x0 = x.floor() as i64;
    let y0 = y.floor() as i64;
    let dx = x - x0 as f64;
    let dy = y - y0 as f64;
    let u = fade(dx);
    let v = fade(dy);
    let n00 = grad(x0, y0, dx, dy);
    let n10 = grad(x0 + 1, y0, dx - 1.0, dy);
    let n01 = grad(x0, y0 + 1, dx, dy - 1.0);
    let n11 = grad(x0 + 1, y0 + 1, dx - 1.0, dy - 1.0);
    let nx0 = n00 + u * (n10 - n00);
    let nx1 = n01 + u * (n11 - n01);
    let val = nx0 + v * (nx1 - nx0);
    // Preserve the existing eight decimal places. Full precision changes
    // the rounded string at some coordinates in seeded worlds.
    #[expect(clippy::approx_constant)]
    const NOISE_SCALE: f64 = 0.70710678;
    let norm = ((val * NOISE_SCALE + 1.0) * 0.5).clamp(0.0, 1.0);
    format!("{norm:.6}")
}

pub fn cnoise_generate(pct_arg: &str, iter_arg: &str, birth_arg: &str, death_arg: &str, w_arg: &str, h_arg: &str) -> String {
    let Ok(pct) = pct_arg.trim().parse::<f64>() else { return String::new() };
    let Ok(iters) = iter_arg.trim().parse::<usize>() else { return String::new() };
    let Ok(birth) = birth_arg.trim().parse::<usize>() else { return String::new() };
    let Ok(death) = death_arg.trim().parse::<usize>() else { return String::new() };
    let (Ok(w), Ok(h)) = (w_arg.trim().parse::<usize>(), h_arg.trim().parse::<usize>()) else { return String::new() };
    if w == 0 || h == 0 || w * h > 4_000_000 { return String::new(); }
    let mut rng = rand::rng();
    let p = (pct / 100.0).clamp(0.0, 1.0);
    let mut grid: Vec<bool> = (0..w * h).map(|_| rng.random::<f64>() < p).collect();
    let mut next = grid.clone();
    for _ in 0..iters.min(64) {
        for y in 0..h {
            for x in 0..w {
                let mut alive = 0usize;
                for dy in -1isize..=1 {
                    for dx in -1isize..=1 {
                        if dx == 0 && dy == 0 { continue; }
                        let (nx, ny) = (x as isize + dx, y as isize + dy);
                        if nx < 0 || ny < 0 || nx >= w as isize || ny >= h as isize || grid[ny as usize * w + nx as usize] {
                            alive += 1;
                        }
                    }
                }
                let cur = grid[y * w + x];
                next[y * w + x] = if cur { alive >= death } else { alive > birth };
            }
        }
        std::mem::swap(&mut grid, &mut next);
    }
    grid.into_iter().map(|b| if b { '1' } else { '0' }).collect()
}

pub fn noise_poisson_map(seed: &str, w_arg: &str, h_arg: &str, rad_arg: &str) -> String {
    let (Ok(w), Ok(h)) = (w_arg.trim().parse::<usize>(), h_arg.trim().parse::<usize>()) else { return String::new() };
    let Ok(r) = rad_arg.trim().parse::<f64>() else { return String::new() };
    if w == 0 || h == 0 || w * h > 4_000_000 { return String::new(); }
    let r = r.max(1.0);
    let cell = r / std::f64::consts::SQRT_2;
    let gw = ((w as f64) / cell).ceil() as usize + 1;
    let gh = ((h as f64) / cell).ceil() as usize + 1;
    let mut bg: Vec<Option<(f64, f64)>> = vec![None; gw * gh];
    let mut out = vec![b'0'; w * h];
    let mut rng = seeded_rng(seed);
    let mut active = Vec::new();
    let start = (rng.random::<f64>() * w as f64, rng.random::<f64>() * h as f64);
    let place = |pt: (f64, f64), bg: &mut [Option<(f64, f64)>], out: &mut [u8]| {
        let gx = (pt.0 / cell) as usize;
        let gy = (pt.1 / cell) as usize;
        bg[gy * gw + gx] = Some(pt);
        let (px, py) = (pt.0 as usize, pt.1 as usize);
        if px < w && py < h { out[py * w + px] = b'1'; }
    };
    place(start, &mut bg, &mut out);
    active.push(start);
    let r2 = r * r;
    while !active.is_empty() {
        let idx = rng.random_range(0..active.len());
        let p = active[idx];
        let mut found = false;
        for _ in 0..30 {
            let ang = rng.random::<f64>() * std::f64::consts::TAU;
            let dist = r * (1.0 + rng.random::<f64>());
            let nx = p.0 + ang.cos() * dist;
            let ny = p.1 + ang.sin() * dist;
            if nx < 0.0 || ny < 0.0 || nx >= w as f64 || ny >= h as f64 { continue; }
            let gx = (nx / cell) as isize;
            let gy = (ny / cell) as isize;
            let mut ok = true;
            'nbr: for oy in -2isize..=2 {
                for ox in -2isize..=2 {
                    let (cx, cy) = (gx + ox, gy + oy);
                    if cx >= 0 && cy >= 0 && (cx as usize) < gw && (cy as usize) < gh {
                        if let Some((qx, qy)) = bg[cy as usize * gw + cx as usize] {
                            let dx = qx - nx;
                            let dy = qy - ny;
                            if dx * dx + dy * dy < r2 { ok = false; break 'nbr; }
                        }
                    }
                }
            }
            if ok {
                place((nx, ny), &mut bg, &mut out);
                active.push((nx, ny));
                found = true;
                break;
            }
        }
        if !found { active.swap_remove(idx); }
    }
    String::from_utf8(out).unwrap()
}

const BLOCKED_HTML_TAGS: &[&str] = &[
    "script", "style", "iframe", "object", "embed", "applet", "template",
    "noframes", "noscript", "svg", "math", "xmp", "base", "meta", "link",
    "form", "input", "button", "textarea", "select", "option",
];

const RAW_DROP_HTML_TAGS: &[&str] = &[
    "script", "style", "iframe", "object", "embed", "applet", "template",
    "noframes", "noscript", "svg", "math", "xmp", "textarea", "title",
];

const URL_ATTRS: &[&str] = &[
    "href", "src", "action", "formaction", "cite", "poster", "background",
    "lowsrc", "dynsrc", "xlink:href",
];

fn escape_html_text(raw: &str, out: &mut String) {
    for ch in raw.chars() {
        match ch {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
}

fn escape_html_attr(raw: &str, out: &mut String) {
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
}

fn decode_html_entities(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'&' {
            if let Some(semi_rel) = raw[i..].find(';').filter(|&r| r <= 12) {
                let entity = &raw[i + 1..i + semi_rel];
                let decoded = if let Some(hex) = entity.strip_prefix("#x").or_else(|| entity.strip_prefix("#X")) {
                    u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
                } else if let Some(dec) = entity.strip_prefix('#') {
                    dec.parse::<u32>().ok().and_then(char::from_u32)
                } else {
                    match entity.to_ascii_lowercase().as_str() {
                        "amp" => Some('&'),
                        "lt" => Some('<'),
                        "gt" => Some('>'),
                        "quot" => Some('"'),
                        "apos" => Some('\''),
                        "colon" => Some(':'),
                        "tab" => Some('\t'),
                        "newline" => Some('\n'),
                        _ => None,
                    }
                };
                if let Some(ch) = decoded {
                    out.push(ch);
                    i += semi_rel + 1;
                    continue;
                }
            }
        }
        let ch = raw[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn is_safe_url_attr(decoded_val: &str) -> bool {
    // Strip ASCII whitespace and control chars before inspecting URL scheme (HTML5 URL parsing rules).
    let compact: String = decoded_val
        .chars()
        .filter(|c| !c.is_ascii_control() && !c.is_ascii_whitespace())
        .collect();
    let lower = compact.to_ascii_lowercase();
    if let Some(colon) = lower.find(':') {
        let prefix = &lower[..colon];
        // Relative URLs containing ':' only after '/', '?', or '#' have no scheme.
        if !prefix.contains('/') && !prefix.contains('?') && !prefix.contains('#') {
            return matches!(prefix, "http" | "https" | "mailto");
        }
    }
    true
}

fn is_safe_style_attr(decoded_val: &str) -> bool {
    let lower = decoded_val.to_ascii_lowercase();
    // Strip CSS comments and backslash escapes that could split forbidden keywords.
    let mut cleaned = String::with_capacity(lower.len());
    let mut chars = lower.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '/' && chars.peek() == Some(&'*') {
            chars.next();
            while let Some(cc) = chars.next() {
                if cc == '*' && chars.peek() == Some(&'/') {
                    chars.next();
                    break;
                }
            }
            continue;
        }
        if c == '\\' || c.is_ascii_control() || c.is_ascii_whitespace() {
            continue;
        }
        cleaned.push(c);
    }
    !cleaned.contains("expression(")
        && !cleaned.contains("url(")
        && !cleaned.contains("javascript:")
        && !cleaned.contains("vbscript:")
        && !cleaned.contains("@import")
        && !cleaned.contains("behavior:")
        && !cleaned.contains("-moz-binding")
}

fn find_closing_tag_end(haystack: &str, tag: &str) -> Option<usize> {
    let lower = haystack.to_ascii_lowercase();
    let needle = format!("</{tag}");
    let mut pos = 0;
    while let Some(rel) = lower[pos..].find(&needle) {
        let start = pos + rel;
        let after = start + needle.len();
        let boundary_ok = lower[after..]
            .chars()
            .next()
            .is_some_and(|c| c == '>' || c.is_ascii_whitespace() || c == '/');
        if boundary_ok {
            if let Some(gt_rel) = lower[after..].find('>') {
                return Some(after + gt_rel + 1);
            }
            return None;
        }
        pos = after;
    }
    None
}

fn find_tag_close(slice: &str) -> Option<(usize, bool)> {
    // Scan from after '<' for the matching '>' outside quoted attribute values.
    // Returns (offset_of_gt, saw_unquoted_lt).
    let mut quote: Option<u8> = None;
    for (idx, b) in slice.bytes().enumerate() {
        match quote {
            Some(q) => {
                if b == q {
                    quote = None;
                }
            }
            None => match b {
                b'"' | b'\'' => quote = Some(b),
                b'<' => return Some((idx, true)),
                b'>' => return Some((idx, false)),
                _ => {}
            },
        }
    }
    None
}

pub fn sanitize_html(text: &str, attr_json: &str, tag_json: &str) -> String {
    let tags: std::collections::HashSet<String> = serde_json::from_str::<Vec<String>>(tag_json)
        .unwrap_or_default()
        .into_iter()
        .map(|s| s.to_ascii_lowercase())
        .filter(|t| !BLOCKED_HTML_TAGS.contains(&t.as_str()))
        .collect();
    let attrs: std::collections::HashSet<String> = serde_json::from_str::<Vec<String>>(attr_json)
        .unwrap_or_default()
        .into_iter()
        .map(|s| s.to_ascii_lowercase())
        .filter(|a| !a.starts_with("on") && a != "srcdoc" && a != "formaction")
        .collect();

    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let Some(rel) = text[i..].find('<') else {
            escape_html_text(&text[i..], &mut out);
            break;
        };
        escape_html_text(&text[i..i + rel], &mut out);
        let start = i + rel;
        let Some((inner_end, saw_unquoted_lt)) = find_tag_close(&text[start + 1..]) else {
            // Never leak unclosed '<' raw into output (prevents attribute/tag injection when
            // embedded inside surrounding HTML).
            out.push_str("&lt;");
            i = start + 1;
            continue;
        };
        if saw_unquoted_lt {
            // Unquoted '<' before '>' (e.g. `<<script>alert(1)</script>`): treat the
            // outer '<' as literal text so nested tags cannot be smuggled.
            out.push_str("&lt;");
            i = start + 1;
            continue;
        }
        let end_rel = inner_end + 1;
        let inside = &text[start + 1..start + end_rel];
        let trimmed = inside.trim();
        let closing = trimmed.starts_with('/');
        let rest = trimmed.trim_start_matches('/').trim();
        let self_close = !closing && rest.ends_with('/');
        let body = rest.trim_end_matches('/').trim();
        let tag_end = body
            .find(|c: char| c.is_ascii_whitespace() || c == '/')
            .unwrap_or(body.len());
        let tag = body[..tag_end].to_ascii_lowercase();

        // Drop dangerous raw-text elements along with their entire body up to </tag>.
        if !closing && RAW_DROP_HTML_TAGS.contains(&tag.as_str()) {
            let after_open = start + end_rel + 1;
            if self_close {
                i = after_open;
            } else if let Some(close_end) = find_closing_tag_end(&text[after_open..], &tag) {
                i = after_open + close_end;
            } else {
                // Unclosed <script>/<style> consumes to end of input.
                break;
            }
            continue;
        }

        if !tag.is_empty() && tags.contains(&tag) {
            if closing {
                out.push_str("</");
                out.push_str(&tag);
                out.push('>');
            } else {
                out.push('<');
                out.push_str(&tag);
                let mut cur = body[tag_end..].trim();
                while !cur.is_empty() {
                    cur = cur.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
                    if cur.is_empty() {
                        break;
                    }
                    let name_end = cur
                        .find(|c: char| c.is_ascii_whitespace() || c == '=' || c == '/')
                        .unwrap_or(cur.len());
                    let name = cur[..name_end].to_ascii_lowercase();
                    cur = cur[name_end..].trim_start();
                    let raw_val = if let Some(after_eq) = cur.strip_prefix('=') {
                        let after = after_eq.trim_start();
                        if let Some(q) = after.chars().next().filter(|&c| c == '"' || c == '\'') {
                            if let Some(endq) = after[1..].find(q) {
                                let v = &after[1..1 + endq];
                                cur = &after[2 + endq..];
                                Some(v)
                            } else {
                                let v = &after[1..];
                                cur = "";
                                Some(v)
                            }
                        } else {
                            let endv = after
                                .find(|c: char| c.is_ascii_whitespace())
                                .unwrap_or(after.len());
                            let v = &after[..endv];
                            cur = &after[endv..];
                            Some(v)
                        }
                    } else {
                        None
                    };

                    if name.is_empty() || name.starts_with("on") || !attrs.contains(&name) {
                        continue;
                    }
                    if let Some(v) = raw_val {
                        let decoded = decode_html_entities(v);
                        if URL_ATTRS.contains(&name.as_str()) && !is_safe_url_attr(&decoded) {
                            continue;
                        }
                        if name == "style" && !is_safe_style_attr(&decoded) {
                            continue;
                        }
                        out.push(' ');
                        out.push_str(&name);
                        out.push_str("=\"");
                        escape_html_attr(&decoded, &mut out);
                        out.push('"');
                    } else if !URL_ATTRS.contains(&name.as_str()) && name != "style" {
                        out.push(' ');
                        out.push_str(&name);
                    }
                }
                if self_close {
                    out.push_str(" /");
                }
                out.push('>');
            }
        }
        i = start + end_rel + 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::natives::encoding::{decode_base32, decode_base64, hash};

    #[test]
    fn encoding_and_rng_formats() {
        assert_eq!(hash("base64", b"dmrun").as_deref(), Some("ZG1ydW4="));
        assert_eq!(decode_base64("ZG1ydW4=").as_deref(), Some(b"dmrun".as_slice()));
        assert!(decode_base64("not!base64").is_none());
        let b32p = hash("base32_rfc4648_pad", b"dmrun").unwrap();
        let b32 = hash("base32_rfc4648", b"dmrun").unwrap();
        assert_eq!(decode_base32(&b32p, true).as_deref(), Some(b"dmrun".as_slice()));
        assert_eq!(decode_base32(&b32, false).as_deref(), Some(b"dmrun".as_slice()));
        assert_eq!(hash("xxh64", b"").as_deref(), Some("ef46db3751d8e999"));
        assert_eq!(prng_chacha20_seeded("hex", "8", "seed").len(), 16);
        assert_eq!(prng_chacha20_seeded("hex", "8", "seed"), prng_chacha20_seeded("hex", "8", "seed"));
        assert!(csprng_chacha20("hex", "0").starts_with("ERROR:"));
    }

    #[test]
    fn toml_and_noise_and_html() {
        let enc: serde_json::Value = serde_json::from_str(&toml_encode(r#"{"a":1,"b":"hi","c":null}"#)).unwrap();
        assert_eq!(enc["success"], true);
        assert!(enc["content"].as_str().unwrap().contains("a = 1"));
        let n1 = noise_get_at_coordinates("seed", "1.5", "2.25").parse::<f64>().unwrap();
        assert!((0.0..=1.0).contains(&n1));
        assert_eq!(cnoise_generate("50", "2", "4", "3", "10", "8").len(), 80);
        assert_eq!(noise_poisson_map("seed", "12", "12", "3").len(), 144);
        assert_eq!(sanitize_html("<b onclick=alert(1)>hi</b><script>bad</script>", r#"[]"#, r#"["b"]"#), "<b>hi</b>");
        // Unclosed '<' must be escaped, never leaked raw.
        assert_eq!(sanitize_html("ok<img src=x onerror=alert(1)", r#"["src"]"#, r#"["img"]"#), "ok&lt;img src=x onerror=alert(1)");
        // Encoded/whitespace/data/byond URI schemes must be stripped on href/src.
        assert_eq!(sanitize_html("<a href=\"&#106;avascript:alert(1)\">x</a>", r#"["href"]"#, r#"["a"]"#), "<a>x</a>");
        assert_eq!(sanitize_html("<a href=\"java&#x09;script:alert(1)\">x</a>", r#"["href"]"#, r#"["a"]"#), "<a>x</a>");
        assert_eq!(sanitize_html("<a href=\"data:text/html,<script>1</script>\">x</a>", r#"["href"]"#, r#"["a"]"#), "<a>x</a>");
        assert_eq!(sanitize_html("<a href=\"byond://?src=1;cmd=evil\">x</a>", r#"["href"]"#, r#"["a"]"#), "<a>x</a>");
        assert_eq!(sanitize_html("<a href=\"https://dmrun.org\">ok</a>", r#"["href"]"#, r#"["a"]"#), "<a href=\"https://dmrun.org\">ok</a>");
        // Nested '<' smuggling and <style>/<script> bodies are stripped cleanly.
        assert_eq!(sanitize_html("<<script>alert(1)</script>hi", r#"[]"#, r#"["b"]"#), "&lt;hi");
        assert_eq!(sanitize_html("<style>body{background:url(javascript:1)}</style>ok", r#"[]"#, r#"["style"]"#), "ok");
    }

    #[test]
    fn dmi_roundtrip() {
        let dir = std::env::temp_dir().join(format!("dmrun-rustg-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("test.dmi");
        let ps = p.to_string_lossy().into_owned();
        assert_eq!(dmi_create_png(&ps, "2", "2", "#ff0000ff#00ff00ff#0000ffff#ffffffff"), "");
        assert_eq!(dmi_resize_png(&ps, "4", "4", "nearest"), "");
        assert_eq!(dmi_inject_metadata(&ps, r#"{"width":4,"height":4,"states":[{"name":"s1","dirs":1,"delays":[2,3],"rewind":true}]}"#), "");
        let meta: serde_json::Value = serde_json::from_str(&dmi_read_metadata_json(&ps)).unwrap();
        assert_eq!(meta["width"], 4);
        assert_eq!(meta["states"][0]["name"], "s1");
        assert_eq!(meta["states"][0]["rewind"], true);
        assert_eq!(meta["states"][0]["delays"][1], 3.0);
        assert_eq!(dmi_inject_metadata(&ps, r#"{"width":4,"height":4,"states":[{"name":"q\"b\\"}]}"#), "");
        let meta: serde_json::Value = serde_json::from_str(&dmi_read_metadata_json(&ps)).unwrap();
        assert_eq!(meta["states"][0]["name"], r#"q"b\"#);
        assert_eq!(crate::icons::disk_state_names(&ps), [r#"q\"b\\"#]);
        let txt = dir.join("lines.txt");
        std::fs::write(&txt, "alpha\r\nbeta\ngamma\n").unwrap();
        assert_eq!(file_seek_line(&txt.to_string_lossy(), "1"), "beta");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
