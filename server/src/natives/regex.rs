use std::ops::Range;
use crate::interp::*;
use crate::text::Text;
use crate::value::*;
use super::state::RegexState;
use super::util::{arg, num};

/// Convert DM's one-based, possibly relative regex bounds to byte offsets.
pub(crate) fn regex_bounds(hay: &str, start: f32, end: f32, chars: bool) -> Option<(usize, usize, bool)> {
    let length = if chars { hay.chars().count() } else { hay.len() };
    if start as i64 > length as i64 + 1 { return None; }
    let offset = |n: f32| {
        let n = n as i64;
        let index = if n <= 0 { length as i64 + n } else { n - 1 };
        let index = index.clamp(0, length as i64) as usize;
        if chars { hay.char_indices().nth(index).map(|(i, _)| i).unwrap_or(hay.len()) } else { index }
    };
    let from = offset(start);
    let to = offset(end);
    let allow_end = to == hay.len() && (end == 0.0 || end > length as f32);
    Some((from, to, allow_end))
}

/// Bounds of a `splittext()` search. An empty range yields an empty list.
/// Unlike an omitted Start, an explicit 0 or null means the end of the text.
pub(super) fn split_bounds(text: &str, a: &[Value], chars: bool) -> Option<(usize, usize, bool)> {
    let start = if a.len() > 2 { num(a, 2, 0.0) } else { 1.0 };
    let end = num(a, 3, 0.0);
    regex_bounds(text, start, end, chars)
        .filter(|&(from, to, _)| from < to || (from == to && end as i64 == 0))
}

// A byte search may start between the bytes of a UTF-8 character. The
// engine sees those continuation bytes as individual non-word characters.
// NUL is unavailable in a DM string. One NUL per byte keeps capture offsets
// relative to the original input and leaves all following characters intact.
struct RegexSubject<'a> {
    text: &'a str,
    split: Option<(String, Range<usize>)>,
}

impl<'a> RegexSubject<'a> {
    fn new(text: &'a str) -> Self { Self { text, split: None } }

    fn at(&mut self, pos: usize) -> &str {
        if self.text.is_char_boundary(pos) { return self.text; }
        let range = self.text.floor_char_boundary(pos)..self.text.ceil_char_boundary(pos);
        let (view, previous) = self.split.get_or_insert_with(|| (self.text.to_owned(), 0..0));
        if *previous != range {
            view.replace_range(previous.clone(), &self.text[previous.clone()]);
            view.replace_range(range.clone(), &"\0\0\0\0"[..range.len()]);
            *previous = range;
        }
        view
    }
}

impl Vm {
    pub fn make_regex(&mut self, pattern: &str, flags: &str) -> RtResult<Value> {
        let flags_val = if flags.is_empty() { Value::Null } else { Value::str(flags) };
        let r = self.new_builtin("/regex", &[("name", Value::str(pattern)), ("flags", flags_val)])?;
        self.compile_regex(r.as_ref().unwrap(), pattern, flags)?;
        Ok(r)
    }

    pub(crate) fn compile_regex(&mut self, id: ObjId, pattern: &str, flags: &str) -> RtResult<()> {
        let has = |letter: u8| flags.bytes().any(|c| c.eq_ignore_ascii_case(&letter));
        let mode = usize::from(has(b'i')) | (usize::from(has(b'm')) << 1);
        let programs = &mut self.ext.regex_programs[mode];
        let re = if let Some(compiled) = programs.get(pattern) {
            compiled.clone()
        } else {
            let mut source = String::new();
            if mode & 1 != 0 { source.push_str("(?i)"); }
            source.push_str(&translate_dm_regex(pattern, mode & 1 != 0, mode & 2 != 0));
            let compiled = match fancy_regex::Regex::new(&source) {
                Ok(re) => std::rc::Rc::new(re),
                Err(e) => return err(format!("bad regex {pattern:?}: {e}")),
            };
            // Bound retention for games which generate patterns from dynamic input.
            if pattern.len() <= 4096 {
                if programs.len() >= 32 { programs.clear(); }
                programs.insert(pattern.to_owned(), compiled.clone());
            }
            compiled
        };
        self.ext.regexes.insert(id, RegexState { re, global: has(b'g') });
        Ok(())
    }

