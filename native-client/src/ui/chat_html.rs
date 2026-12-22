use crate::ui::theme::ThemeColors;
use egui::Color32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatSemantic {
    Danger,
    DangerAlert,
    Warning,
    Notice,
    Radio,
    Security,
    Engineering,
    Medical,
    Science,
    Supply,
    Command,
    Service,
    Syndie,
    Centcom,
    Binary,
    Ooc,
    Ghost,
    Admin,
    Mentor,
    Green,
    Purple,
    Rose,
    Clown,
    Say,
    Name,
    Emote,
    Whisper,
}

impl ChatSemantic {
    fn color(self, dark: bool) -> Color32 {
        use ChatSemantic::*;
        let (night, day) = match self {
            Danger | DangerAlert | Security | Syndie => (0xff939f, 0x9d2138),
            Warning | Engineering => (0xffcd7a, 0x805000),
            Notice | Medical => (0x85def5, 0x08617b),
            Radio | Green | Service => (0x8cdaa4, 0x216338),
            Science | Purple => (0xdaabff, 0x743895),
            Supply => (0xe3b391, 0x7f4a28),
            Command => (0xabc8ff, 0x2d528c),
            Centcom => (0x6edac2, 0x00624c),
            Binary => (0xabe5d7, 0x296358),
            Ooc => (0xf87171, 0x464da2),
            Ghost => (0xc9b5eb, 0x645080),
            Admin | Rose | Clown => (0xffafd3, 0x97345f),
            Mentor => (0xffcb94, 0x82440e),
            Whisper | Emote => return ThemeColors::launcher(dark).text_secondary,
            Say | Name => return ThemeColors::launcher(dark).text_primary,
        };
        rgb24(if dark { night } else { day })
    }
}

