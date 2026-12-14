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

mod reader;
pub(super) use reader::parse_dmm;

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
            let raw_key = pair[0].trim();
            // Match DM's list(name = value) before f32 parsing can turn a
            // name like Inf or NaN into a number. Keep null a literal.
            let key = if pair.len() == 2
                && raw_key != "null"
                && raw_key.len() <= 128
                && raw_key.as_bytes().first().is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
                && raw_key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                Value::str(raw_key)
            } else {
                literal_value(vm, raw_key)?
            };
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