    /// `/regex.Find(text, start, end)`; also used by findtext(text, regex).
    pub fn regex_find_rc(&mut self, id: ObjId, hay_rc: &std::rc::Rc<str>, start: Option<f32>, end: f32, chars: bool) -> RtResult<Value> {
        let hay: &str = hay_rc.as_ref();
        let Some(st) = self.ext.regexes.get(&id) else { return err("regex not compiled") };
        let global = st.global;
        let vars = &self.obj(id).unwrap().vars;
        let same_text = global && matches!(vars.get_sym(sym::STAT_NAME),
            Some(Value::Text(prev)) if prev.flat_ptr_eq(hay_rc) || prev.flat().as_ref() == hay);
        let start = if same_text {
            vars.get_sym(sym::NEXT).and_then(|v| match v {
                Value::Num(n) => Some(*n), _ => None,
            }).unwrap_or(1.0)
        } else {
            start.unwrap_or(1.0)
        };
        let mut subject = RegexSubject::new(hay);
        let found = match regex_bounds(hay, start, end, chars) {
            Some((from, to, allow_end)) if from <= to => {
                st.re.captures_from_pos(subject.at(from), from).ok().flatten().filter(|c| {
                    let index = c.get(0).unwrap().start();
                    index < to || (allow_end && index == to)
                })
            }
            _ => None,
        };
        let o = self.obj_mut(id).unwrap();
        if global && !same_text {
            o.vars.insert_sym(sym::STAT_NAME, Value::Text(Text::plain_rc(hay_rc.clone())));
        }
        match found {
            Some(c) => {
                let m = c.get(0).unwrap();
                // Find exposes zero-width captures as null. The whole match
                // and the arguments to replacement callbacks keep empty text.
                let groups: Vec<Value> = (1..c.len()).map(|i| {
                    c.get(i).filter(|g| !g.as_str().is_empty())
                        .map(|g| Value::Text(Text::from_dm_bytes(&hay.as_bytes()[g.range()]))).unwrap_or(Value::Null)
                }).collect();
                o.vars.insert_sym(sym::MATCH, Value::Text(Text::from_dm_bytes(&hay.as_bytes()[m.range()])));
                let group = if groups.is_empty() { Value::Null } else { Value::list(groups) };
                let old = o.vars.insert_sym(sym::GROUP, group.clone());
                self.gc_retain(&group);
                if let Some(old) = old {
                    self.gc_release(&old);
                }
                let o = self.obj_mut(id).unwrap();
                let index = if chars { hay[..m.start()].chars().count() } else { m.start() };
                o.vars.insert_sym(sym::INDEX, Value::Num((index + 1) as f32));
                if global {
                    let finish = if chars { hay[..m.end()].chars().count() } else { m.end() };
                    let next = if m.end() == m.start() { finish + 2 } else { finish + 1 };
                    o.vars.insert_sym(sym::NEXT, Value::Num(next as f32));
                }
                Ok(Value::Num((index + 1) as f32))
            }
            None => {
                if global { o.vars.insert_sym(sym::NEXT, Value::Null); }
                Ok(Value::Num(0.0))
            }
        }
    }

