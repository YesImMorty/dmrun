use crate::fast::HashMap;
use crate::interp::*;
use crate::text;
use crate::value::*;

// ---------------------------------------------------------------------------
// .dmm parsing (standard and TGM; var overrides limited to literals)

pub(super) struct Prefab {
    pub(super) path: String,
    pub(super) vars: Vec<(String, String)>,
}

pub(super) struct Dmm {
    pub(super) dict: HashMap<String, Vec<Prefab>>,
    pub(super) blocks: Vec<((i32, i32, i32), Vec<String>)>,
    pub(super) keylen: usize,
}

pub(super) fn parse_dmm(src: &str) -> anyhow::Result<Dmm> {
    let b = src.as_bytes();
    let mut i = 0;
    let mut dict = HashMap::default();
    let mut blocks = Vec::new();
    let mut keylen = 0;
    let read_string = |i: &mut usize| -> String {
        // at opening quote
        *i += 1;
        let start = *i;
        while *i < b.len() && b[*i] != b'"' {
            if b[*i] == b'\\' {
                *i += 1;
            }
            *i += 1;
        }
        let s = String::from_utf8_lossy(&b[start..*i]).into_owned();
        *i += 1;
        s
    };
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'"' => {
                let key = read_string(&mut i);
                keylen = key.len();
                while i < b.len() && b[i] != b'(' {
                    i += 1;
                }
                i += 1;
                let mut prefabs = Vec::new();
                loop {
                    while i < b.len() && (b[i] as char).is_whitespace() || b.get(i) == Some(&b',') {
                        i += 1;
                    }
                    if i >= b.len() || b[i] == b')' {
                        i += 1;
                        break;
                    }
                    let start = i;
                    while i < b.len() && !matches!(b[i], b'{' | b',' | b')') && !(b[i] as char).is_whitespace() {
                        i += 1;
                    }
                    let path = String::from_utf8_lossy(&b[start..i]).into_owned();
                    let mut vars = Vec::new();
                    while i < b.len() && (b[i] as char).is_whitespace() {
                        i += 1;
                    }
                    if b.get(i) == Some(&b'{') {
                        i += 1;
                        let mut cur = String::new();
                        while i < b.len() && b[i] != b'}' {
                            if b[i] == b'"' {
                                let s0 = i;
                                read_string(&mut i);
                                cur.push_str(&String::from_utf8_lossy(&b[s0..i]));
                                continue;
                            }
                            if b[i] == b';' {
                                vars.push(std::mem::take(&mut cur));
                            } else {
                                cur.push(b[i] as char);
                            }
                            i += 1;
                        }
                        vars.push(cur);
                        i += 1;
                    }
                    let vars = vars
                        .into_iter()
                        .filter_map(|v| {
                            let (k, val) = v.split_once('=')?;
                            Some((k.trim().to_string(), val.trim().to_string()))
                        })
                        .collect();
                    prefabs.push(Prefab { path, vars });
                }
                dict.insert(key, prefabs);
            }
            b'(' => {
                let start = i + 1;
                while i < b.len() && b[i] != b')' {
                    i += 1;
                }
                let coords: Vec<i32> = String::from_utf8_lossy(&b[start..i]).split(',').filter_map(|s| s.trim().parse().ok()).collect();
                while i < b.len() && b[i] != b'"' {
                    i += 1;
                }
                i += 1;
                let body_start = i;
                while i + 1 < b.len() && !(b[i] == b'"' && b[i + 1] == b'}') {
                    i += 1;
                }
                let body = String::from_utf8_lossy(&b[body_start..i]).into_owned();
                i += 2;
                let rows: Vec<String> = body.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
                if coords.len() == 3 {
                    blocks.push(((coords[0], coords[1], coords[2]), rows));
                }
            }
            _ => i += 1,
        }
    }
    Ok(Dmm { dict, blocks, keylen })
}

pub(super) fn literal_value(vm: &Vm, raw: &str) -> Option<Value> {
    let mut raw = raw.trim();
    while let Some(inner) = raw.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
        raw = inner.trim();
    }
    if raw == "null" {
        return Some(Value::Null);
    }
    if let Some(body) = raw.strip_prefix("list(").and_then(|s| s.strip_suffix(')')) {
        let list = Value::list(Vec::new());
        let Value::List(l) = &list else { unreachable!() };
        for entry in split_map_literal(body, ',')? {
            if entry.trim().is_empty() { continue; }
            let pair = split_map_literal(entry, '=')?;
            let key = literal_value(vm, pair[0])?;
            let value = match pair.as_slice() {
                [_] => None,
                [_, value] => Some(literal_value(vm, value)?),
                _ => return None,
            };
            let mut list = l.borrow_mut();
            list.items.push(key.clone());
            if let Some(value) = value { list.assoc.insert(key.key(), value); }
        }
        return Some(list);
    }
    if let Some(s) = raw.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
        return Some(Value::str(&text::parse_plain(s)));
    }
    if let Some(s) = raw.strip_prefix('\'').and_then(|r| r.strip_suffix('\'')) {
        return Some(Value::cached_resource(s));
    }
    if raw.starts_with('/') {
        return vm.find_type(raw).map(Value::Path);
    }
    raw.parse::<f32>().ok().map(Value::Num)
}

/// Split list entries or associations without splitting nested lists or text.
fn split_map_literal(raw: &str, delimiter: char) -> Option<Vec<&str>> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut depth = 0usize;
    let mut quote = None;
    let mut escaped = false;
    for (i, ch) in raw.char_indices() {
        if let Some(q) = quote {
            if escaped { escaped = false; }
            else if ch == '\\' { escaped = true; }
            else if ch == q { quote = None; }
        } else {
            match ch {
                '"' | '\'' => quote = Some(ch),
                '(' => depth += 1,
                ')' => depth = depth.checked_sub(1)?,
                c if c == delimiter && depth == 0 => { parts.push(&raw[start..i]); start = i + c.len_utf8(); }
                _ => {}
            }
        }
    }
    if quote.is_some() || depth != 0 { return None; }
    parts.push(&raw[start..]);
    Some(parts)
}