fn rgb24(value: u32) -> Color32 {
    let [_, r, g, b] = value.to_be_bytes();
    Color32::from_rgb(r, g, b)
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ChatRun {
    pub text: String,
    pub color: Option<Color32>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub href: Option<String>,
    pub semantic: Option<ChatSemantic>,
    pub background: Option<Color32>,
    pub size: Option<u8>,
    pub strike: bool,
    pub monospace: bool,
    pub quote: bool,
    pub centered: bool,
    pre: bool,
    themed_foreground: bool,
}

impl ChatRun {
    pub fn resolve_color(&self, dark: bool) -> Color32 {
        if !self.themed_foreground {
            if let Some(color) = self.color {
                if dark && color.a() != 0 {
                    let [r, g, b, alpha] = color.to_srgba_unmultiplied();
                    let linear = egui::Rgba::from_srgba_unmultiplied(r, g, b, 255);
                    let luminance = 0.2126 * linear.r() + 0.7152 * linear.g() + 0.0722 * linear.b();
                    if luminance < 0.28 {
                        if r > g.saturating_add(16) && r >= b {
                            return Color32::from_rgba_unmultiplied(0xf8, 0x71, 0x71, alpha);
                        }
                        // Mix in linear light to reach the target luminance without losing hue.
                        let white = (0.425 - luminance) / (1.0 - luminance);
                        let [r, g, b, _] =
                            egui::lerp(linear..=egui::Rgba::WHITE, white).to_srgba_unmultiplied();
                        return Color32::from_rgba_unmultiplied(r, g, b, alpha);
                    }
                }
                return color;
            }
        }
        self.semantic.map(|s| s.color(dark)).unwrap_or_else(|| {
            let palette = ThemeColors::launcher(dark);
            if self.href.is_some() {
                palette.accent_lavender
            } else {
                palette.text_primary
            }
        })
    }

    pub fn resolve_bg(&self, dark: bool) -> Option<Color32> {
        self.background.or_else(|| {
            (self.semantic == Some(ChatSemantic::DangerAlert))
                .then(|| rgb24(if dark { 0x492b35 } else { 0xffe4e7 }))
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatImage {
    pub src: String,
    pub alt: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub href: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatSegment {
    Text(ChatRun),
    Image(ChatImage),
    Break,
    Divider,
}

#[derive(Debug, Clone)]
pub struct ChatEntry {
    pub runs: Vec<ChatRun>,
    pub raw_html: String,
    pub segments: Vec<ChatSegment>,
}

impl ChatEntry {
    pub fn from_html(html: &str) -> Self {
        let segments = parse_chat_segments(html);
        Self {
            runs: text_runs(&segments),
            raw_html: html.into(),
            segments,
        }
    }

    pub fn system(text: &str, color: Color32) -> Self {
        let run = ChatRun {
            text: text.into(),
            color: Some(color),
            ..Default::default()
        };
        Self {
            runs: vec![run.clone()],
            raw_html: text.into(),
            segments: vec![ChatSegment::Text(run)],
        }
    }
}

fn text_runs(segments: &[ChatSegment]) -> Vec<ChatRun> {
    segments
        .iter()
        .filter_map(|s| match s {
            ChatSegment::Text(r) => Some(r.clone()),
            ChatSegment::Break | ChatSegment::Divider => Some(ChatRun {
                text: "\n".into(),
                ..Default::default()
            }),
            ChatSegment::Image(_) => None,
        })
        .collect()
}

pub fn parse_chat_html(html: &str) -> Vec<ChatRun> {
    text_runs(&parse_chat_segments(html))
}

/// Decode only complete non-ASCII UTF-8 scalars. Literal percentages, encoded ASCII
/// and damaged sequences survive, including when followed by a valid sequence.
pub fn decode_percent_utf8(mut s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    while !s.is_empty() {
        let n = s.find('%').unwrap_or(s.len());
        out.push_str(&s[..n]);
        s = &s[n..];
        if s.is_empty() {
            break;
        }
        let octet = |i| {
            if s.as_bytes().get(i) != Some(&b'%') {
                return None;
            }
            u8::from_str_radix(s.get(i + 1..i + 3)?, 16)
                .ok()
                .filter(|_| s.as_bytes()[i + 1..i + 3].iter().all(u8::is_ascii_hexdigit))
        };
        let len = match octet(0) {
            Some(0xc2..=0xdf) => 2,
            Some(0xe0..=0xef) => 3,
            Some(0xf0..=0xf4) => 4,
            _ => 0,
        };
        let mut bytes = [0; 4];
        if len > 0
            && (0..len).all(|i| {
                octet(i * 3).is_some_and(|b| {
                    bytes[i] = b;
                    true
                })
            })
        {
            if let Ok(decoded) = std::str::from_utf8(&bytes[..len]) {
                out.push_str(decoded);
                s = &s[3 * len..];
                continue;
            }
        }
        out.push('%');
        s = &s[1..];
    }
    out
}

fn decode_entities(mut s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    while let Some(i) = s.find('&') {
        out.push_str(&s[..i]);
        s = &s[i + 1..];
        let len = s
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'#')
            .count();
        if s.as_bytes().get(len) == Some(&b';') {
            let name = &s[..len];
            if let Some(n) = name.strip_prefix('#') {
                let value = if let Some(hex) = n.strip_prefix(['x', 'X']) {
                    u32::from_str_radix(hex, 16).ok()
                } else {
                    n.parse().ok()
                };
                if let Some(ch) = value.and_then(char::from_u32) {
                    out.push(ch);
                    s = &s[len + 1..];
                    continue;
                }
            } else if let Some(text) = named_reference(name) {
                out.push_str(text);
                s = &s[len + 1..];
                continue;
            }
        }
        out.push('&');
    }
    out.push_str(s);
    out
}

fn attributes(mut src: &str) -> Vec<(String, String)> {
    let mut attrs = Vec::new();
    while !src.trim_start().is_empty() {
        src = src.trim_start();
        let end = src
            .find(|c: char| c.is_ascii_whitespace() || c == '=')
            .unwrap_or(src.len());
        let name = src[..end].to_ascii_lowercase();
        src = src[end..].trim_start();
        let Some(val) = src.strip_prefix('=') else {
            continue;
        };
        src = val.trim_start();
        let value = if src.starts_with(['\'', '"']) {
            let quote = src.as_bytes()[0] as char;
            src = &src[1..];
            let end = src.find(quote).unwrap_or(src.len());
            let value = &src[..end];
            src = src[end..].trim_start_matches(quote);
            value
        } else {
            let end = src.find(char::is_whitespace).unwrap_or(src.len());
            let value = &src[..end];
            src = &src[end..];
            value
        };
        attrs.push((name, decode_entities(value)));
    }
    attrs
}

fn line_break(out: &mut Vec<ChatSegment>) {
    if matches!(
        out.last(),
        Some(ChatSegment::Image(_) | ChatSegment::Text(_))
    ) {
        out.push(ChatSegment::Break);
    }
}

pub fn sanitize_ballot_glyphs(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '☐' => out.push_str("[ ]"),
            '☑' => out.push_str("[✓]"),
            '☒' => out.push_str("[×]"),
            '✓' if !(out.ends_with('[') && chars.peek() == Some(&']')) => out.push_str("[✓]"),
            _ => out.push(ch),
        }
    }
    out
}

fn push_text(out: &mut Vec<ChatSegment>, style: &ChatRun, raw: &str) {
    let mut text = sanitize_ballot_glyphs(&decode_percent_utf8(&decode_entities(raw)));
    if !style.pre {
        let mut space = match out.last() {
            Some(ChatSegment::Text(r)) => r.text.ends_with(' '),
            Some(ChatSegment::Image(_)) => false,
            _ => true,
        };
        text = text
            .chars()
            .filter_map(|c| {
                if c.is_ascii_whitespace() {
                    let insert = !space;
                    space = true;
                    insert.then_some(' ')
                } else {
                    space = false;
                    Some(c)
                }
            })
            .collect();
    }
    if !text.is_empty() {
        out.push(ChatSegment::Text(ChatRun {
            text,
            ..style.clone()
        }));
    }
}

pub fn parse_chat_segments(mut html: &str) -> Vec<ChatSegment> {
    let mut out = Vec::new();
    let mut stack = vec![(String::new(), ChatRun::default())];
    while !html.is_empty() {
        let style = &stack.last().unwrap().1;
        let end = html.find('<').unwrap_or(html.len());
        if end > 0 {
            push_text(&mut out, style, &html[..end]);
            html = &html[end..];
            continue;
        }
        if html.starts_with("<!--") {
            html = html.split_once("-->").map_or("", |(_, s)| s);
            continue;
        }
        if !html
            .as_bytes()
            .get(1)
            .is_some_and(|b| b.is_ascii_alphabetic() || matches!(b, b'/' | b'!' | b'?'))
        {
            push_text(&mut out, style, "<");
            html = &html[1..];
            continue;
        }
        let mut quote = None;
        let end = html.char_indices().skip(1).find_map(|(i, c)| {
            if quote == Some(c) {
                quote = None;
            } else if quote.is_none() {
                if c == '>' {
                    return Some(i);
                }
                if c == '"' || c == '\'' {
                    quote = Some(c);
                }
            }
            None
        });
        let Some(end) = end else {
            push_text(&mut out, style, html);
            break;
        };
        let raw = html[1..end].trim();
        html = &html[end + 1..];
        let closing = raw.starts_with('/');
        let tag = raw.trim_start_matches('/').trim_end_matches('/');
        let mut parts = tag.splitn(2, char::is_whitespace);
        let name = parts.next().unwrap_or("").to_ascii_lowercase();
        let block = matches!(
            name.as_str(),
            "p" | "div"
                | "fieldset"
                | "legend"
                | "blockquote"
                | "pre"
                | "li"
                | "center"
                | "tr"
                | "h1"
                | "h2"
                | "h3"
        );
        if block {
            line_break(&mut out);
        }
        if closing {
            if name == "br" {
                line_break(&mut out);
            } else if let Some(i) = stack.iter().rposition(|(n, _)| n == &name && !n.is_empty()) {
                stack.truncate(i);
            }
            continue;
        }
        match name.as_str() {
            "script" | "style" | "head" => {
                let marker = format!("</{name}>");
                html = html
                    .to_ascii_lowercase()
                    .find(&marker)
                    .map_or("", |i| &html[i + marker.len()..]);
                continue;
            }
            "br" => {
                line_break(&mut out);
                continue;
            }
            "hr" => {
                if matches!(out.last(), Some(ChatSegment::Break)) {
                    out.pop();
                }
                out.push(ChatSegment::Divider);
                continue;
            }
            "meta" | "link" | "input" | "base" | "!doctype" | "" => continue,
            _ => {}
        }
        let attrs = attributes(parts.next().unwrap_or(""));
        let attr = |key| {
            attrs
                .iter()
                .find(|(n, _)| n == key)
                .map(|(_, v)| v.as_str())
        };
        if name == "img" {
            if let Some(src) = attr("src").filter(|v| !v.is_empty()) {
                out.push(ChatSegment::Image(ChatImage {
                    src: src.into(),
                    alt: attr("alt").unwrap_or("").into(),
                    width: attr("width").and_then(|v| v.parse().ok()),
                    height: attr("height").and_then(|v| v.parse().ok()),
                    href: style.href.clone(),
                }));
            }
            continue;
        }
        let mut next = style.clone();
        match name.as_str() {
            "a" => {
                next.href = attr("href").map(str::to_owned);
                next.underline = next.href.is_some();
                if next.color.is_none() && next.underline {
                    next.color = Some(ThemeColors::launcher(true).accent_lavender);
                    next.themed_foreground = true;
                }
            }
            "legend" | "b" | "strong" | "th" => next.bold = true,
            "i" | "em" => next.italic = true,
            "u" => next.underline = true,
            "s" | "del" => next.strike = true,
            "h1" | "h2" | "h3" => {
                next.bold = true;
                next.size = Some(match name.as_str() {
                    "h1" => 22,
                    "h2" => 19,
                    _ => 16,
                });
            }
            "fieldset" | "blockquote" => next.quote = true,
            "center" => next.centered = true,
            "pre" | "code" => {
                next.monospace = true;
                next.pre |= name == "pre";
            }
            "small" => next.size = Some(11),
            "big" => next.size = Some(17),
            "li" => push_text(&mut out, &next, "• "),
            "font" => {
                if let Some(c) = attr("color").and_then(parse_css_color) {
                    next.color = Some(c);
                    next.themed_foreground = false;
                }
            }
            _ => {}
        }
        if let Some(classes) = attr("class") {
            for class in classes.split_ascii_whitespace() {
                apply_class(class, &mut next);
            }
        }
        if let Some(css) = attr("style") {
            apply_css(css, &mut next);
        }
        if !raw.ends_with('/') {
            stack.push((name, next));
        }
    }
    if matches!(out.last(), Some(ChatSegment::Break)) {
        out.pop();
    }
    out
}

fn apply_class(class: &str, r: &mut ChatRun) {
    use ChatSemantic::*;
    let lower = class.to_ascii_lowercase();
    r.quote |= matches!(
        lower.as_str(),
        "boxed_message" | "fieldset" | "examine_block"
    );
    r.bold |= lower.starts_with("bold")
        || matches!(
            lower.as_str(),
            "userdanger"
                | "name"
                | "greenannounce"
                | "admin"
                | "adminsay"
                | "ooc"
                | "looc"
                | "adminooc"
                | "adminobserverooc"
        );
    r.italic |= matches!(lower.as_str(), "italics" | "italic" | "emote" | "whisper");
    let semantic = match lower.as_str() {
        "danger" | "red" | "redtext" => Danger,
        "userdanger" | "bolddanger" => DangerAlert,
        "warning" | "boldwarning" | "yellow" | "orange" => Warning,
        "notice" | "boldnotice" | "info" | "blue" => Notice,
        "say" => Say,
        "name" => Name,
        "emote" => Emote,
        "whisper" => Whisper,
        "radio" | "common" => Radio,
        "security" => Security,
        "engineering" => Engineering,
        "medical" => Medical,
        "science" => Science,
        "supply" => Supply,
        "command" => Command,
        "service" => Service,
        "syndie" => Syndie,
        "centcom" => Centcom,
        "ai" | "binary" => Binary,
        "ooc" | "looc" | "adminooc" | "adminobserverooc" => Ooc,
        "deadsay" | "ghostalert" => Ghost,
        "admin" | "adminsay" | "ahelp" => Admin,
        "mentor" => Mentor,
        "green" | "greentext" | "greenannounce" => Green,
        "purple" => Purple,
        "rose" => Rose,
        "clown" => Clown,
        "small" | "big" | "reallybig" => {
            r.size = Some(match lower.as_str() {
                "small" => 11,
                "big" => 17,
                _ => 21,
            });
            return;
        }
        _ => return,
    };
    r.semantic = Some(semantic);
    r.color = Some(semantic.color(true));
    r.themed_foreground = true;
}

fn apply_css(css: &str, r: &mut ChatRun) {
    for (k, v) in css.split(';').filter_map(|s| s.split_once(':')) {
        let v = v.trim().to_ascii_lowercase();
        match k.trim().to_ascii_lowercase().as_str() {
            "color" => {
                if let Some(c) = parse_css_color(&v) {
                    r.color = Some(c);
                    r.themed_foreground = false;
                }
            }
            "background" | "background-color" => {
                if let Some(c) = parse_css_color(&v) {
                    r.background = Some(c);
                }
            }
            "font-weight" => {
                r.bold = v == "bold" || v == "bolder" || v.parse::<u16>().is_ok_and(|n| n >= 600)
            }
            "font-style" => r.italic = v == "italic" || v == "oblique",
            "text-decoration" => {
                r.underline = v.contains("underline");
                r.strike = v.contains("line-through");
            }
            "font-size" => {
                let base = r.size.unwrap_or(13) as f32;
                let (n, scale) = if let Some(n) = v.strip_suffix("em") {
                    (n, base)
                } else if let Some(n) = v.strip_suffix('%') {
                    (n, base / 100.)
                } else if let Some(n) = v.strip_suffix("pt") {
                    (n, 4. / 3.)
                } else {
                    (v.trim_end_matches("px"), 1.)
                };
                if let Ok(n) = n.parse::<f32>() {
                    r.size = Some((n * scale).clamp(8., 48.) as u8);
                }
            }
            _ => {}
        }
    }
}

pub fn parse_css_color(value: &str) -> Option<Color32> {
    let lower = value.trim().to_ascii_lowercase();
    let s = lower.as_str();
    if let Some(hex) = s.strip_prefix('#') {
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        return match hex.len() {
            3 => {
                let v = u32::from_str_radix(hex, 16).ok()?;
                Some(Color32::from_rgb(
                    ((v >> 8) * 17) as u8,
                    (((v >> 4) & 15) * 17) as u8,
                    ((v & 15) * 17) as u8,
                ))
            }
            6 => Some(rgb24(u32::from_str_radix(hex, 16).ok()?)),
            _ => None,
        };
    }
    if let Some(body) = s
        .strip_prefix("rgb(")
        .or_else(|| s.strip_prefix("rgba("))
        .and_then(|s| s.strip_suffix(')'))
    {
        let mut parts = body.split(',').map(str::trim);
        let mut component = || {
            let s = parts.next()?;
            let n = if let Some(p) = s.strip_suffix('%') {
                p.parse::<f32>().ok()? * 2.55
            } else {
                s.parse().ok()?
            };
            Some(n.round().clamp(0., 255.) as u8)
        };
        let (r, g, b) = (component()?, component()?, component()?);
        let a = match parts.next() {
            None => 255,
            Some(s) => (s.parse::<f32>().ok()?.clamp(0., 1.) * 255.).round() as u8,
        };
        return Some(Color32::from_rgba_unmultiplied(r, g, b, a));
    }
    if s == "transparent" {
        return Some(Color32::TRANSPARENT);
    }
    Some(rgb24(match s {
        "aliceblue" => 0xf0f8ff,
        "antiquewhite" => 0xfaebd7,
        "aqua" => 0x00ffff,
        "aquamarine" => 0x7fffd4,
        "azure" => 0xf0ffff,
        "beige" => 0xf5f5dc,
        "bisque" => 0xffe4c4,
        "black" => 0x000000,
        "blanchedalmond" => 0xffebcd,
        "blue" => 0x0000ff,
        "blueviolet" => 0x8a2be2,
        "brown" => 0xa52a2a,
        "burlywood" => 0xdeb887,
        "cadetblue" => 0x5f9ea0,
        "chartreuse" => 0x7fff00,
        "chocolate" => 0xd2691e,
        "coral" => 0xff7f50,
        "cornflowerblue" => 0x6495ed,
        "cornsilk" => 0xfff8dc,
        "crimson" => 0xdc143c,
        "cyan" => 0x00ffff,
        "darkblue" => 0x00008b,
        "darkcyan" => 0x008b8b,
        "darkgoldenrod" => 0xb8860b,
        "darkgray" => 0xa9a9a9,
        "darkgreen" => 0x006400,
        "darkgrey" => 0xa9a9a9,
        "darkkhaki" => 0xbdb76b,
        "darkmagenta" => 0x8b008b,
        "darkolivegreen" => 0x556b2f,
        "darkorange" => 0xff8c00,
        "darkorchid" => 0x9932cc,
        "darkred" => 0x8b0000,
        "darksalmon" => 0xe9967a,
        "darkseagreen" => 0x8fbc8f,
        "darkslateblue" => 0x483d8b,
        "darkslategray" => 0x2f4f4f,
        "darkslategrey" => 0x2f4f4f,
        "darkturquoise" => 0x00ced1,
        "darkviolet" => 0x9400d3,
        "deeppink" => 0xff1493,
        "deepskyblue" => 0x00bfff,
        "dimgray" => 0x696969,
        "dimgrey" => 0x696969,
        "dodgerblue" => 0x1e90ff,
        "firebrick" => 0xb22222,
        "floralwhite" => 0xfffaf0,
        "forestgreen" => 0x228b22,
        "fuchsia" => 0xff00ff,
        "gainsboro" => 0xdcdcdc,
        "ghostwhite" => 0xf8f8ff,
        "gold" => 0xffd700,
        "goldenrod" => 0xdaa520,
        "gray" => 0x808080,
        "green" => 0x008000,
        "greenyellow" => 0xadff2f,
        "grey" => 0x808080,
        "honeydew" => 0xf0fff0,
        "hotpink" => 0xff69b4,
        "indianred" => 0xcd5c5c,
        "indigo" => 0x4b0082,
        "ivory" => 0xfffff0,
        "khaki" => 0xf0e68c,
        "lavender" => 0xe6e6fa,
        "lavenderblush" => 0xfff0f5,
        "lawngreen" => 0x7cfc00,
        "lemonchiffon" => 0xfffacd,
        "lightblue" => 0xadd8e6,
        "lightcoral" => 0xf08080,
        "lightcyan" => 0xe0ffff,
        "lightgoldenrodyellow" => 0xfafad2,
        "lightgray" => 0xd3d3d3,
        "lightgreen" => 0x90ee90,
        "lightgrey" => 0xd3d3d3,
        "lightpink" => 0xffb6c1,
        "lightsalmon" => 0xffa07a,
        "lightseagreen" => 0x20b2aa,
        "lightskyblue" => 0x87cefa,
        "lightslategray" => 0x778899,
        "lightslategrey" => 0x778899,
        "lightsteelblue" => 0xb0c4de,
        "lightyellow" => 0xffffe0,
        "lime" => 0x00ff00,
        "limegreen" => 0x32cd32,
        "linen" => 0xfaf0e6,
        "magenta" => 0xff00ff,
        "maroon" => 0x800000,
        "mediumaquamarine" => 0x66cdaa,
        "mediumblue" => 0x0000cd,
        "mediumorchid" => 0xba55d3,
        "mediumpurple" => 0x9370db,
        "mediumseagreen" => 0x3cb371,
        "mediumslateblue" => 0x7b68ee,
        "mediumspringgreen" => 0x00fa9a,
        "mediumturquoise" => 0x48d1cc,
        "mediumvioletred" => 0xc71585,
        "midnightblue" => 0x191970,
        "mintcream" => 0xf5fffa,
        "mistyrose" => 0xffe4e1,
        "moccasin" => 0xffe4b5,
        "navajowhite" => 0xffdead,
        "navy" => 0x000080,
        "oldlace" => 0xfdf5e6,
        "olive" => 0x808000,
        "olivedrab" => 0x6b8e23,
        "orange" => 0xffa500,
        "orangered" => 0xff4500,
        "orchid" => 0xda70d6,
        "palegoldenrod" => 0xeee8aa,
        "palegreen" => 0x98fb98,
        "paleturquoise" => 0xafeeee,
        "palevioletred" => 0xdb7093,
        "papayawhip" => 0xffefd5,
        "peachpuff" => 0xffdab9,
        "peru" => 0xcd853f,
        "pink" => 0xffc0cb,
        "plum" => 0xdda0dd,
        "powderblue" => 0xb0e0e6,
        "purple" => 0x800080,
        "rebeccapurple" => 0x663399,
        "red" => 0xff0000,
        "rosybrown" => 0xbc8f8f,
        "royalblue" => 0x4169e1,
        "saddlebrown" => 0x8b4513,
        "salmon" => 0xfa8072,
        "sandybrown" => 0xf4a460,
        "seagreen" => 0x2e8b57,
        "seashell" => 0xfff5ee,
        "sienna" => 0xa0522d,
        "silver" => 0xc0c0c0,
        "skyblue" => 0x87ceeb,
        "slateblue" => 0x6a5acd,
        "slategray" => 0x708090,
        "slategrey" => 0x708090,
        "snow" => 0xfffafa,
        "springgreen" => 0x00ff7f,
        "steelblue" => 0x4682b4,
        "tan" => 0xd2b48c,
        "teal" => 0x008080,
        "thistle" => 0xd8bfd8,
        "tomato" => 0xff6347,
        "turquoise" => 0x40e0d0,
        "violet" => 0xee82ee,
        "wheat" => 0xf5deb3,
        "white" => 0xffffff,
        "whitesmoke" => 0xf5f5f5,
        "yellow" => 0xffff00,
        "yellowgreen" => 0x9acd32,
        _ => return None,
    }))
}

// HTML named character references, grouped by expansion (Python html.entities.html5).
// A reference can expand to two Unicode scalars. Keep search case-sensitive.
fn named_reference(name: &str) -> Option<&'static str> {
    Some(match name {
        "AElig" => "\u{c6}",
        "AMP" | "amp" => "\u{26}",
        "Aacute" => "\u{c1}",
        "Abreve" => "\u{102}",
        "Acirc" => "\u{c2}",
        "Acy" => "\u{410}",
        "Afr" => "\u{1d504}",
        "Agrave" => "\u{c0}",
        "Alpha" => "\u{391}",
        "Amacr" => "\u{100}",
        "And" => "\u{2a53}",
        "Aogon" => "\u{104}",
        "Aopf" => "\u{1d538}",
        "ApplyFunction" | "af" => "\u{2061}",
        "Aring" | "angst" => "\u{c5}",
        "Ascr" => "\u{1d49c}",
        "Assign" | "colone" | "coloneq" => "\u{2254}",
        "Atilde" => "\u{c3}",
        "Auml" => "\u{c4}",
        "Backslash" | "setminus" | "setmn" | "smallsetminus" | "ssetmn" => "\u{2216}",
        "Barv" => "\u{2ae7}",
        "Barwed" | "doublebarwedge" => "\u{2306}",
        "Bcy" => "\u{411}",
        "Because" | "becaus" | "because" => "\u{2235}",
        "Bernoullis" | "Bscr" | "bernou" => "\u{212c}",
        "Beta" => "\u{392}",
        "Bfr" => "\u{1d505}",
        "Bopf" => "\u{1d539}",
        "Breve" | "breve" => "\u{2d8}",
        "Bumpeq" | "HumpDownHump" | "bump" => "\u{224e}",
        "CHcy" => "\u{427}",
        "COPY" | "copy" => "\u{a9}",
        "Cacute" => "\u{106}",
        "Cap" => "\u{22d2}",
        "CapitalDifferentialD" | "DD" => "\u{2145}",
        "Cayleys" | "Cfr" => "\u{212d}",
        "Ccaron" => "\u{10c}",
        "Ccedil" => "\u{c7}",
        "Ccirc" => "\u{108}",
        "Cconint" => "\u{2230}",
        "Cdot" => "\u{10a}",
        "Cedilla" | "cedil" => "\u{b8}",
        "CenterDot" | "centerdot" | "middot" => "\u{b7}",
        "Chi" => "\u{3a7}",
        "CircleDot" | "odot" => "\u{2299}",
        "CircleMinus" | "ominus" => "\u{2296}",
        "CirclePlus" | "oplus" => "\u{2295}",
        "CircleTimes" | "otimes" => "\u{2297}",
        "ClockwiseContourIntegral" | "cwconint" => "\u{2232}",
        "CloseCurlyDoubleQuote" | "rdquo" | "rdquor" => "\u{201d}",
        "CloseCurlyQuote" | "rsquo" | "rsquor" => "\u{2019}",
        "Colon" | "Proportion" => "\u{2237}",
        "Colone" => "\u{2a74}",
        "Congruent" | "equiv" => "\u{2261}",
        "Conint" | "DoubleContourIntegral" => "\u{222f}",
        "ContourIntegral" | "conint" | "oint" => "\u{222e}",
        "Copf" | "complexes" => "\u{2102}",
        "Coproduct" | "coprod" => "\u{2210}",
        "CounterClockwiseContourIntegral" | "awconint" => "\u{2233}",
        "Cross" => "\u{2a2f}",
        "Cscr" => "\u{1d49e}",
        "Cup" => "\u{22d3}",
        "CupCap" | "asympeq" => "\u{224d}",
        "DDotrahd" => "\u{2911}",
        "DJcy" => "\u{402}",
        "DScy" => "\u{405}",
        "DZcy" => "\u{40f}",
        "Dagger" | "ddagger" => "\u{2021}",
        "Darr" => "\u{21a1}",
        "Dashv" | "DoubleLeftTee" => "\u{2ae4}",
        "Dcaron" => "\u{10e}",
        "Dcy" => "\u{414}",
        "Del" | "nabla" => "\u{2207}",
        "Delta" => "\u{394}",
        "Dfr" => "\u{1d507}",
        "DiacriticalAcute" | "acute" => "\u{b4}",
        "DiacriticalDot" | "dot" => "\u{2d9}",
        "DiacriticalDoubleAcute" | "dblac" => "\u{2dd}",
        "DiacriticalGrave" | "grave" => "\u{60}",
        "DiacriticalTilde" | "tilde" => "\u{2dc}",
        "Diamond" | "diam" | "diamond" => "\u{22c4}",
        "DifferentialD" | "dd" => "\u{2146}",
        "Dopf" => "\u{1d53b}",
        "Dot" | "DoubleDot" | "die" | "uml" => "\u{a8}",
        "DotDot" => "\u{20dc}",
        "DotEqual" | "doteq" | "esdot" => "\u{2250}",
        "DoubleDownArrow" | "Downarrow" | "dArr" => "\u{21d3}",
        "DoubleLeftArrow" | "Leftarrow" | "lArr" => "\u{21d0}",
        "DoubleLeftRightArrow" | "Leftrightarrow" | "hArr" | "iff" => "\u{21d4}",
        "DoubleLongLeftArrow" | "Longleftarrow" | "xlArr" => "\u{27f8}",
        "DoubleLongLeftRightArrow" | "Longleftrightarrow" | "xhArr" => "\u{27fa}",
        "DoubleLongRightArrow" | "Longrightarrow" | "xrArr" => "\u{27f9}",
        "DoubleRightArrow" | "Implies" | "Rightarrow" | "rArr" => "\u{21d2}",
        "DoubleRightTee" | "vDash" => "\u{22a8}",
        "DoubleUpArrow" | "Uparrow" | "uArr" => "\u{21d1}",
        "DoubleUpDownArrow" | "Updownarrow" | "vArr" => "\u{21d5}",
        "DoubleVerticalBar" | "par" | "parallel" | "shortparallel" | "spar" => "\u{2225}",
        "DownArrow" | "ShortDownArrow" | "darr" | "downarrow" => "\u{2193}",
        "DownArrowBar" => "\u{2913}",
        "DownArrowUpArrow" | "duarr" => "\u{21f5}",
        "DownBreve" => "\u{311}",
        "DownLeftRightVector" => "\u{2950}",
        "DownLeftTeeVector" => "\u{295e}",
        "DownLeftVector" | "leftharpoondown" | "lhard" => "\u{21bd}",
        "DownLeftVectorBar" => "\u{2956}",
        "DownRightTeeVector" => "\u{295f}",
        "DownRightVector" | "rhard" | "rightharpoondown" => "\u{21c1}",
        "DownRightVectorBar" => "\u{2957}",
        "DownTee" | "top" => "\u{22a4}",
        "DownTeeArrow" | "mapstodown" => "\u{21a7}",
        "Dscr" => "\u{1d49f}",
        "Dstrok" => "\u{110}",
        "ENG" => "\u{14a}",
        "ETH" => "\u{d0}",
        "Eacute" => "\u{c9}",
        "Ecaron" => "\u{11a}",
        "Ecirc" => "\u{ca}",
        "Ecy" => "\u{42d}",
        "Edot" => "\u{116}",
        "Efr" => "\u{1d508}",
        "Egrave" => "\u{c8}",
        "Element" | "in" | "isin" | "isinv" => "\u{2208}",
        "Emacr" => "\u{112}",
        "EmptySmallSquare" => "\u{25fb}",
        "EmptyVerySmallSquare" => "\u{25ab}",
        "Eogon" => "\u{118}",
        "Eopf" => "\u{1d53c}",
        "Epsilon" => "\u{395}",
        "Equal" => "\u{2a75}",
        "EqualTilde" | "eqsim" | "esim" => "\u{2242}",
        "Equilibrium" | "rightleftharpoons" | "rlhar" => "\u{21cc}",
        "Escr" | "expectation" => "\u{2130}",
        "Esim" => "\u{2a73}",
        "Eta" => "\u{397}",
        "Euml" => "\u{cb}",
        "Exists" | "exist" => "\u{2203}",
        "ExponentialE" | "ee" | "exponentiale" => "\u{2147}",
        "Fcy" => "\u{424}",
        "Ffr" => "\u{1d509}",
        "FilledSmallSquare" => "\u{25fc}",
        "FilledVerySmallSquare" | "blacksquare" | "squarf" | "squf" => "\u{25aa}",
        "Fopf" => "\u{1d53d}",
        "ForAll" | "forall" => "\u{2200}",
        "Fouriertrf" | "Fscr" => "\u{2131}",
        "GJcy" => "\u{403}",
        "GT" | "gt" => "\u{3e}",
        "Gamma" => "\u{393}",
        "Gammad" => "\u{3dc}",
        "Gbreve" => "\u{11e}",
        "Gcedil" => "\u{122}",
        "Gcirc" => "\u{11c}",
        "Gcy" => "\u{413}",
        "Gdot" => "\u{120}",
        "Gfr" => "\u{1d50a}",
        "Gg" | "ggg" => "\u{22d9}",
        "Gopf" => "\u{1d53e}",
        "GreaterEqual" | "ge" | "geq" => "\u{2265}",
        "GreaterEqualLess" | "gel" | "gtreqless" => "\u{22db}",
        "GreaterFullEqual" | "gE" | "geqq" => "\u{2267}",
        "GreaterGreater" => "\u{2aa2}",
        "GreaterLess" | "gl" | "gtrless" => "\u{2277}",
        "GreaterSlantEqual" | "geqslant" | "ges" => "\u{2a7e}",
        "GreaterTilde" | "gsim" | "gtrsim" => "\u{2273}",
        "Gscr" => "\u{1d4a2}",
        "Gt" | "NestedGreaterGreater" | "gg" => "\u{226b}",
        "HARDcy" => "\u{42a}",
        "Hacek" | "caron" => "\u{2c7}",
        "Hat" => "\u{5e}",
        "Hcirc" => "\u{124}",
        "Hfr" | "Poincareplane" => "\u{210c}",
        "HilbertSpace" | "Hscr" | "hamilt" => "\u{210b}",
        "Hopf" | "quaternions" => "\u{210d}",
        "HorizontalLine" | "boxh" => "\u{2500}",
        "Hstrok" => "\u{126}",
        "HumpEqual" | "bumpe" | "bumpeq" => "\u{224f}",
        "IEcy" => "\u{415}",
        "IJlig" => "\u{132}",
        "IOcy" => "\u{401}",
        "Iacute" => "\u{cd}",
        "Icirc" => "\u{ce}",
        "Icy" => "\u{418}",
        "Idot" => "\u{130}",
        "Ifr" | "Im" | "image" | "imagpart" => "\u{2111}",
        "Igrave" => "\u{cc}",
        "Imacr" => "\u{12a}",
        "ImaginaryI" | "ii" => "\u{2148}",
        "Int" => "\u{222c}",
        "Integral" | "int" => "\u{222b}",
        "Intersection" | "bigcap" | "xcap" => "\u{22c2}",
        "InvisibleComma" | "ic" => "\u{2063}",
        "InvisibleTimes" | "it" => "\u{2062}",
        "Iogon" => "\u{12e}",
        "Iopf" => "\u{1d540}",
        "Iota" => "\u{399}",
        "Iscr" | "imagline" => "\u{2110}",
        "Itilde" => "\u{128}",
        "Iukcy" => "\u{406}",
        "Iuml" => "\u{cf}",
        "Jcirc" => "\u{134}",
        "Jcy" => "\u{419}",
        "Jfr" => "\u{1d50d}",
        "Jopf" => "\u{1d541}",
        "Jscr" => "\u{1d4a5}",
        "Jsercy" => "\u{408}",
        "Jukcy" => "\u{404}",
        "KHcy" => "\u{425}",
        "KJcy" => "\u{40c}",
        "Kappa" => "\u{39a}",
        "Kcedil" => "\u{136}",
        "Kcy" => "\u{41a}",
        "Kfr" => "\u{1d50e}",
        "Kopf" => "\u{1d542}",
        "Kscr" => "\u{1d4a6}",
        "LJcy" => "\u{409}",
        "LT" | "lt" => "\u{3c}",
        "Lacute" => "\u{139}",
        "Lambda" => "\u{39b}",
        "Lang" => "\u{27ea}",
        "Laplacetrf" | "Lscr" | "lagran" => "\u{2112}",
        "Larr" | "twoheadleftarrow" => "\u{219e}",
        "Lcaron" => "\u{13d}",
        "Lcedil" => "\u{13b}",
        "Lcy" => "\u{41b}",
        "LeftAngleBracket" | "lang" | "langle" => "\u{27e8}",
        "LeftArrow" | "ShortLeftArrow" | "larr" | "leftarrow" | "slarr" => "\u{2190}",
        "LeftArrowBar" | "larrb" => "\u{21e4}",
        "LeftArrowRightArrow" | "leftrightarrows" | "lrarr" => "\u{21c6}",
        "LeftCeiling" | "lceil" => "\u{2308}",
        "LeftDoubleBracket" | "lobrk" => "\u{27e6}",
        "LeftDownTeeVector" => "\u{2961}",
        "LeftDownVector" | "dharl" | "downharpoonleft" => "\u{21c3}",
        "LeftDownVectorBar" => "\u{2959}",
        "LeftFloor" | "lfloor" => "\u{230a}",
        "LeftRightArrow" | "harr" | "leftrightarrow" => "\u{2194}",
        "LeftRightVector" => "\u{294e}",
        "LeftTee" | "dashv" => "\u{22a3}",
        "LeftTeeArrow" | "mapstoleft" => "\u{21a4}",
        "LeftTeeVector" => "\u{295a}",
        "LeftTriangle" | "vartriangleleft" | "vltri" => "\u{22b2}",
        "LeftTriangleBar" => "\u{29cf}",
        "LeftTriangleEqual" | "ltrie" | "trianglelefteq" => "\u{22b4}",
        "LeftUpDownVector" => "\u{2951}",
        "LeftUpTeeVector" => "\u{2960}",
        "LeftUpVector" | "uharl" | "upharpoonleft" => "\u{21bf}",
        "LeftUpVectorBar" => "\u{2958}",
        "LeftVector" | "leftharpoonup" | "lharu" => "\u{21bc}",
        "LeftVectorBar" => "\u{2952}",
        "LessEqualGreater" | "leg" | "lesseqgtr" => "\u{22da}",
        "LessFullEqual" | "lE" | "leqq" => "\u{2266}",
        "LessGreater" | "lessgtr" | "lg" => "\u{2276}",
        "LessLess" => "\u{2aa1}",
        "LessSlantEqual" | "leqslant" | "les" => "\u{2a7d}",
        "LessTilde" | "lesssim" | "lsim" => "\u{2272}",
        "Lfr" => "\u{1d50f}",
        "Ll" => "\u{22d8}",
        "Lleftarrow" | "lAarr" => "\u{21da}",
        "Lmidot" => "\u{13f}",
        "LongLeftArrow" | "longleftarrow" | "xlarr" => "\u{27f5}",
        "LongLeftRightArrow" | "longleftrightarrow" | "xharr" => "\u{27f7}",
        "LongRightArrow" | "longrightarrow" | "xrarr" => "\u{27f6}",
        "Lopf" => "\u{1d543}",
        "LowerLeftArrow" | "swarr" | "swarrow" => "\u{2199}",
        "LowerRightArrow" | "searr" | "searrow" => "\u{2198}",
        "Lsh" | "lsh" => "\u{21b0}",
        "Lstrok" => "\u{141}",
        "Lt" | "NestedLessLess" | "ll" => "\u{226a}",
        "Map" => "\u{2905}",
        "Mcy" => "\u{41c}",
        "MediumSpace" => "\u{205f}",
        "Mellintrf" | "Mscr" | "phmmat" => "\u{2133}",
        "Mfr" => "\u{1d510}",
        "MinusPlus" | "mnplus" | "mp" => "\u{2213}",
        "Mopf" => "\u{1d544}",
        "Mu" => "\u{39c}",
        "NJcy" => "\u{40a}",
        "Nacute" => "\u{143}",
        "Ncaron" => "\u{147}",
        "Ncedil" => "\u{145}",
        "Ncy" => "\u{41d}",
        "NegativeMediumSpace"
        | "NegativeThickSpace"
        | "NegativeThinSpace"
        | "NegativeVeryThinSpace"
        | "ZeroWidthSpace" => "\u{200b}",
        "NewLine" => "\u{a}",
        "Nfr" => "\u{1d511}",
        "NoBreak" => "\u{2060}",
        "NonBreakingSpace" | "nbsp" => "\u{a0}",
        "Nopf" | "naturals" => "\u{2115}",
        "Not" => "\u{2aec}",
        "NotCongruent" | "nequiv" => "\u{2262}",
        "NotCupCap" => "\u{226d}",
        "NotDoubleVerticalBar" | "npar" | "nparallel" | "nshortparallel" | "nspar" => "\u{2226}",
        "NotElement" | "notin" | "notinva" => "\u{2209}",
        "NotEqual" | "ne" => "\u{2260}",
        "NotEqualTilde" | "nesim" => "\u{2242}\u{338}",
        "NotExists" | "nexist" | "nexists" => "\u{2204}",
        "NotGreater" | "ngt" | "ngtr" => "\u{226f}",
        "NotGreaterEqual" | "nge" | "ngeq" => "\u{2271}",
        "NotGreaterFullEqual" | "ngE" | "ngeqq" => "\u{2267}\u{338}",
        "NotGreaterGreater" | "nGtv" => "\u{226b}\u{338}",
        "NotGreaterLess" | "ntgl" => "\u{2279}",
        "NotGreaterSlantEqual" | "ngeqslant" | "nges" => "\u{2a7e}\u{338}",
        "NotGreaterTilde" | "ngsim" => "\u{2275}",
        "NotHumpDownHump" | "nbump" => "\u{224e}\u{338}",
        "NotHumpEqual" | "nbumpe" => "\u{224f}\u{338}",
        "NotLeftTriangle" | "nltri" | "ntriangleleft" => "\u{22ea}",
        "NotLeftTriangleBar" => "\u{29cf}\u{338}",
        "NotLeftTriangleEqual" | "nltrie" | "ntrianglelefteq" => "\u{22ec}",
        "NotLess" | "nless" | "nlt" => "\u{226e}",
        "NotLessEqual" | "nle" | "nleq" => "\u{2270}",
        "NotLessGreater" | "ntlg" => "\u{2278}",
        "NotLessLess" | "nLtv" => "\u{226a}\u{338}",
        "NotLessSlantEqual" | "nleqslant" | "nles" => "\u{2a7d}\u{338}",
        "NotLessTilde" | "nlsim" => "\u{2274}",
        "NotNestedGreaterGreater" => "\u{2aa2}\u{338}",
        "NotNestedLessLess" => "\u{2aa1}\u{338}",
        "NotPrecedes" | "npr" | "nprec" => "\u{2280}",
        "NotPrecedesEqual" | "npre" | "npreceq" => "\u{2aaf}\u{338}",
        "NotPrecedesSlantEqual" | "nprcue" => "\u{22e0}",
        "NotReverseElement" | "notni" | "notniva" => "\u{220c}",
        "NotRightTriangle" | "nrtri" | "ntriangleright" => "\u{22eb}",
        "NotRightTriangleBar" => "\u{29d0}\u{338}",
        "NotRightTriangleEqual" | "nrtrie" | "ntrianglerighteq" => "\u{22ed}",
        "NotSquareSubset" => "\u{228f}\u{338}",
        "NotSquareSubsetEqual" | "nsqsube" => "\u{22e2}",
        "NotSquareSuperset" => "\u{2290}\u{338}",
        "NotSquareSupersetEqual" | "nsqsupe" => "\u{22e3}",
        "NotSubset" | "nsubset" | "vnsub" => "\u{2282}\u{20d2}",
        "NotSubsetEqual" | "nsube" | "nsubseteq" => "\u{2288}",
        "NotSucceeds" | "nsc" | "nsucc" => "\u{2281}",
        "NotSucceedsEqual" | "nsce" | "nsucceq" => "\u{2ab0}\u{338}",
        "NotSucceedsSlantEqual" | "nsccue" => "\u{22e1}",
        "NotSucceedsTilde" => "\u{227f}\u{338}",
        "NotSuperset" | "nsupset" | "vnsup" => "\u{2283}\u{20d2}",
        "NotSupersetEqual" | "nsupe" | "nsupseteq" => "\u{2289}",
        "NotTilde" | "nsim" => "\u{2241}",
        "NotTildeEqual" | "nsime" | "nsimeq" => "\u{2244}",
        "NotTildeFullEqual" | "ncong" => "\u{2247}",
        "NotTildeTilde" | "nap" | "napprox" => "\u{2249}",
        "NotVerticalBar" | "nmid" | "nshortmid" | "nsmid" => "\u{2224}",
        "Nscr" => "\u{1d4a9}",
        "Ntilde" => "\u{d1}",
        "Nu" => "\u{39d}",
        "OElig" => "\u{152}",
        "Oacute" => "\u{d3}",
        "Ocirc" => "\u{d4}",
        "Ocy" => "\u{41e}",
        "Odblac" => "\u{150}",
        "Ofr" => "\u{1d512}",
        "Ograve" => "\u{d2}",
        "Omacr" => "\u{14c}",
        "Omega" | "ohm" => "\u{3a9}",
        "Omicron" => "\u{39f}",
        "Oopf" => "\u{1d546}",
        "OpenCurlyDoubleQuote" | "ldquo" => "\u{201c}",
        "OpenCurlyQuote" | "lsquo" => "\u{2018}",
        "Or" => "\u{2a54}",
        "Oscr" => "\u{1d4aa}",
        "Oslash" => "\u{d8}",
        "Otilde" => "\u{d5}",
        "Otimes" => "\u{2a37}",
        "Ouml" => "\u{d6}",
        "OverBar" | "oline" => "\u{203e}",
        "OverBrace" => "\u{23de}",
        "OverBracket" | "tbrk" => "\u{23b4}",
        "OverParenthesis" => "\u{23dc}",
        "PartialD" | "part" => "\u{2202}",
        "Pcy" => "\u{41f}",
        "Pfr" => "\u{1d513}",
        "Phi" => "\u{3a6}",
        "Pi" => "\u{3a0}",
        "PlusMinus" | "plusmn" | "pm" => "\u{b1}",
        "Popf" | "primes" => "\u{2119}",
        "Pr" => "\u{2abb}",
        "Precedes" | "pr" | "prec" => "\u{227a}",
        "PrecedesEqual" | "pre" | "preceq" => "\u{2aaf}",
        "PrecedesSlantEqual" | "prcue" | "preccurlyeq" => "\u{227c}",
        "PrecedesTilde" | "precsim" | "prsim" => "\u{227e}",
        "Prime" => "\u{2033}",
        "Product" | "prod" => "\u{220f}",
        "Proportional" | "prop" | "propto" | "varpropto" | "vprop" => "\u{221d}",
        "Pscr" => "\u{1d4ab}",
        "Psi" => "\u{3a8}",
        "QUOT" | "quot" => "\u{22}",
        "Qfr" => "\u{1d514}",
        "Qopf" | "rationals" => "\u{211a}",
        "Qscr" => "\u{1d4ac}",
        "RBarr" | "drbkarow" => "\u{2910}",
        "REG" | "circledR" | "reg" => "\u{ae}",
        "Racute" => "\u{154}",
        "Rang" => "\u{27eb}",
        "Rarr" | "twoheadrightarrow" => "\u{21a0}",
        "Rarrtl" => "\u{2916}",
        "Rcaron" => "\u{158}",
        "Rcedil" => "\u{156}",
        "Rcy" => "\u{420}",
        "Re" | "Rfr" | "real" | "realpart" => "\u{211c}",
        "ReverseElement" | "SuchThat" | "ni" | "niv" => "\u{220b}",
        "ReverseEquilibrium" | "leftrightharpoons" | "lrhar" => "\u{21cb}",
        "ReverseUpEquilibrium" | "duhar" => "\u{296f}",
        "Rho" => "\u{3a1}",
        "RightAngleBracket" | "rang" | "rangle" => "\u{27e9}",
        "RightArrow" | "ShortRightArrow" | "rarr" | "rightarrow" | "srarr" => "\u{2192}",
        "RightArrowBar" | "rarrb" => "\u{21e5}",
        "RightArrowLeftArrow" | "rightleftarrows" | "rlarr" => "\u{21c4}",
        "RightCeiling" | "rceil" => "\u{2309}",
        "RightDoubleBracket" | "robrk" => "\u{27e7}",
        "RightDownTeeVector" => "\u{295d}",
        "RightDownVector" | "dharr" | "downharpoonright" => "\u{21c2}",
        "RightDownVectorBar" => "\u{2955}",
        "RightFloor" | "rfloor" => "\u{230b}",
        "RightTee" | "vdash" => "\u{22a2}",
        "RightTeeArrow" | "map" | "mapsto" => "\u{21a6}",
        "RightTeeVector" => "\u{295b}",
        "RightTriangle" | "vartriangleright" | "vrtri" => "\u{22b3}",
        "RightTriangleBar" => "\u{29d0}",
        "RightTriangleEqual" | "rtrie" | "trianglerighteq" => "\u{22b5}",
        "RightUpDownVector" => "\u{294f}",
        "RightUpTeeVector" => "\u{295c}",
        "RightUpVector" | "uharr" | "upharpoonright" => "\u{21be}",
        "RightUpVectorBar" => "\u{2954}",
        "RightVector" | "rharu" | "rightharpoonup" => "\u{21c0}",
        "RightVectorBar" => "\u{2953}",
        "Ropf" | "reals" => "\u{211d}",
        "RoundImplies" => "\u{2970}",
        "Rrightarrow" | "rAarr" => "\u{21db}",
        "Rscr" | "realine" => "\u{211b}",
        "Rsh" | "rsh" => "\u{21b1}",
        "RuleDelayed" => "\u{29f4}",
        "SHCHcy" => "\u{429}",
        "SHcy" => "\u{428}",
        "SOFTcy" => "\u{42c}",
        "Sacute" => "\u{15a}",
        "Sc" => "\u{2abc}",
        "Scaron" => "\u{160}",
        "Scedil" => "\u{15e}",
        "Scirc" => "\u{15c}",
        "Scy" => "\u{421}",
        "Sfr" => "\u{1d516}",
        "ShortUpArrow" | "UpArrow" | "uarr" | "uparrow" => "\u{2191}",
        "Sigma" => "\u{3a3}",
        "SmallCircle" | "compfn" => "\u{2218}",
        "Sopf" => "\u{1d54a}",
        "Sqrt" | "radic" => "\u{221a}",
        "Square" | "squ" | "square" => "\u{25a1}",
        "SquareIntersection" | "sqcap" => "\u{2293}",
        "SquareSubset" | "sqsub" | "sqsubset" => "\u{228f}",
        "SquareSubsetEqual" | "sqsube" | "sqsubseteq" => "\u{2291}",
        "SquareSuperset" | "sqsup" | "sqsupset" => "\u{2290}",
        "SquareSupersetEqual" | "sqsupe" | "sqsupseteq" => "\u{2292}",
        "SquareUnion" | "sqcup" => "\u{2294}",
        "Sscr" => "\u{1d4ae}",
        "Star" | "sstarf" => "\u{22c6}",
        "Sub" | "Subset" => "\u{22d0}",
        "SubsetEqual" | "sube" | "subseteq" => "\u{2286}",
        "Succeeds" | "sc" | "succ" => "\u{227b}",
        "SucceedsEqual" | "sce" | "succeq" => "\u{2ab0}",
        "SucceedsSlantEqual" | "sccue" | "succcurlyeq" => "\u{227d}",
        "SucceedsTilde" | "scsim" | "succsim" => "\u{227f}",
        "Sum" | "sum" => "\u{2211}",
        "Sup" | "Supset" => "\u{22d1}",
        "Superset" | "sup" | "supset" => "\u{2283}",
        "SupersetEqual" | "supe" | "supseteq" => "\u{2287}",
        "THORN" => "\u{de}",
        "TRADE" | "trade" => "\u{2122}",
        "TSHcy" => "\u{40b}",
        "TScy" => "\u{426}",
        "Tab" => "\u{9}",
        "Tau" => "\u{3a4}",
        "Tcaron" => "\u{164}",
        "Tcedil" => "\u{162}",
        "Tcy" => "\u{422}",
        "Tfr" => "\u{1d517}",
        "Therefore" | "there4" | "therefore" => "\u{2234}",
        "Theta" => "\u{398}",
        "ThickSpace" => "\u{205f}\u{200a}",
        "ThinSpace" | "thinsp" => "\u{2009}",
        "Tilde" | "sim" | "thicksim" | "thksim" => "\u{223c}",
        "TildeEqual" | "sime" | "simeq" => "\u{2243}",
        "TildeFullEqual" | "cong" => "\u{2245}",
        "TildeTilde" | "ap" | "approx" | "asymp" | "thickapprox" | "thkap" => "\u{2248}",
        "Topf" => "\u{1d54b}",
        "TripleDot" | "tdot" => "\u{20db}",
        "Tscr" => "\u{1d4af}",
        "Tstrok" => "\u{166}",
        "Uacute" => "\u{da}",
        "Uarr" => "\u{219f}",
        "Uarrocir" => "\u{2949}",
        "Ubrcy" => "\u{40e}",
        "Ubreve" => "\u{16c}",
        "Ucirc" => "\u{db}",
        "Ucy" => "\u{423}",
        "Udblac" => "\u{170}",
        "Ufr" => "\u{1d518}",
        "Ugrave" => "\u{d9}",
        "Umacr" => "\u{16a}",
        "UnderBar" | "lowbar" => "\u{5f}",
        "UnderBrace" => "\u{23df}",
        "UnderBracket" | "bbrk" => "\u{23b5}",
        "UnderParenthesis" => "\u{23dd}",
        "Union" | "bigcup" | "xcup" => "\u{22c3}",
        "UnionPlus" | "uplus" => "\u{228e}",
        "Uogon" => "\u{172}",
        "Uopf" => "\u{1d54c}",
        "UpArrowBar" => "\u{2912}",
        "UpArrowDownArrow" | "udarr" => "\u{21c5}",
        "UpDownArrow" | "updownarrow" | "varr" => "\u{2195}",
        "UpEquilibrium" | "udhar" => "\u{296e}",
        "UpTee" | "bot" | "bottom" | "perp" => "\u{22a5}",
        "UpTeeArrow" | "mapstoup" => "\u{21a5}",
        "UpperLeftArrow" | "nwarr" | "nwarrow" => "\u{2196}",
        "UpperRightArrow" | "nearr" | "nearrow" => "\u{2197}",
        "Upsi" | "upsih" => "\u{3d2}",
        "Upsilon" => "\u{3a5}",
        "Uring" => "\u{16e}",
        "Uscr" => "\u{1d4b0}",
        "Utilde" => "\u{168}",
        "Uuml" => "\u{dc}",
        "VDash" => "\u{22ab}",
        "Vbar" => "\u{2aeb}",
        "Vcy" => "\u{412}",
        "Vdash" => "\u{22a9}",
        "Vdashl" => "\u{2ae6}",
        "Vee" | "bigvee" | "xvee" => "\u{22c1}",
        "Verbar" | "Vert" => "\u{2016}",
        "VerticalBar" | "mid" | "shortmid" | "smid" => "\u{2223}",
        "VerticalLine" | "verbar" | "vert" => "\u{7c}",
        "VerticalSeparator" => "\u{2758}",
        "VerticalTilde" | "wr" | "wreath" => "\u{2240}",
        "VeryThinSpace" | "hairsp" => "\u{200a}",
        "Vfr" => "\u{1d519}",
        "Vopf" => "\u{1d54d}",
        "Vscr" => "\u{1d4b1}",
        "Vvdash" => "\u{22aa}",
        "Wcirc" => "\u{174}",
        "Wedge" | "bigwedge" | "xwedge" => "\u{22c0}",
        "Wfr" => "\u{1d51a}",
        "Wopf" => "\u{1d54e}",
        "Wscr" => "\u{1d4b2}",
        "Xfr" => "\u{1d51b}",
        "Xi" => "\u{39e}",
        "Xopf" => "\u{1d54f}",
        "Xscr" => "\u{1d4b3}",
        "YAcy" => "\u{42f}",
        "YIcy" => "\u{407}",
        "YUcy" => "\u{42e}",
        "Yacute" => "\u{dd}",
        "Ycirc" => "\u{176}",
        "Ycy" => "\u{42b}",
        "Yfr" => "\u{1d51c}",
        "Yopf" => "\u{1d550}",
        "Yscr" => "\u{1d4b4}",
        "Yuml" => "\u{178}",
        "ZHcy" => "\u{416}",
        "Zacute" => "\u{179}",
        "Zcaron" => "\u{17d}",
        "Zcy" => "\u{417}",
        "Zdot" => "\u{17b}",
        "Zeta" => "\u{396}",
        "Zfr" | "zeetrf" => "\u{2128}",
        "Zopf" | "integers" => "\u{2124}",
        "Zscr" => "\u{1d4b5}",
        "aacute" => "\u{e1}",
        "abreve" => "\u{103}",
        "ac" | "mstpos" => "\u{223e}",
        "acE" => "\u{223e}\u{333}",
        "acd" => "\u{223f}",
        "acirc" => "\u{e2}",
        "acy" => "\u{430}",
        "aelig" => "\u{e6}",
        "afr" => "\u{1d51e}",
        "agrave" => "\u{e0}",
        "alefsym" | "aleph" => "\u{2135}",
        "alpha" => "\u{3b1}",
        "amacr" => "\u{101}",
        "amalg" => "\u{2a3f}",
        "and" | "wedge" => "\u{2227}",
        "andand" => "\u{2a55}",
        "andd" => "\u{2a5c}",
        "andslope" => "\u{2a58}",
        "andv" => "\u{2a5a}",
        "ang" | "angle" => "\u{2220}",
        "ange" => "\u{29a4}",
        "angmsd" | "measuredangle" => "\u{2221}",
        "angmsdaa" => "\u{29a8}",
        "angmsdab" => "\u{29a9}",
        "angmsdac" => "\u{29aa}",
        "angmsdad" => "\u{29ab}",
        "angmsdae" => "\u{29ac}",
        "angmsdaf" => "\u{29ad}",
        "angmsdag" => "\u{29ae}",
        "angmsdah" => "\u{29af}",
        "angrt" => "\u{221f}",
        "angrtvb" => "\u{22be}",
        "angrtvbd" => "\u{299d}",
        "angsph" => "\u{2222}",
        "angzarr" => "\u{237c}",
        "aogon" => "\u{105}",
        "aopf" => "\u{1d552}",
        "apE" => "\u{2a70}",
        "apacir" => "\u{2a6f}",
        "ape" | "approxeq" => "\u{224a}",
        "apid" => "\u{224b}",
        "apos" => "\u{27}",
        "aring" => "\u{e5}",
        "ascr" => "\u{1d4b6}",
        "ast" | "midast" => "\u{2a}",
        "atilde" => "\u{e3}",
        "auml" => "\u{e4}",
        "awint" => "\u{2a11}",
        "bNot" => "\u{2aed}",
        "backcong" | "bcong" => "\u{224c}",
        "backepsilon" | "bepsi" => "\u{3f6}",
        "backprime" | "bprime" => "\u{2035}",
        "backsim" | "bsim" => "\u{223d}",
        "backsimeq" | "bsime" => "\u{22cd}",
        "barvee" => "\u{22bd}",
        "barwed" | "barwedge" => "\u{2305}",
        "bbrktbrk" => "\u{23b6}",
        "bcy" => "\u{431}",
        "bdquo" | "ldquor" => "\u{201e}",
        "bemptyv" => "\u{29b0}",
        "beta" => "\u{3b2}",
        "beth" => "\u{2136}",
        "between" | "twixt" => "\u{226c}",
        "bfr" => "\u{1d51f}",
        "bigcirc" | "xcirc" => "\u{25ef}",
        "bigodot" | "xodot" => "\u{2a00}",
        "bigoplus" | "xoplus" => "\u{2a01}",
        "bigotimes" | "xotime" => "\u{2a02}",
        "bigsqcup" | "xsqcup" => "\u{2a06}",
        "bigstar" | "starf" => "\u{2605}",
        "bigtriangledown" | "xdtri" => "\u{25bd}",
        "bigtriangleup" | "xutri" => "\u{25b3}",
        "biguplus" | "xuplus" => "\u{2a04}",
        "bkarow" | "rbarr" => "\u{290d}",
        "blacklozenge" | "lozf" => "\u{29eb}",
        "blacktriangle" | "utrif" => "\u{25b4}",
        "blacktriangledown" | "dtrif" => "\u{25be}",
        "blacktriangleleft" | "ltrif" => "\u{25c2}",
        "blacktriangleright" | "rtrif" => "\u{25b8}",
        "blank" => "\u{2423}",
        "blk12" => "\u{2592}",
        "blk14" => "\u{2591}",
        "blk34" => "\u{2593}",
        "block" => "\u{2588}",
        "bne" => "\u{3d}\u{20e5}",
        "bnequiv" => "\u{2261}\u{20e5}",
        "bnot" => "\u{2310}",
        "bopf" => "\u{1d553}",
        "bowtie" => "\u{22c8}",
        "boxDL" => "\u{2557}",
        "boxDR" => "\u{2554}",
        "boxDl" => "\u{2556}",
        "boxDr" => "\u{2553}",
        "boxH" => "\u{2550}",
        "boxHD" => "\u{2566}",
        "boxHU" => "\u{2569}",
        "boxHd" => "\u{2564}",
        "boxHu" => "\u{2567}",
        "boxUL" => "\u{255d}",
        "boxUR" => "\u{255a}",
        "boxUl" => "\u{255c}",
        "boxUr" => "\u{2559}",
        "boxV" => "\u{2551}",
        "boxVH" => "\u{256c}",
        "boxVL" => "\u{2563}",
        "boxVR" => "\u{2560}",
        "boxVh" => "\u{256b}",
        "boxVl" => "\u{2562}",
        "boxVr" => "\u{255f}",
        "boxbox" => "\u{29c9}",
        "boxdL" => "\u{2555}",
        "boxdR" => "\u{2552}",
        "boxdl" => "\u{2510}",
        "boxdr" => "\u{250c}",
        "boxhD" => "\u{2565}",
        "boxhU" => "\u{2568}",
        "boxhd" => "\u{252c}",
        "boxhu" => "\u{2534}",
        "boxminus" | "minusb" => "\u{229f}",
        "boxplus" | "plusb" => "\u{229e}",
        "boxtimes" | "timesb" => "\u{22a0}",
        "boxuL" => "\u{255b}",
        "boxuR" => "\u{2558}",
        "boxul" => "\u{2518}",
        "boxur" => "\u{2514}",
        "boxv" => "\u{2502}",
        "boxvH" => "\u{256a}",
        "boxvL" => "\u{2561}",
        "boxvR" => "\u{255e}",
        "boxvh" => "\u{253c}",
        "boxvl" => "\u{2524}",
        "boxvr" => "\u{251c}",
        "brvbar" => "\u{a6}",
        "bscr" => "\u{1d4b7}",
        "bsemi" => "\u{204f}",
        "bsol" => "\u{5c}",
        "bsolb" => "\u{29c5}",
        "bsolhsub" => "\u{27c8}",
        "bull" | "bullet" => "\u{2022}",
        "bumpE" => "\u{2aae}",
        "cacute" => "\u{107}",
        "cap" => "\u{2229}",
        "capand" => "\u{2a44}",
        "capbrcup" => "\u{2a49}",
        "capcap" => "\u{2a4b}",
        "capcup" => "\u{2a47}",
        "capdot" => "\u{2a40}",
        "caps" => "\u{2229}\u{fe00}",
        "caret" => "\u{2041}",
        "ccaps" => "\u{2a4d}",
        "ccaron" => "\u{10d}",
        "ccedil" => "\u{e7}",
        "ccirc" => "\u{109}",
        "ccups" => "\u{2a4c}",
        "ccupssm" => "\u{2a50}",
        "cdot" => "\u{10b}",
        "cemptyv" => "\u{29b2}",
        "cent" => "\u{a2}",
        "cfr" => "\u{1d520}",
        "chcy" => "\u{447}",
        "check" | "checkmark" => "\u{2713}",
        "chi" => "\u{3c7}",
        "cir" => "\u{25cb}",
        "cirE" => "\u{29c3}",
        "circ" => "\u{2c6}",
        "circeq" | "cire" => "\u{2257}",
        "circlearrowleft" | "olarr" => "\u{21ba}",
        "circlearrowright" | "orarr" => "\u{21bb}",
        "circledS" | "oS" => "\u{24c8}",
        "circledast" | "oast" => "\u{229b}",
        "circledcirc" | "ocir" => "\u{229a}",
        "circleddash" | "odash" => "\u{229d}",
        "cirfnint" => "\u{2a10}",
        "cirmid" => "\u{2aef}",
        "cirscir" => "\u{29c2}",
        "clubs" | "clubsuit" => "\u{2663}",
        "colon" => "\u{3a}",
        "comma" => "\u{2c}",
        "commat" => "\u{40}",
        "comp" | "complement" => "\u{2201}",
        "congdot" => "\u{2a6d}",
        "copf" => "\u{1d554}",
        "copysr" => "\u{2117}",
        "crarr" => "\u{21b5}",
        "cross" => "\u{2717}",
        "cscr" => "\u{1d4b8}",
        "csub" => "\u{2acf}",
        "csube" => "\u{2ad1}",
        "csup" => "\u{2ad0}",
        "csupe" => "\u{2ad2}",
        "ctdot" => "\u{22ef}",
        "cudarrl" => "\u{2938}",
        "cudarrr" => "\u{2935}",
        "cuepr" | "curlyeqprec" => "\u{22de}",
        "cuesc" | "curlyeqsucc" => "\u{22df}",
        "cularr" | "curvearrowleft" => "\u{21b6}",
        "cularrp" => "\u{293d}",
        "cup" => "\u{222a}",
        "cupbrcap" => "\u{2a48}",
        "cupcap" => "\u{2a46}",
        "cupcup" => "\u{2a4a}",
        "cupdot" => "\u{228d}",
        "cupor" => "\u{2a45}",
        "cups" => "\u{222a}\u{fe00}",
        "curarr" | "curvearrowright" => "\u{21b7}",
        "curarrm" => "\u{293c}",
        "curlyvee" | "cuvee" => "\u{22ce}",
        "curlywedge" | "cuwed" => "\u{22cf}",
        "curren" => "\u{a4}",
        "cwint" => "\u{2231}",
        "cylcty" => "\u{232d}",
        "dHar" => "\u{2965}",
        "dagger" => "\u{2020}",
        "daleth" => "\u{2138}",
        "dash" | "hyphen" => "\u{2010}",
        "dbkarow" | "rBarr" => "\u{290f}",
        "dcaron" => "\u{10f}",
        "dcy" => "\u{434}",
        "ddarr" | "downdownarrows" => "\u{21ca}",
        "ddotseq" | "eDDot" => "\u{2a77}",
        "deg" => "\u{b0}",
        "delta" => "\u{3b4}",
        "demptyv" => "\u{29b1}",
        "dfisht" => "\u{297f}",
        "dfr" => "\u{1d521}",
        "diamondsuit" | "diams" => "\u{2666}",
        "digamma" | "gammad" => "\u{3dd}",
        "disin" => "\u{22f2}",
        "div" | "divide" => "\u{f7}",
        "divideontimes" | "divonx" => "\u{22c7}",
        "djcy" => "\u{452}",
        "dlcorn" | "llcorner" => "\u{231e}",
        "dlcrop" => "\u{230d}",
        "dollar" => "\u{24}",
        "dopf" => "\u{1d555}",
        "doteqdot" | "eDot" => "\u{2251}",
        "dotminus" | "minusd" => "\u{2238}",
        "dotplus" | "plusdo" => "\u{2214}",
        "dotsquare" | "sdotb" => "\u{22a1}",
        "drcorn" | "lrcorner" => "\u{231f}",
        "drcrop" => "\u{230c}",
        "dscr" => "\u{1d4b9}",
        "dscy" => "\u{455}",
        "dsol" => "\u{29f6}",
        "dstrok" => "\u{111}",
        "dtdot" => "\u{22f1}",
        "dtri" | "triangledown" => "\u{25bf}",
        "dwangle" => "\u{29a6}",
        "dzcy" => "\u{45f}",
        "dzigrarr" => "\u{27ff}",
        "eacute" => "\u{e9}",
        "easter" => "\u{2a6e}",
        "ecaron" => "\u{11b}",
        "ecir" | "eqcirc" => "\u{2256}",
        "ecirc" => "\u{ea}",
        "ecolon" | "eqcolon" => "\u{2255}",
        "ecy" => "\u{44d}",
        "edot" => "\u{117}",
        "efDot" | "fallingdotseq" => "\u{2252}",
        "efr" => "\u{1d522}",
        "eg" => "\u{2a9a}",
        "egrave" => "\u{e8}",
        "egs" | "eqslantgtr" => "\u{2a96}",
        "egsdot" => "\u{2a98}",
        "el" => "\u{2a99}",
        "elinters" => "\u{23e7}",
        "ell" => "\u{2113}",
        "els" | "eqslantless" => "\u{2a95}",
        "elsdot" => "\u{2a97}",
        "emacr" => "\u{113}",
        "empty" | "emptyset" | "emptyv" | "varnothing" => "\u{2205}",
        "emsp" => "\u{2003}",
        "emsp13" => "\u{2004}",
        "emsp14" => "\u{2005}",
        "eng" => "\u{14b}",
        "ensp" => "\u{2002}",
        "eogon" => "\u{119}",
        "eopf" => "\u{1d556}",
        "epar" => "\u{22d5}",
        "eparsl" => "\u{29e3}",
        "eplus" => "\u{2a71}",
        "epsi" | "epsilon" => "\u{3b5}",
        "epsiv" | "straightepsilon" | "varepsilon" => "\u{3f5}",
        "equals" => "\u{3d}",
        "equest" | "questeq" => "\u{225f}",
        "equivDD" => "\u{2a78}",
        "eqvparsl" => "\u{29e5}",
        "erDot" | "risingdotseq" => "\u{2253}",
        "erarr" => "\u{2971}",
        "escr" => "\u{212f}",
        "eta" => "\u{3b7}",
        "eth" => "\u{f0}",
        "euml" => "\u{eb}",
        "euro" => "\u{20ac}",
        "excl" => "\u{21}",
        "fcy" => "\u{444}",
        "female" => "\u{2640}",
        "ffilig" => "\u{fb03}",
        "fflig" => "\u{fb00}",
        "ffllig" => "\u{fb04}",
        "ffr" => "\u{1d523}",
        "filig" => "\u{fb01}",
        "fjlig" => "\u{66}\u{6a}",
        "flat" => "\u{266d}",
        "fllig" => "\u{fb02}",
        "fltns" => "\u{25b1}",
        "fnof" => "\u{192}",
        "fopf" => "\u{1d557}",
        "fork" | "pitchfork" => "\u{22d4}",
        "forkv" => "\u{2ad9}",
        "fpartint" => "\u{2a0d}",
        "frac12" | "half" => "\u{bd}",
        "frac13" => "\u{2153}",
        "frac14" => "\u{bc}",
        "frac15" => "\u{2155}",
        "frac16" => "\u{2159}",
        "frac18" => "\u{215b}",
        "frac23" => "\u{2154}",
        "frac25" => "\u{2156}",
        "frac34" => "\u{be}",
        "frac35" => "\u{2157}",
        "frac38" => "\u{215c}",
        "frac45" => "\u{2158}",
        "frac56" => "\u{215a}",
        "frac58" => "\u{215d}",
        "frac78" => "\u{215e}",
        "frasl" => "\u{2044}",
        "frown" | "sfrown" => "\u{2322}",
        "fscr" => "\u{1d4bb}",
        "gEl" | "gtreqqless" => "\u{2a8c}",
        "gacute" => "\u{1f5}",
        "gamma" => "\u{3b3}",
        "gap" | "gtrapprox" => "\u{2a86}",
        "gbreve" => "\u{11f}",
        "gcirc" => "\u{11d}",
        "gcy" => "\u{433}",
        "gdot" => "\u{121}",
        "gescc" => "\u{2aa9}",
        "gesdot" => "\u{2a80}",
        "gesdoto" => "\u{2a82}",
        "gesdotol" => "\u{2a84}",
        "gesl" => "\u{22db}\u{fe00}",
        "gesles" => "\u{2a94}",
        "gfr" => "\u{1d524}",
        "gimel" => "\u{2137}",
        "gjcy" => "\u{453}",
        "glE" => "\u{2a92}",
        "gla" => "\u{2aa5}",
        "glj" => "\u{2aa4}",
        "gnE" | "gneqq" => "\u{2269}",
        "gnap" | "gnapprox" => "\u{2a8a}",
        "gne" | "gneq" => "\u{2a88}",
        "gnsim" => "\u{22e7}",
        "gopf" => "\u{1d558}",
        "gscr" => "\u{210a}",
        "gsime" => "\u{2a8e}",
        "gsiml" => "\u{2a90}",
        "gtcc" => "\u{2aa7}",
        "gtcir" => "\u{2a7a}",
        "gtdot" | "gtrdot" => "\u{22d7}",
        "gtlPar" => "\u{2995}",
        "gtquest" => "\u{2a7c}",
        "gtrarr" => "\u{2978}",
        "gvertneqq" | "gvnE" => "\u{2269}\u{fe00}",
        "hardcy" => "\u{44a}",
        "harrcir" => "\u{2948}",
        "harrw" | "leftrightsquigarrow" => "\u{21ad}",
        "hbar" | "hslash" | "planck" | "plankv" => "\u{210f}",
        "hcirc" => "\u{125}",
        "hearts" | "heartsuit" => "\u{2665}",
        "hellip" | "mldr" => "\u{2026}",
        "hercon" => "\u{22b9}",
        "hfr" => "\u{1d525}",
        "hksearow" | "searhk" => "\u{2925}",
        "hkswarow" | "swarhk" => "\u{2926}",
        "hoarr" => "\u{21ff}",
        "homtht" => "\u{223b}",
        "hookleftarrow" | "larrhk" => "\u{21a9}",
        "hookrightarrow" | "rarrhk" => "\u{21aa}",
        "hopf" => "\u{1d559}",
        "horbar" => "\u{2015}",
        "hscr" => "\u{1d4bd}",
        "hstrok" => "\u{127}",
        "hybull" => "\u{2043}",
        "iacute" => "\u{ed}",
        "icirc" => "\u{ee}",
        "icy" => "\u{438}",
        "iecy" => "\u{435}",
        "iexcl" => "\u{a1}",
        "ifr" => "\u{1d526}",
        "igrave" => "\u{ec}",
        "iiiint" | "qint" => "\u{2a0c}",
        "iiint" | "tint" => "\u{222d}",
        "iinfin" => "\u{29dc}",
        "iiota" => "\u{2129}",
        "ijlig" => "\u{133}",
        "imacr" => "\u{12b}",
        "imath" | "inodot" => "\u{131}",
        "imof" => "\u{22b7}",
        "imped" => "\u{1b5}",
        "incare" => "\u{2105}",
        "infin" => "\u{221e}",
        "infintie" => "\u{29dd}",
        "intcal" | "intercal" => "\u{22ba}",
        "intlarhk" => "\u{2a17}",
        "intprod" | "iprod" => "\u{2a3c}",
        "iocy" => "\u{451}",
        "iogon" => "\u{12f}",
        "iopf" => "\u{1d55a}",
        "iota" => "\u{3b9}",
        "iquest" => "\u{bf}",
        "iscr" => "\u{1d4be}",
        "isinE" => "\u{22f9}",
        "isindot" => "\u{22f5}",
        "isins" => "\u{22f4}",
        "isinsv" => "\u{22f3}",
        "itilde" => "\u{129}",
        "iukcy" => "\u{456}",
        "iuml" => "\u{ef}",
        "jcirc" => "\u{135}",
        "jcy" => "\u{439}",
        "jfr" => "\u{1d527}",
        "jmath" => "\u{237}",
        "jopf" => "\u{1d55b}",
        "jscr" => "\u{1d4bf}",
        "jsercy" => "\u{458}",
        "jukcy" => "\u{454}",
        "kappa" => "\u{3ba}",
        "kappav" | "varkappa" => "\u{3f0}",
        "kcedil" => "\u{137}",
        "kcy" => "\u{43a}",
        "kfr" => "\u{1d528}",
        "kgreen" => "\u{138}",
        "khcy" => "\u{445}",
        "kjcy" => "\u{45c}",
        "kopf" => "\u{1d55c}",
        "kscr" => "\u{1d4c0}",
        "lAtail" => "\u{291b}",
        "lBarr" => "\u{290e}",
        "lEg" | "lesseqqgtr" => "\u{2a8b}",
        "lHar" => "\u{2962}",
        "lacute" => "\u{13a}",
        "laemptyv" => "\u{29b4}",
        "lambda" => "\u{3bb}",
        "langd" => "\u{2991}",
        "lap" | "lessapprox" => "\u{2a85}",
        "laquo" => "\u{ab}",
        "larrbfs" => "\u{291f}",
        "larrfs" => "\u{291d}",
        "larrlp" | "looparrowleft" => "\u{21ab}",
        "larrpl" => "\u{2939}",
        "larrsim" => "\u{2973}",
        "larrtl" | "leftarrowtail" => "\u{21a2}",
        "lat" => "\u{2aab}",
        "latail" => "\u{2919}",
        "late" => "\u{2aad}",
        "lates" => "\u{2aad}\u{fe00}",
        "lbarr" => "\u{290c}",
        "lbbrk" => "\u{2772}",
        "lbrace" | "lcub" => "\u{7b}",
        "lbrack" | "lsqb" => "\u{5b}",
        "lbrke" => "\u{298b}",
        "lbrksld" => "\u{298f}",
        "lbrkslu" => "\u{298d}",
        "lcaron" => "\u{13e}",
        "lcedil" => "\u{13c}",
        "lcy" => "\u{43b}",
        "ldca" => "\u{2936}",
        "ldrdhar" => "\u{2967}",
        "ldrushar" => "\u{294b}",
        "ldsh" => "\u{21b2}",
        "le" | "leq" => "\u{2264}",
        "leftleftarrows" | "llarr" => "\u{21c7}",
        "leftthreetimes" | "lthree" => "\u{22cb}",
        "lescc" => "\u{2aa8}",
        "lesdot" => "\u{2a7f}",
        "lesdoto" => "\u{2a81}",
        "lesdotor" => "\u{2a83}",
        "lesg" => "\u{22da}\u{fe00}",
        "lesges" => "\u{2a93}",
        "lessdot" | "ltdot" => "\u{22d6}",
        "lfisht" => "\u{297c}",
        "lfr" => "\u{1d529}",
        "lgE" => "\u{2a91}",
        "lharul" => "\u{296a}",
        "lhblk" => "\u{2584}",
        "ljcy" => "\u{459}",
        "llhard" => "\u{296b}",
        "lltri" => "\u{25fa}",
        "lmidot" => "\u{140}",
        "lmoust" | "lmoustache" => "\u{23b0}",
        "lnE" | "lneqq" => "\u{2268}",
        "lnap" | "lnapprox" => "\u{2a89}",
        "lne" | "lneq" => "\u{2a87}",
        "lnsim" => "\u{22e6}",
        "loang" => "\u{27ec}",
        "loarr" => "\u{21fd}",
        "longmapsto" | "xmap" => "\u{27fc}",
        "looparrowright" | "rarrlp" => "\u{21ac}",
        "lopar" => "\u{2985}",
        "lopf" => "\u{1d55d}",
        "loplus" => "\u{2a2d}",
        "lotimes" => "\u{2a34}",
        "lowast" => "\u{2217}",
        "loz" | "lozenge" => "\u{25ca}",
        "lpar" => "\u{28}",
        "lparlt" => "\u{2993}",
        "lrhard" => "\u{296d}",
        "lrm" => "\u{200e}",
        "lrtri" => "\u{22bf}",
        "lsaquo" => "\u{2039}",
        "lscr" => "\u{1d4c1}",
        "lsime" => "\u{2a8d}",
        "lsimg" => "\u{2a8f}",
        "lsquor" | "sbquo" => "\u{201a}",
        "lstrok" => "\u{142}",
        "ltcc" => "\u{2aa6}",
        "ltcir" => "\u{2a79}",
        "ltimes" => "\u{22c9}",
        "ltlarr" => "\u{2976}",
        "ltquest" => "\u{2a7b}",
        "ltrPar" => "\u{2996}",
        "ltri" | "triangleleft" => "\u{25c3}",
        "lurdshar" => "\u{294a}",
        "luruhar" => "\u{2966}",
        "lvertneqq" | "lvnE" => "\u{2268}\u{fe00}",
        "mDDot" => "\u{223a}",
        "macr" | "strns" => "\u{af}",
        "male" => "\u{2642}",
        "malt" | "maltese" => "\u{2720}",
        "marker" => "\u{25ae}",
        "mcomma" => "\u{2a29}",
        "mcy" => "\u{43c}",
        "mdash" => "\u{2014}",
        "mfr" => "\u{1d52a}",
        "mho" => "\u{2127}",
        "micro" => "\u{b5}",
        "midcir" => "\u{2af0}",
        "minus" => "\u{2212}",
        "minusdu" => "\u{2a2a}",
        "mlcp" => "\u{2adb}",
        "models" => "\u{22a7}",
        "mopf" => "\u{1d55e}",
        "mscr" => "\u{1d4c2}",
        "mu" => "\u{3bc}",
        "multimap" | "mumap" => "\u{22b8}",
        "nGg" => "\u{22d9}\u{338}",
        "nGt" => "\u{226b}\u{20d2}",
        "nLeftarrow" | "nlArr" => "\u{21cd}",
        "nLeftrightarrow" | "nhArr" => "\u{21ce}",
        "nLl" => "\u{22d8}\u{338}",
        "nLt" => "\u{226a}\u{20d2}",
        "nRightarrow" | "nrArr" => "\u{21cf}",
        "nVDash" => "\u{22af}",
        "nVdash" => "\u{22ae}",
        "nacute" => "\u{144}",
        "nang" => "\u{2220}\u{20d2}",
        "napE" => "\u{2a70}\u{338}",
        "napid" => "\u{224b}\u{338}",
        "napos" => "\u{149}",
        "natur" | "natural" => "\u{266e}",
        "ncap" => "\u{2a43}",
        "ncaron" => "\u{148}",
        "ncedil" => "\u{146}",
        "ncongdot" => "\u{2a6d}\u{338}",
        "ncup" => "\u{2a42}",
        "ncy" => "\u{43d}",
        "ndash" => "\u{2013}",
        "neArr" => "\u{21d7}",
        "nearhk" => "\u{2924}",
        "nedot" => "\u{2250}\u{338}",
        "nesear" | "toea" => "\u{2928}",
        "nfr" => "\u{1d52b}",
        "nharr" | "nleftrightarrow" => "\u{21ae}",
        "nhpar" => "\u{2af2}",
        "nis" => "\u{22fc}",
        "nisd" => "\u{22fa}",
        "njcy" => "\u{45a}",
        "nlE" | "nleqq" => "\u{2266}\u{338}",
        "nlarr" | "nleftarrow" => "\u{219a}",
        "nldr" => "\u{2025}",
        "nopf" => "\u{1d55f}",
        "not" => "\u{ac}",
        "notinE" => "\u{22f9}\u{338}",
        "notindot" => "\u{22f5}\u{338}",
        "notinvb" => "\u{22f7}",
        "notinvc" => "\u{22f6}",
        "notnivb" => "\u{22fe}",
        "notnivc" => "\u{22fd}",
        "nparsl" => "\u{2afd}\u{20e5}",
        "npart" => "\u{2202}\u{338}",
        "npolint" => "\u{2a14}",
        "nrarr" | "nrightarrow" => "\u{219b}",
        "nrarrc" => "\u{2933}\u{338}",
        "nrarrw" => "\u{219d}\u{338}",
        "nscr" => "\u{1d4c3}",
        "nsub" => "\u{2284}",
        "nsubE" | "nsubseteqq" => "\u{2ac5}\u{338}",
        "nsup" => "\u{2285}",
        "nsupE" | "nsupseteqq" => "\u{2ac6}\u{338}",
        "ntilde" => "\u{f1}",
        "nu" => "\u{3bd}",
        "num" => "\u{23}",
        "numero" => "\u{2116}",
        "numsp" => "\u{2007}",
        "nvDash" => "\u{22ad}",
        "nvHarr" => "\u{2904}",
        "nvap" => "\u{224d}\u{20d2}",
        "nvdash" => "\u{22ac}",
        "nvge" => "\u{2265}\u{20d2}",
        "nvgt" => "\u{3e}\u{20d2}",
        "nvinfin" => "\u{29de}",
        "nvlArr" => "\u{2902}",
        "nvle" => "\u{2264}\u{20d2}",
        "nvlt" => "\u{3c}\u{20d2}",
        "nvltrie" => "\u{22b4}\u{20d2}",
        "nvrArr" => "\u{2903}",
        "nvrtrie" => "\u{22b5}\u{20d2}",
        "nvsim" => "\u{223c}\u{20d2}",
        "nwArr" => "\u{21d6}",
        "nwarhk" => "\u{2923}",
        "nwnear" => "\u{2927}",
        "oacute" => "\u{f3}",
        "ocirc" => "\u{f4}",
        "ocy" => "\u{43e}",
        "odblac" => "\u{151}",
        "odiv" => "\u{2a38}",
        "odsold" => "\u{29bc}",
        "oelig" => "\u{153}",
        "ofcir" => "\u{29bf}",
        "ofr" => "\u{1d52c}",
        "ogon" => "\u{2db}",
        "ograve" => "\u{f2}",
        "ogt" => "\u{29c1}",
        "ohbar" => "\u{29b5}",
        "olcir" => "\u{29be}",
        "olcross" => "\u{29bb}",
        "olt" => "\u{29c0}",
        "omacr" => "\u{14d}",
        "omega" => "\u{3c9}",
        "omicron" => "\u{3bf}",
        "omid" => "\u{29b6}",
        "oopf" => "\u{1d560}",
        "opar" => "\u{29b7}",
        "operp" => "\u{29b9}",
        "or" | "vee" => "\u{2228}",
        "ord" => "\u{2a5d}",
        "order" | "orderof" | "oscr" => "\u{2134}",
        "ordf" => "\u{aa}",
        "ordm" => "\u{ba}",
        "origof" => "\u{22b6}",
        "oror" => "\u{2a56}",
        "orslope" => "\u{2a57}",
        "orv" => "\u{2a5b}",
        "oslash" => "\u{f8}",
        "osol" => "\u{2298}",
        "otilde" => "\u{f5}",
        "otimesas" => "\u{2a36}",
        "ouml" => "\u{f6}",
        "ovbar" => "\u{233d}",
        "para" => "\u{b6}",
        "parsim" => "\u{2af3}",
        "parsl" => "\u{2afd}",
        "pcy" => "\u{43f}",
        "percnt" => "\u{25}",
        "period" => "\u{2e}",
        "permil" => "\u{2030}",
        "pertenk" => "\u{2031}",
        "pfr" => "\u{1d52d}",
        "phi" => "\u{3c6}",
        "phiv" | "straightphi" | "varphi" => "\u{3d5}",
        "phone" => "\u{260e}",
        "pi" => "\u{3c0}",
        "piv" | "varpi" => "\u{3d6}",
        "planckh" => "\u{210e}",
        "plus" => "\u{2b}",
        "plusacir" => "\u{2a23}",
        "pluscir" => "\u{2a22}",
        "plusdu" => "\u{2a25}",
        "pluse" => "\u{2a72}",
        "plussim" => "\u{2a26}",
        "plustwo" => "\u{2a27}",
        "pointint" => "\u{2a15}",
        "popf" => "\u{1d561}",
        "pound" => "\u{a3}",
        "prE" => "\u{2ab3}",
        "prap" | "precapprox" => "\u{2ab7}",
        "precnapprox" | "prnap" => "\u{2ab9}",
        "precneqq" | "prnE" => "\u{2ab5}",
        "precnsim" | "prnsim" => "\u{22e8}",
        "prime" => "\u{2032}",
        "profalar" => "\u{232e}",
        "profline" => "\u{2312}",
        "profsurf" => "\u{2313}",
        "prurel" => "\u{22b0}",
        "pscr" => "\u{1d4c5}",
        "psi" => "\u{3c8}",
        "puncsp" => "\u{2008}",
        "qfr" => "\u{1d52e}",
        "qopf" => "\u{1d562}",
        "qprime" => "\u{2057}",
        "qscr" => "\u{1d4c6}",
        "quatint" => "\u{2a16}",
        "quest" => "\u{3f}",
        "rAtail" => "\u{291c}",
        "rHar" => "\u{2964}",
        "race" => "\u{223d}\u{331}",
        "racute" => "\u{155}",
        "raemptyv" => "\u{29b3}",
        "rangd" => "\u{2992}",
        "range" => "\u{29a5}",
        "raquo" => "\u{bb}",
        "rarrap" => "\u{2975}",
        "rarrbfs" => "\u{2920}",
        "rarrc" => "\u{2933}",
        "rarrfs" => "\u{291e}",
        "rarrpl" => "\u{2945}",
        "rarrsim" => "\u{2974}",
        "rarrtl" | "rightarrowtail" => "\u{21a3}",
        "rarrw" | "rightsquigarrow" => "\u{219d}",
        "ratail" => "\u{291a}",
        "ratio" => "\u{2236}",
        "rbbrk" => "\u{2773}",
        "rbrace" | "rcub" => "\u{7d}",
        "rbrack" | "rsqb" => "\u{5d}",
        "rbrke" => "\u{298c}",
        "rbrksld" => "\u{298e}",
        "rbrkslu" => "\u{2990}",
        "rcaron" => "\u{159}",
        "rcedil" => "\u{157}",
        "rcy" => "\u{440}",
        "rdca" => "\u{2937}",
        "rdldhar" => "\u{2969}",
        "rdsh" => "\u{21b3}",
        "rect" => "\u{25ad}",
        "rfisht" => "\u{297d}",
        "rfr" => "\u{1d52f}",
        "rharul" => "\u{296c}",
        "rho" => "\u{3c1}",
        "rhov" | "varrho" => "\u{3f1}",
        "rightrightarrows" | "rrarr" => "\u{21c9}",
        "rightthreetimes" | "rthree" => "\u{22cc}",
        "ring" => "\u{2da}",
        "rlm" => "\u{200f}",
        "rmoust" | "rmoustache" => "\u{23b1}",
        "rnmid" => "\u{2aee}",
        "roang" => "\u{27ed}",
        "roarr" => "\u{21fe}",
        "ropar" => "\u{2986}",
        "ropf" => "\u{1d563}",
        "roplus" => "\u{2a2e}",
        "rotimes" => "\u{2a35}",
        "rpar" => "\u{29}",
        "rpargt" => "\u{2994}",
        "rppolint" => "\u{2a12}",
        "rsaquo" => "\u{203a}",
        "rscr" => "\u{1d4c7}",
        "rtimes" => "\u{22ca}",
        "rtri" | "triangleright" => "\u{25b9}",
        "rtriltri" => "\u{29ce}",
        "ruluhar" => "\u{2968}",
        "rx" => "\u{211e}",
        "sacute" => "\u{15b}",
        "scE" => "\u{2ab4}",
        "scap" | "succapprox" => "\u{2ab8}",
        "scaron" => "\u{161}",
        "scedil" => "\u{15f}",
        "scirc" => "\u{15d}",
        "scnE" | "succneqq" => "\u{2ab6}",
        "scnap" | "succnapprox" => "\u{2aba}",
        "scnsim" | "succnsim" => "\u{22e9}",
        "scpolint" => "\u{2a13}",
        "scy" => "\u{441}",
        "sdot" => "\u{22c5}",
        "sdote" => "\u{2a66}",
        "seArr" => "\u{21d8}",
        "sect" => "\u{a7}",
        "semi" => "\u{3b}",
        "seswar" | "tosa" => "\u{2929}",
        "sext" => "\u{2736}",
        "sfr" => "\u{1d530}",
        "sharp" => "\u{266f}",
        "shchcy" => "\u{449}",
        "shcy" => "\u{448}",
        "shy" => "\u{ad}",
        "sigma" => "\u{3c3}",
        "sigmaf" | "sigmav" | "varsigma" => "\u{3c2}",
        "simdot" => "\u{2a6a}",
        "simg" => "\u{2a9e}",
        "simgE" => "\u{2aa0}",
        "siml" => "\u{2a9d}",
        "simlE" => "\u{2a9f}",
        "simne" => "\u{2246}",
        "simplus" => "\u{2a24}",
        "simrarr" => "\u{2972}",
        "smashp" => "\u{2a33}",
        "smeparsl" => "\u{29e4}",
        "smile" | "ssmile" => "\u{2323}",
        "smt" => "\u{2aaa}",
        "smte" => "\u{2aac}",
        "smtes" => "\u{2aac}\u{fe00}",
        "softcy" => "\u{44c}",
        "sol" => "\u{2f}",
        "solb" => "\u{29c4}",
        "solbar" => "\u{233f}",
        "sopf" => "\u{1d564}",
        "spades" | "spadesuit" => "\u{2660}",
        "sqcaps" => "\u{2293}\u{fe00}",
        "sqcups" => "\u{2294}\u{fe00}",
        "sscr" => "\u{1d4c8}",
        "star" => "\u{2606}",
        "sub" | "subset" => "\u{2282}",
        "subE" | "subseteqq" => "\u{2ac5}",
        "subdot" => "\u{2abd}",
        "subedot" => "\u{2ac3}",
        "submult" => "\u{2ac1}",
        "subnE" | "subsetneqq" => "\u{2acb}",
        "subne" | "subsetneq" => "\u{228a}",
        "subplus" => "\u{2abf}",
        "subrarr" => "\u{2979}",
        "subsim" => "\u{2ac7}",
        "subsub" => "\u{2ad5}",
        "subsup" => "\u{2ad3}",
        "sung" => "\u{266a}",
        "sup1" => "\u{b9}",
        "sup2" => "\u{b2}",
        "sup3" => "\u{b3}",
        "supE" | "supseteqq" => "\u{2ac6}",
        "supdot" => "\u{2abe}",
        "supdsub" => "\u{2ad8}",
        "supedot" => "\u{2ac4}",
        "suphsol" => "\u{27c9}",
        "suphsub" => "\u{2ad7}",
        "suplarr" => "\u{297b}",
        "supmult" => "\u{2ac2}",
        "supnE" | "supsetneqq" => "\u{2acc}",
        "supne" | "supsetneq" => "\u{228b}",
        "supplus" => "\u{2ac0}",
        "supsim" => "\u{2ac8}",
        "supsub" => "\u{2ad4}",
        "supsup" => "\u{2ad6}",
        "swArr" => "\u{21d9}",
        "swnwar" => "\u{292a}",
        "szlig" => "\u{df}",
        "target" => "\u{2316}",
        "tau" => "\u{3c4}",
        "tcaron" => "\u{165}",
        "tcedil" => "\u{163}",
        "tcy" => "\u{442}",
        "telrec" => "\u{2315}",
        "tfr" => "\u{1d531}",
        "theta" => "\u{3b8}",
        "thetasym" | "thetav" | "vartheta" => "\u{3d1}",
        "thorn" => "\u{fe}",
        "times" => "\u{d7}",
        "timesbar" => "\u{2a31}",
        "timesd" => "\u{2a30}",
        "topbot" => "\u{2336}",
        "topcir" => "\u{2af1}",
        "topf" => "\u{1d565}",
        "topfork" => "\u{2ada}",
        "tprime" => "\u{2034}",
        "triangle" | "utri" => "\u{25b5}",
        "triangleq" | "trie" => "\u{225c}",
        "tridot" => "\u{25ec}",
        "triminus" => "\u{2a3a}",
        "triplus" => "\u{2a39}",
        "trisb" => "\u{29cd}",
        "tritime" => "\u{2a3b}",
        "trpezium" => "\u{23e2}",
        "tscr" => "\u{1d4c9}",
        "tscy" => "\u{446}",
        "tshcy" => "\u{45b}",
        "tstrok" => "\u{167}",
        "uHar" => "\u{2963}",
        "uacute" => "\u{fa}",
        "ubrcy" => "\u{45e}",
        "ubreve" => "\u{16d}",
        "ucirc" => "\u{fb}",
        "ucy" => "\u{443}",
        "udblac" => "\u{171}",
        "ufisht" => "\u{297e}",
        "ufr" => "\u{1d532}",
        "ugrave" => "\u{f9}",
        "uhblk" => "\u{2580}",
        "ulcorn" | "ulcorner" => "\u{231c}",
        "ulcrop" => "\u{230f}",
        "ultri" => "\u{25f8}",
        "umacr" => "\u{16b}",
        "uogon" => "\u{173}",
        "uopf" => "\u{1d566}",
        "upsi" | "upsilon" => "\u{3c5}",
        "upuparrows" | "uuarr" => "\u{21c8}",
        "urcorn" | "urcorner" => "\u{231d}",
        "urcrop" => "\u{230e}",
        "uring" => "\u{16f}",
        "urtri" => "\u{25f9}",
        "uscr" => "\u{1d4ca}",
        "utdot" => "\u{22f0}",
        "utilde" => "\u{169}",
        "uuml" => "\u{fc}",
        "uwangle" => "\u{29a7}",
        "vBar" => "\u{2ae8}",
        "vBarv" => "\u{2ae9}",
        "vangrt" => "\u{299c}",
        "varsubsetneq" | "vsubne" => "\u{228a}\u{fe00}",
        "varsubsetneqq" | "vsubnE" => "\u{2acb}\u{fe00}",
        "varsupsetneq" | "vsupne" => "\u{228b}\u{fe00}",
        "varsupsetneqq" | "vsupnE" => "\u{2acc}\u{fe00}",
        "vcy" => "\u{432}",
        "veebar" => "\u{22bb}",
        "veeeq" => "\u{225a}",
        "vellip" => "\u{22ee}",
        "vfr" => "\u{1d533}",
        "vopf" => "\u{1d567}",
        "vscr" => "\u{1d4cb}",
        "vzigzag" => "\u{299a}",
        "wcirc" => "\u{175}",
        "wedbar" => "\u{2a5f}",
        "wedgeq" => "\u{2259}",
        "weierp" | "wp" => "\u{2118}",
        "wfr" => "\u{1d534}",
        "wopf" => "\u{1d568}",
        "wscr" => "\u{1d4cc}",
        "xfr" => "\u{1d535}",
        "xi" => "\u{3be}",
        "xnis" => "\u{22fb}",
        "xopf" => "\u{1d569}",
        "xscr" => "\u{1d4cd}",
        "yacute" => "\u{fd}",
        "yacy" => "\u{44f}",
        "ycirc" => "\u{177}",
        "ycy" => "\u{44b}",
        "yen" => "\u{a5}",
        "yfr" => "\u{1d536}",
        "yicy" => "\u{457}",
        "yopf" => "\u{1d56a}",
        "yscr" => "\u{1d4ce}",
        "yucy" => "\u{44e}",
        "yuml" => "\u{ff}",
        "zacute" => "\u{17a}",
        "zcaron" => "\u{17e}",
        "zcy" => "\u{437}",
        "zdot" => "\u{17c}",
        "zeta" => "\u{3b6}",
        "zfr" => "\u{1d537}",
        "zhcy" => "\u{436}",
        "zigrarr" => "\u{21dd}",
        "zopf" => "\u{1d56b}",
        "zscr" => "\u{1d4cf}",
        "zwj" => "\u{200d}",
        "zwnj" => "\u{200c}",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ballot_substitution_is_idempotent_and_decodes_html_first() {
        let clean = "[ ] [✓] [×] [✓] [✓]";
        assert_eq!(sanitize_ballot_glyphs("☐ ☑ ☒ ✓ [✓]"), clean);
        assert_eq!(sanitize_ballot_glyphs(clean), clean);
        assert_eq!(
            parse_chat_html("&#9744; &#9745; &#9746; %E2%9C%93 [✓]")[0].text,
            clean
        );
    }

    #[test]
    fn ooc_and_inline_station_colors_are_legible_on_dark_backgrounds() {
        fn luma(c: Color32) -> f32 {
            (0.2126 * f32::from(c.r()) + 0.7152 * f32::from(c.g()) + 0.0722 * f32::from(c.b()))
                / 255.
        }
        for class in ["ooc", "looc", "adminooc", "adminobserverooc"] {
            let run = &parse_chat_html(&format!("<span class={class}>OOC</span>"))[0];
            assert!(run.bold);
            assert_eq!(run.resolve_color(true), rgb24(0xf87171));
            assert!(luma(run.resolve_color(true)) > 0.35);
        }
        for hex in ["#b82e00", "#700038", "#990000", "#8b0000"] {
            let run = &parse_chat_html(&format!(
                "<span class=adminooc><font color='{hex}'>Hello</font></span>"
            ))[0];
            assert_eq!(run.resolve_color(true), rgb24(0xf87171));
            assert_eq!(Some(run.resolve_color(false)), parse_css_color(hex));
        }
        let run = &parse_chat_html("<font color=#170030>Deep purple</font>")[0];
        let bright = egui::Rgba::from(run.resolve_color(true));
        assert!(0.2126 * bright.r() + 0.7152 * bright.g() + 0.0722 * bright.b() >= 0.42);
        for class in ["danger", "red", "redtext"] {
            assert!(
                luma(
                    parse_chat_html(&format!("<span class={class}>Danger</span>"))[0]
                        .resolve_color(true)
                ) > 0.35
            );
        }
    }

    #[test]
    fn fieldsets_and_station_examine_classes_preserve_block_styles() {
        let runs = parse_chat_html("<fieldset><legend>Plant</legend>Leaves</fieldset>Done");
        assert!(runs.iter().any(|r| r.text == "Plant" && r.bold && r.quote));
        assert!(
            runs.iter()
                .any(|r| r.text == "Leaves" && !r.bold && r.quote)
        );
        assert!(runs.iter().any(|r| r.text == "Done" && !r.quote));
        for class in ["boxed_message", "examine_block", "fieldset"] {
            assert!(parse_chat_html(&format!("<div class={class}>Leaves</div>"))[0].quote);
        }
    }

    #[test]
    fn decodes_valid_multibyte_scalars_independently() {
        assert_eq!(decode_percent_utf8("B8%E9%A1%B5"), "B8页");
        assert_eq!(decode_percent_utf8("%E9%A6%96%E9%A1%B5"), "首页");
        assert_eq!(
            decode_percent_utf8("100% %2F %FF%e9%a1%b5 %F0%9F%98%80"),
            "100% %2F %FF页 😀"
        );
        assert_eq!(decode_percent_utf8("%C0%AF%E9%A1"), "%C0%AF%E9%A1");
    }

    #[test]
    fn decodes_entities_once_and_preserves_unknown_references() {
        assert_eq!(
            decode_entities(
                "&nbsp;&amp;&lt;&gt;&quot;&apos;&#39;&#x9996;&#39029;&mdash;&ndash;&hellip;&bull;&laquo;&raquo;&copy;"
            ),
            "\u{a0}&<>\"''首页—–…•«»©"
        );
        assert_eq!(
            decode_entities("&amp;lt; &bogus; &NotEqualTilde; &#x110000;"),
            "&lt; &bogus; ≂\u{338} &#x110000;"
        );
    }

    #[test]
    fn station_classes_adapt_to_both_palettes() {
        for (name, semantic) in [
            ("danger", ChatSemantic::Danger),
            ("userdanger", ChatSemantic::DangerAlert),
            ("radio", ChatSemantic::Radio),
            ("ooc", ChatSemantic::Ooc),
            ("warning", ChatSemantic::Warning),
            ("notice", ChatSemantic::Notice),
            ("security", ChatSemantic::Security),
        ] {
            let run = &parse_chat_html(&format!("<span class='{name}'>Hull</span>"))[0];
            assert_eq!(run.semantic, Some(semantic));
            assert_ne!(run.resolve_color(true), run.resolve_color(false));
            for dark in [true, false] {
                assert_eq!(run.resolve_color(dark), semantic.color(dark));
                assert_eq!(run.resolve_bg(dark).is_some(), name == "userdanger");
            }
        }
    }

    #[test]
    fn linked_images_and_inline_styles_preserve_legacy_runs() {
        let html = "<div><a href='byond://?src=1&amp;x=2'><b>Bridge &amp; Hall</b><img width = '20' height=18 src='crew.png' alt='Officer'></a></div><br><p><em style='background-color:rgba(16, 32, 48, 0.5); color:#abc; font-size:16px;text-decoration:line-through'>%E9%A6%96%E9%A1%B5</em></p>";
        let entry = ChatEntry::from_html(html);
        assert_eq!(entry.raw_html, html);
        assert_eq!(entry.runs, parse_chat_html(html));
        assert_eq!(
            entry
                .runs
                .iter()
                .map(|r| r.text.as_str())
                .collect::<String>(),
            "Bridge & Hall\n首页"
        );
        assert!(entry.runs[0].bold && entry.runs[0].underline);
        assert_eq!(entry.runs[0].href.as_deref(), Some("byond://?src=1&x=2"));
        let ChatSegment::Image(img) = &entry.segments[1] else {
            panic!("missing inline image")
        };
        assert_eq!(
            (&*img.src, &*img.alt, img.width, img.height),
            ("crew.png", "Officer", Some(20), Some(18))
        );
        assert_eq!(img.href, entry.runs[0].href);
        let last = entry.runs.last().unwrap();
        assert!(last.italic && last.strike);
        assert_eq!(last.size, Some(16));
        assert_eq!(last.resolve_color(false), rgb24(0xaabbcc));
        assert_eq!(
            last.resolve_bg(true),
            Some(Color32::from_rgba_unmultiplied(16, 32, 48, 128))
        );
    }

    #[test]
    fn compact_blocks_keep_structural_styles_and_preformatted_text() {
        let html = "<head><style>hidden</style></head><div><h2>Alert</h2></div>\n\n <br><br><blockquote> Deck  \n  two </blockquote><hr><pre> A\n  B</pre>";
        let entry = ChatEntry::from_html(html);
        assert_eq!(
            entry
                .runs
                .iter()
                .map(|r| r.text.as_str())
                .collect::<String>(),
            "Alert\nDeck two \n A\n  B"
        );
        assert!(entry.runs.iter().any(|r| r.quote));
        assert!(entry.runs.last().unwrap().monospace);
        assert_eq!(parse_css_color("rebeccapurple"), Some(rgb24(0x663399)));
    }

    #[test]
    fn malformed_closing_br_tags_emit_line_breaks() {
        let cases = [
            "Line 1</br>Line 2",
            "Line 1</BR>Line 2",
            "Line 1</br >Line 2",
            "<b>Header</br>Body</b>",
        ];
        for html in cases {
            let text: String = parse_chat_html(html)
                .into_iter()
                .map(|r| r.text)
                .collect();
            assert!(
                text.contains('\n'),
                "expected malformed </br> to emit a newline for {html:?}, got {text:?}"
            );
        }
        assert_eq!(
            parse_chat_html("Alpha</br>Beta</br>Gamma")
                .into_iter()
                .map(|r| r.text)
                .collect::<String>(),
            "Alpha\nBeta\nGamma"
        );
        // Preserves surrounding bold formatting across `</br>` without popping unrelated tags.
        let runs = parse_chat_html("<b>One</br>Two</b>");
        assert!(runs.iter().any(|r| r.text == "One" && r.bold));
        assert!(runs.iter().any(|r| r.text == "Two" && r.bold));
        assert_eq!(
            runs.iter().map(|r| r.text.as_str()).collect::<String>(),
            "One\nTwo"
        );
    }
}