    pub fn regex_replace(&mut self, id: ObjId, input: &Value, rep: &Value, usr: Value, start: f32, end: f32, chars: bool) -> RtResult<Value> {
        let Some(st) = self.ext.regexes.get(&id) else { return err("regex not compiled") };
        let re = st.re.clone();
        let global = st.global;
        // A zero-width pattern can match null just like an empty haystack.
        // A failed search, however, returns the original null value.
        let hay = self.flat(input);
        let keep_null = matches!(input, Value::Null);
        let Some((from, to, allow_end)) = regex_bounds(&hay, start, end, chars) else {
            return Ok(if keep_null { Value::Null } else { Value::str(&hay) });
        };
        let mut subject = RegexSubject::new(&hay);
        let bytes = hay.as_bytes();
        let mut out = Vec::new();
        let mut last = 0;
        let mut pos = from;
        let mut found = false;
        let mut matched = None;
        while pos < to || (allow_end && pos == to) {
            let Ok(Some(c)) = re.captures_from_pos(subject.at(pos), pos) else { break };
            let m = c.get(0).unwrap();
            // End bounds the start of a match; the match may extend past it.
            if m.start() > to || (m.start() == to && !allow_end) { break; }
            found = true;
            out.extend_from_slice(&bytes[last..m.start()]);
            let group = |i| c.get(i).map(|g| &bytes[g.range()]);
            let replacement_start = out.len();
            match rep {
                Value::ProcRef(pr) => {
                    let args: Vec<(Option<String>, Value)> = (0..c.len()).map(|i| (None, group(i)
                        .map(|g| Value::Text(Text::from_dm_bytes(g))).unwrap_or(Value::Null))).collect();
                    let pr = pr.clone();
                    if let Some(owner) = pr.ty.filter(|_| !pr.global) {
                        if self.resolve_procref_target(owner, &pr.name, pr.idx).is_none() {
                            return err(format!("undefined proc {}.{}()", self.type_path(owner), pr.name));
                        }
                    }
                    let cb_usr = usr.clone();
                    let result = self.outside_try(|vm| vm.run_task(move |vm| {
                        vm.export_dot_next = true;
                        let mut f = Frame::new(Value::Null, cb_usr.clone());
                        if pr.global {
                            vm.call_global_procref(&mut f, Value::Null, &pr, args)
                        } else if let Some(owner) = pr.ty {
                            let Some((ty, idx)) = vm.resolve_procref_target(owner, &pr.name, pr.idx) else {
                                return err(format!("undefined proc {}.{}()", vm.type_path(owner), pr.name));
                            };
                            vm.invoke(ty, idx, &pr.name, Value::Null, cb_usr, args)
                        } else {
                            vm.call_global_pub(&mut f, &pr.name, args)
                        }
                    }));
                    self.export_dot_next = false;
                    let r = match result {
                        Some(res) => res?,
                        None => {
                            let dot = self.suspend_dot.take().unwrap_or(Value::Null);
                            self.gc_release(&dot);
                            dot
                        }
                    };
                    out.extend_from_slice(self.flat(&r).as_bytes());
                }
                other => {
                    let replacement = self.flat(other);
                    let mut iter = replacement.bytes();
                    while let Some(b) = iter.next() {
                        if b != b'$' { out.push(b); continue; }
                        match iter.next() {
                            Some(n @ b'0'..=b'9') => out.extend_from_slice(group((n - b'0') as usize).unwrap_or_default()),
                            Some(b'&') => out.extend_from_slice(&bytes[m.range()]),
                            Some(b'`') => out.extend_from_slice(&bytes[..m.start()]),
                            Some(b'\'') => out.extend_from_slice(&bytes[m.end()..]),
                            Some(b'$') | None => out.push(b'$'),
                            Some(n) => out.extend_from_slice(&[b'$', n]),
                        }
                    }
                }
            }
            if !global {
                matched = Some((m.start(), out.len() - replacement_start));
            }
            last = m.end();
            if !global { break; }
            // Even Replace_char advances one byte following an empty match.
            pos = m.end() + usize::from(m.start() == m.end());
        }
        if !found && keep_null { return Ok(Value::Null); }
        out.extend_from_slice(&bytes[last..]);
        let result = Value::Text(Text::from_dm_bytes(&out));
        if let Some((index, replacement_len)) = matched {
            let o = self.obj_mut(id).unwrap();
            o.vars.insert_sym(sym::STAT_NAME, result.clone());
            o.vars.insert_sym(sym::INDEX, Value::Num((index + 1) as f32));
            o.vars.insert_sym(sym::NEXT, Value::Num((index + replacement_len + 1) as f32));
        }
        Ok(result)
    }

    /// `splittext(text, regex, start, end, include_delimiters)`.
    pub(crate) fn regex_split(&self, id: ObjId, a: &[Value], chars: bool) -> Vec<Value> {
        let hay = match a.first() { Some(Value::Text(t)) => t.as_str(), _ => "" };
        let Some(st) = self.ext.regexes.get(&id) else { return vec![Value::str(hay)] };
        let Some((from, to, allow_end)) = split_bounds(hay, a, chars) else { return Vec::new() };
        let inside = |pos: usize| pos < to || (allow_end && pos == to);
        let include = num(a, 4, 0.0) >= 1.0;
        let bytes = hay.as_bytes();
        let piece = |range: Range<usize>| Value::Text(Text::from_dm_bytes(&bytes[range]));
        let mut subject = RegexSubject::new(hay);
        let mut out = Vec::new();
        let (mut last, mut previous, mut pos) = (0, from, from);
        while inside(pos) {
            let Ok(Some(c)) = st.re.captures_from_pos(subject.at(pos), pos) else { break };
            let m = c.get(0).unwrap();
            // End limits where a match may start, but not an empty one.
            if !m.range().is_empty() && !inside(m.start()) { break; }
            // An empty match right after the previous one does not split again.
            if m.range() == (previous..previous) {
                pos = m.end() + 1;
                continue;
            }
            out.push(piece(last..m.start()));
            if include { out.push(piece(m.range())); }
            // DreamDaemon ends every capture where the whole match ends.
            for i in 1..c.len() {
                out.push(c.get(i).map_or(Value::Null, |g| piece(g.start().min(m.end())..m.end())));
            }
            last = m.end();
            previous = last;
            pos = last;
        }
        out.push(piece(last..bytes.len()));
        out
    }

    pub fn regex_id(&self, v: &Value) -> Option<ObjId> {
        v.as_ref().filter(|id| self.ext.regexes.contains_key(id))
    }
    pub(crate) fn ext_regex(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        let s = |vm: &Vm, i: usize| vm.flat(&arg(a, i));
        Ok(Some(match name {
            "regex" => {
                if let Some(id) = a.first().and_then(|v| self.regex_id(v)) {
                    // regex(existing) copies it
                    let (pat, flags) = {
                        let o = self.obj(id).unwrap();
                        (o.vars.get_sym(sym::NAME).cloned().unwrap_or(Value::Null), o.vars.get_sym(sym::FLAGS).cloned().unwrap_or(Value::Null))
                    };
                    let (p, fl) = (self.flat(&pat).to_string(), self.flat(&flags).to_string());
                    self.make_regex(&p, &fl)?
                } else {
                    if a.is_empty() {
                        return Ok(Some(Value::Null));
                    }
                    if matches!(a.first(), Some(Value::Null)) {
                        return err("Invalid regex");
                    }
                    let (p, fl) = (s(self, 0).to_string(), s(self, 1).to_string());
                    self.make_regex(&p, &fl)?
                }
            }
            "REGEX_QUOTE" => Value::str(&fancy_regex::escape(&s(self, 0))),
            "REGEX_QUOTE_REPLACEMENT" => Value::str(&s(self, 0).replace('$', "$$")),
            _ => return Ok(None),
        }))
    }


    pub(crate) fn regex_method(&mut self, ty_path: &str, id: ObjId, name: &str, args: &[Value], usr: Value) -> RtResult<Option<Value>> {
        Ok(Some(match (ty_path, name) {
            ("/regex", "New") => {
                if matches!(args.first(), None | Some(Value::Null)) {
                    return err("Invalid regex");
                }
                let (p, fl) = if let Some(other_id) = args.first().and_then(|v| self.regex_id(v)) {
                    let (pat, flags) = {
                        let o = self.obj(other_id).unwrap();
                        (o.vars.get_sym(sym::NAME).cloned().unwrap_or(Value::Null), o.vars.get_sym(sym::FLAGS).cloned().unwrap_or(Value::Null))
                    };
                    (self.flat(&pat).to_string(), self.flat(&flags).to_string())
                } else {
                    (self.flat(&arg(args, 0)).to_string(), self.flat(&arg(args, 1)).to_string())
                };
                let o = self.obj_mut(id).unwrap();
                o.vars.insert_sym(sym::NAME, Value::str(&p));
                o.vars.insert_sym(sym::FLAGS, if fl.is_empty() { Value::Null } else { Value::str(&fl) });
                self.compile_regex(id, &p, &fl)?;
                Value::Null
            }
            ("/regex", "Find") | ("/regex", "Find_char") => {
                let hay = self.flat(&arg(args, 0));
                let start = match args.get(1) { Some(Value::Num(n)) => Some(*n), _ => None };
                self.regex_find_rc(id, &hay, start, num(args, 2, 0.0), name == "Find_char")?
            }
            ("/regex", "Replace") | ("/regex", "Replace_char") => {
                let start = match args.get(2) { Some(Value::Num(n)) => *n, _ => 1.0 };
                self.regex_replace(id, &arg(args, 0), &arg(args, 1), usr, start, num(args, 3, 0.0), name == "Replace_char")?
            }
            _ => return Ok(None),
        }))
    }

}


type PatternChars<'a> = std::iter::Peekable<std::str::Chars<'a>>;

fn shorthand(c: char) -> Option<&'static str> {
    Some(match c {
        'w' => "[A-Za-z0-9_]",
        'W' => r"[^A-Za-z0-9_\r\n]",
        'l' => "[A-Za-z]",
        'L' => r"[^A-Za-z\r\n]",
        'd' => "[0-9]",
        'D' => r"[^0-9\r\n]",
        's' => r"[\x01-\x09\x0b\x0c\x0e-\x20]",
        'S' => r"[^\x01-\x20]",
        _ => return None,
    })
}

fn hex_escape(it: &mut PatternChars, kind: char) -> Option<char> {
    let digits = match kind { 'x' => 2, 'u' => 4, 'U' => 6, _ => return None };
    let mut value = 0;
    for _ in 0..digits {
        value = value * 16 + it.next_if(char::is_ascii_hexdigit)?.to_digit(16)?;
    }
    char::from_u32(value)
}

fn push_code(out: &mut String, c: char) {
    use std::fmt::Write as _;
    write!(out, "\\x{{{:x}}}", c as u32).unwrap();
}

fn lower(c: char) -> char { c.to_lowercase().next().unwrap() }

fn alternate_case(c: char) -> char {
    if lower(c) != c { return lower(c); }
    // DM uses one code point per endpoint (e.g. sharp s never becomes SS).
    let mut up = c.to_uppercase();
    let first = up.next().unwrap();
    if up.next().is_none() { first } else { c }
}

// Ordinary literals compare their lowercase code points. ASCII and multibyte
// literals remain distinct, including k and Kelvin sign. A bracket expression
// instead compiles two concrete endpoints and is handled by translate_class.
fn push_literal(out: &mut String, c: char, insensitive: bool) {
    if !insensitive || (c.is_ascii() && !matches!(c, 'k' | 'K' | 's' | 'S')) {
        push_code(out, c);
        return;
    }
    out.push_str("(?-i:[");
    if c.is_ascii() {
        out.push(c.to_ascii_lowercase());
        out.push(c.to_ascii_uppercase());
    } else {
        static CAPITALS: std::sync::OnceLock<crate::fast::HashMap<char, Vec<char>>> = std::sync::OnceLock::new();
        let capitals = CAPITALS.get_or_init(|| {
            let mut result = crate::fast::HashMap::<char, Vec<char>>::default();
            for u in (128..=0x10ffff).filter_map(char::from_u32) {
                if lower(u) != u { result.entry(lower(u)).or_default().push(u); }
            }
            result
        });
        let key = lower(c);
        if !key.is_ascii() { push_code(out, key); }
        if let Some(variants) = capitals.get(&key) {
            for &v in variants { push_code(out, v); }
        }
    }
    out.push_str("])");
}

enum ClassItem {
    Literal(char),
    Dash,
    Set(String),
}

fn push_interval(out: &mut String, first: char, last: char, insensitive: bool) {
    let mut range = |a, b| {
        push_code(out, a);
        if a < b || (!insensitive && a != b) {
            out.push('-');
            push_code(out, b);
        }
    };
    range(first, last);
    if insensitive {
        let (a, b) = (alternate_case(first), alternate_case(last));
        if (a, b) != (first, last) { range(a, b); }
    }
}

fn translate_class(it: &mut PatternChars, out: &mut String, insensitive: bool, multiline: bool) {
    out.push_str("(?-i:[");
    if it.next_if_eq(&'^').is_some() {
        out.push('^');
        // The m flag also keeps negated classes on one line.
        if multiline { out.push_str(r"\r\n"); }
    }
    let mut items = Vec::new();
    if it.next_if_eq(&']').is_some() { items.push(ClassItem::Literal(']')); }
    while let Some(c) = it.next() {
        let item = match c {
            ']' => {
                let mut items = items.as_slice();
                while let Some((item, rest)) = items.split_first() {
                    match (item, rest) {
                        (ClassItem::Literal(a), [ClassItem::Dash, ClassItem::Literal(b), tail @ ..]) => {
                            push_interval(out, *a, *b, insensitive);
                            items = tail;
                            continue;
                        }
                        (ClassItem::Literal(a), _) => push_interval(out, *a, *a, insensitive),
                        (ClassItem::Set(s), _) => out.push_str(s),
                        (ClassItem::Dash, _) => push_code(out, '-'),
                    }
                    items = rest;
                }
                out.push_str("])");
                return;
            }
            '-' => ClassItem::Dash,
            '\\' => {
                let Some(n) = it.next() else { break };
                if let Some(set) = shorthand(n) { ClassItem::Set(set.into()) }
                else if matches!(n, 'x' | 'u' | 'U') {
                    let Some(c) = hex_escape(it, n) else { break };
                    ClassItem::Literal(c)
                } else {
                    ClassItem::Literal(match n {
                        'n' => '\n',
                        'r' => '\r',
                        't' => '\t',
                        _ if insensitive => lower(n),
                        _ => n,
                    })
                }
            }
            _ => ClassItem::Literal(if insensitive { lower(c) } else { c }),
        };
        items.push(item);
    }
    // Leave malformed classes unclosed for the compiler to diagnose.
}

/// Translate DM regular expressions into the UTF-8 backend's dialect.
fn translate_dm_regex(p: &str, insensitive: bool, multiline: bool) -> String {
    let mut out = String::with_capacity(p.len());
    let mut it = p.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\\' => {
                let Some(n) = it.next() else { out.push('\\'); break };
                if matches!(n, 'b' | 'B') {
                    let word = "[A-Za-z0-9_]";
                    let (left, right) = if n == 'b' { ("=", "!") } else { ("!", "=") };
                    out.push_str(&format!("(?-i:(?<{left}{word})(?!{word})|(?<{right}{word})(?={word}))"));
                } else if let Some(set) = shorthand(n) {
                    out.push_str("(?-i:");
                    out.push_str(set);
                    out.push(')');
                } else if matches!(n, 'x' | 'u' | 'U') && it.peek().is_some_and(char::is_ascii_hexdigit) {
                    if let Some(c) = hex_escape(&mut it, n) { push_literal(&mut out, c, insensitive); }
                    else { out.push_str(r"\x{}"); }
                } else {
                    match n {
                        'Z' => out.push_str(r"\z"),
                        // Malformed code points stay as they are for the compiler to reject.
                        'A' | 'n' | 'r' | 't' | 'x' | 'u' | 'U' | '1'..='9' => { out.push('\\'); out.push(n); }
                        // Any other escaped character stands for itself.
                        _ => push_literal(&mut out, n, insensitive),
                    }
                }
            }
            '[' => translate_class(&mut it, &mut out, insensitive, multiline),
            '.' => out.push_str(r"[^\r\n]"),
            '^' if multiline => out.push_str(r"(?:\A|(?<=\n)|(?<=\r)(?!\n))"),
            '$' if multiline => out.push_str(r"(?=[\r\n]|\z)"),
            // Keep backend group flags and capture names as syntax.
            '(' if it.next_if_eq(&'?').is_some() => {
                out.push_str("(?");
                while let Some(c) = it.next_if(|c| c.is_ascii_alphabetic() || *c == '-') { out.push(c); }
                if it.peek() == Some(&'<') {
                    out.push(it.next().unwrap());
                    while let Some(c) = it.next_if(|c| c.is_alphanumeric() || *c == '_') { out.push(c); }
                }
            }
            'k' | 'K' | 's' | 'S' if insensitive => push_literal(&mut out, c, true),
            c if insensitive && !c.is_ascii() => push_literal(&mut out, c, true),
            _ => out.push(c),
        }
    }
    out
}
#[cfg(test)]
mod tests {
    use super::translate_dm_regex;

    fn first(pattern: &str, multiline: bool, hay: &str) -> Option<String> {
        let source = translate_dm_regex(pattern, false, multiline);
        let re = fancy_regex::Regex::new(&source).unwrap();
        re.find(hay).unwrap().map(|m| m.as_str().to_owned())
    }

    #[test]
    fn unknown_escapes_are_literals() {
        for c in ('!'..='~').filter(|c| !"123456789AZbBdDlLnrsStuUwWx".contains(*c)) {
            for pattern in [format!("\\{c}"), format!("[\\{c}]")] {
                assert_eq!(first(&pattern, false, &format!("\u{1}{c}")), Some(c.to_string()), "{pattern}");
            }
        }
        assert_eq!(first(r"[\Z\A]+", false, "xAZ").as_deref(), Some("AZ"));
        assert!(fancy_regex::Regex::new(&translate_dm_regex(r"\xg", false, false)).is_err());
    }

    #[test]
    fn end_anchor_ignores_a_final_newline() {
        assert_eq!(first(r"[.,?!]\Z", false, "Hello.").as_deref(), Some("."));
        assert_eq!(first(r"[.,?!]\Z", false, "Hello.\n"), None);
        assert_eq!(first(r"[.,?!]\Z", true, "Hello.\nWorld"), None);
    }

    #[test]
    fn negated_classes_stay_on_one_line_with_the_m_flag() {
        assert_eq!(first("[^a]+", false, "ab\ncd").as_deref(), Some("b\ncd"));
        assert_eq!(first("[^a]+", true, "ab\ncd").as_deref(), Some("b"));
        assert_eq!(first(r"b[\n]c", true, "ab\ncd").as_deref(), Some("b\nc"));
    }

    #[test]
    fn errors_in_procs_that_natives_call_do_not_reach_the_try_around_them() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("callback_errors.dme");
        std::fs::write(
            &dme,
            r#"
/world
	maxx = 3
	maxy = 1
/proc/fails(m)
	. = "<[m]>"
	CRASH("bang")
/proc/goes_on(m)
	fails(m)
	return "+"
/obj/mover/Move()
	. = ..()
	fails()
/obj/crossed/Cross()
	. = 1
	fails()
/datum/saved/New()
	fails()
/datum/saved/Write()
	fails()
/datum/saved/Read()
	fails()
/world/New()
	var/turf/T = locate(2, 1, 1)
	var/datum/saved/D = new
	try
		var/regex/R = regex("a", "g")
		world.log << "[replacetext("aba", "a", /proc/fails)] [R.Replace("aba", /proc/goes_on)]"
		var/obj/mover/M = new(locate(1, 1, 1))
		new /obj/crossed(T)
		world.log << "[step(M, EAST)] [M.x] [T.Enter(M)]"
		var/savefile/F = new
		F["x"] << D
		F["x"] >> D
		world.log << D.type
		M.Move(locate(3, 1, 1))
		world.log << "not here"
	catch(var/exception/e)
		world.log << "caught [e.name]"
	del(world)
"#,
        )
        .unwrap();
        for vm_enabled in [true, false] {
            let res = crate::run_headless_case(
                &dme,
                &crate::HeadlessConfig {
                    vm_enabled,
                    gc_verify: true,
                    max_ticks: 10,
                    trusted: true,
                    ..crate::HeadlessConfig::default()
                },
            )
            .unwrap();
            let log: Vec<_> = res.world_log.iter().skip_while(|l| !l.starts_with('<')).collect();
            assert_eq!(log, ["<a>b<a> +b+", "1 2 1", "/datum/saved", "caught bang"], "vm={vm_enabled}");
        }
    }

    #[test]
    fn regex_empty_ctor_errors_and_sleeping_callback_detaches() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("regex_parity.dme");
        std::fs::write(
            &dme,
            r#"
/proc/sleepy_cb(m)
	. = "NOW"
	sleep(1)
	return "LATER"

/world
	sleep_offline = 0

/world/New()
	try
		var/regex/r0 = new()
		world.log << "NEW0:[r0]"
	catch(var/exception/e1)
		world.log << "NEW0:ERR:[e1.name]"
	try
		var/regex/r1 = regex(null)
		world.log << "RXNULL:[r1]"
	catch(var/exception/e2)
		world.log << "RXNULL:ERR:[e2.name]"
	var/regex/r2 = regex()
	var/regex/r3 = regex("a", "g")
	var/regex/r4 = regex("a")
	world.log << "EMPTY:[isnull(r2)]|[isnull(r4.flags)]|[r3.Replace("aba", /proc/sleepy_cb)]"
	del(world)
"#,
        )
        .unwrap();
        for vm_enabled in [true, false] {
            let res = crate::run_headless_case(
                &dme,
                &crate::HeadlessConfig {
                    vm_enabled,
                    gc_verify: true,
                    max_ticks: 10,
                    trusted: true,
                    lenient: false,
                    ..crate::HeadlessConfig::default()
                },
            )
            .unwrap();
            assert_eq!(
                res.world_log,
                vec![
                    "NEW0:ERR:Invalid regex",
                    "RXNULL:ERR:Invalid regex",
                    "EMPTY:1|1|NOWbNOW",
                ],
                "vm_enabled={vm_enabled}"
            );
        }
    }

}
