use std::ops::Range;
use crate::interp::*;
use crate::text::Text;
use crate::value::*;
use super::state::RegexState;
use super::util::{arg, num};

/// Single non-NUL ASCII byte (or case-insensitive ASCII letter pair) matcher.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ByteMatch {
    Exact(u8),
    AsciiPair(u8, u8),
}

/// Compile-time mandatory literal prefilter for skipping non-matching haystacks
/// (and jumping past non-matching prefixes) before entering `fancy_regex`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RegexPrefilter {
    None,
    /// Match MUST start at a byte matching `first`, and if `follow` is `Some((min_gap, second))`,
    /// a byte matching `second` MUST occur at or after `first_pos + 1 + min_gap`.
    Leading {
        first: ByteMatch,
        follow: Option<(usize, ByteMatch)>,
    },
    /// Match MUST contain a byte matching `req` somewhere at or after `pos`.
    Required(ByteMatch),
}

pub(crate) struct CompiledRegex {
    pub(crate) re: fancy_regex::Regex,
    pub(crate) prefilter: RegexPrefilter,
    pub(crate) has_captures: bool,
}

#[inline]
fn find_byte_match(hay: &str, range: Range<usize>, bm: ByteMatch) -> Option<usize> {
    if range.start >= range.end {
        return None;
    }
    if let Some(sub) = hay.get(range.clone()) {
        match bm {
            ByteMatch::Exact(x) => sub.find(x as char).map(|i| range.start + i),
            ByteMatch::AsciiPair(lo, hi) => sub
                .as_bytes()
                .iter()
                .position(|&b| b == lo || b == hi)
                .map(|i| range.start + i),
        }
    } else {
        let slice = &hay.as_bytes()[range.clone()];
        match bm {
            ByteMatch::Exact(x) => slice.iter().position(|&b| b == x).map(|i| range.start + i),
            ByteMatch::AsciiPair(lo, hi) => slice
                .iter()
                .position(|&b| b == lo || b == hi)
                .map(|i| range.start + i),
        }
    }
}

impl RegexPrefilter {
    /// Returns `None` if no match can possibly start in `pos..to` (or `pos..=to` when `allow_end`),
    /// otherwise returns the search start position (`cand >= pos`, or `pos` if `!can_advance_pos`).
    #[inline]
    fn find_candidate_start(self, hay: &str, pos: usize, to: usize, can_advance_pos: bool) -> Option<usize> {
        let len = hay.len();
        match self {
            RegexPrefilter::None => Some(pos),
            RegexPrefilter::Leading { first, follow } => {
                // Any pattern with a required byte consumes >= 1 byte, so a match
                // cannot start at `hay.len()` even when `allow_end` is true; and when
                // `to < hay.len()`, BYOND requires `m.start() < to`.
                let search_end = to.min(len);
                let cand = find_byte_match(hay, pos..search_end, first)?;
                if let Some((min_gap, second)) = follow {
                    let after = cand.saturating_add(1).saturating_add(min_gap);
                    find_byte_match(hay, after..len, second)?;
                }
                Some(if can_advance_pos { cand } else { pos })
            }
            RegexPrefilter::Required(req) => {
                find_byte_match(hay, pos..len, req)?;
                Some(pos)
            }
        }
    }
}

#[inline]
fn ascii_byte_match(c: char, insensitive: bool) -> Option<ByteMatch> {
    if !c.is_ascii() || c == '\0' {
        return None;
    }
    let b = c as u8;
    if insensitive && b.is_ascii_alphabetic() {
        Some(ByteMatch::AsciiPair(b.to_ascii_lowercase(), b.to_ascii_uppercase()))
    } else {
        Some(ByteMatch::Exact(b))
    }
}

/// Skip a DM character class `[...]` (opening `[` already consumed). Returns `false` if unclosed.
fn skip_dm_class(it: &mut PatternChars) -> bool {
    let _ = it.next_if_eq(&'^');
    let _ = it.next_if_eq(&']');
    while let Some(c) = it.next() {
        match c {
            ']' => return true,
            '\\' => {
                if it.next().is_none() {
                    return false;
                }
            }
            _ => {}
        }
    }
    false
}

/// Skip a parenthesized group `(...)` (opening `(` already consumed).
/// Returns `Some((is_zero_width, is_flag_toggle, new_insensitive, min_inner_bytes))` or `None` if malformed/unsupported.
fn parse_dm_group(it: &mut PatternChars, cur_insensitive: bool) -> Option<(bool, bool, bool, usize)> {
    let mut is_zero_width = false;
    let mut is_flag_toggle = false;
    let mut new_insensitive = cur_insensitive;
    let mut inner_simple_dot_plus = false;

    if it.peek() == Some(&'?') {
        it.next();
        match it.peek().copied() {
            Some('=' | '!') => {
                it.next();
                is_zero_width = true;
            }
            Some('<') => {
                it.next();
                if matches!(it.peek(), Some('=' | '!')) {
                    it.next();
                    is_zero_width = true;
                }
            }
            Some(':') => {
                it.next();
            }
            Some(c) if c.is_ascii_alphabetic() || c == '-' => {
                // Inline flags: `(?i)` / `(?-i)` or scoped `(?i:...)`.
                let mut neg = false;
                let mut next_ins = cur_insensitive;
                while let Some(fc) = it.next_if(|c| c.is_ascii_alphabetic() || *c == '-') {
                    match fc {
                        '-' => neg = true,
                        'i' => next_ins = !neg,
                        _ => {}
                    }
                }
                match it.peek().copied() {
                    Some(')') => {
                        it.next();
                        is_zero_width = true;
                        is_flag_toggle = true;
                        new_insensitive = next_ins;
                        return Some((is_zero_width, is_flag_toggle, new_insensitive, 0));
                    }
                    Some(':') => {
                        it.next();
                    }
                    _ => return None,
                }
            }
            _ => return None,
        }
    } else {
        // Recognize the ultra-common `(.+?)` / `(.+)` capture group as guaranteed >= 1 byte.
        let mut probe = it.clone();
        if probe.next() == Some('.') && probe.next() == Some('+') {
            let _ = probe.next_if_eq(&'?');
            if probe.peek() == Some(&')') {
                inner_simple_dot_plus = true;
            }
        }
    }

    let mut depth = 1usize;
    while let Some(c) = it.next() {
        match c {
            '\\' => {
                it.next()?;
            }
            '[' => {
                if !skip_dm_class(it) {
                    return None;
                }
            }
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    let min_bytes = usize::from(!is_zero_width && inner_simple_dot_plus);
                    return Some((is_zero_width, is_flag_toggle, new_insensitive, min_bytes));
                }
            }
            _ => {}
        }
    }
    None
}

/// Peek and consume a quantifier immediately following an atom.
/// Returns the minimum repetition count (`0` means optional, `>= 1` means required).
fn consume_quantifier(it: &mut PatternChars) -> usize {
    match it.peek().copied() {
        Some('?') | Some('*') => {
            it.next();
            let _ = it.next_if(|c| matches!(*c, '?' | '+'));
            0
        }
        Some('+') => {
            it.next();
            let _ = it.next_if(|c| matches!(*c, '?' | '+'));
            1
        }
        Some('{') => {
            let mut probe = it.clone();
            probe.next(); // '{'
            let mut min_val: usize = 0;
            let mut saw_digit = false;
            while let Some(d) = probe.next_if(|c| c.is_ascii_digit()) {
                saw_digit = true;
                min_val = min_val.saturating_mul(10).saturating_add((d as u8 - b'0') as usize);
            }
            match probe.next() {
                Some('}') if saw_digit => {}
                Some(',') => {
                    let mut saw_max = false;
                    while probe.next_if(|c| c.is_ascii_digit()).is_some() {
                        saw_max = true;
                    }
                    if (!saw_digit && !saw_max) || probe.next() != Some('}') {
                        return 1;
                    }
                }
                _ => return 1,
            }
            let _ = probe.next_if(|c| matches!(*c, '?' | '+'));
            *it = probe;
            min_val
        }
        _ => 1,
    }
}

/// Extract a sound, conservative mandatory ASCII byte prefilter from a DM regex pattern.
pub(crate) fn extract_prefilter(pattern: &str, insensitive: bool) -> RegexPrefilter {
    let mut it = pattern.chars().peekable();
    let mut cur_ins = insensitive;
    let mut at_start = true;
    let mut leading: Option<ByteMatch> = None;
    let mut follow: Option<(usize, ByteMatch)> = None;
    let mut fallback_req: Option<ByteMatch> = None;
    let mut gap_since_leading: usize = 0;

    while let Some(c) = it.next() {
        let (is_zero_width, lit, atom_min_bytes): (bool, Option<ByteMatch>, usize) = match c {
            '|' => return RegexPrefilter::None,
            ')' => return RegexPrefilter::None,
            '^' | '$' => (true, None, 0),
            '.' => (false, None, 1),
            '[' => {
                if !skip_dm_class(&mut it) {
                    return RegexPrefilter::None;
                }
                (false, None, 1)
            }
            '(' => {
                let Some((zw, flag_toggle, next_ins, min_b)) = parse_dm_group(&mut it, cur_ins) else {
                    return RegexPrefilter::None;
                };
                if flag_toggle {
                    cur_ins = next_ins;
                }
                (zw, None, min_b)
            }
            '\\' => {
                let Some(n) = it.next() else {
                    return RegexPrefilter::None;
                };
                match n {
                    'A' | 'Z' | 'b' | 'B' => (true, None, 0),
                    '1'..='9' => (false, None, 0),
                    'w' | 'W' | 'd' | 'D' | 'l' | 'L' | 's' | 'S' => (false, None, 1),
                    'n' => (false, Some(ByteMatch::Exact(b'\n')), 1),
                    'r' => (false, Some(ByteMatch::Exact(b'\r')), 1),
                    't' => (false, Some(ByteMatch::Exact(b'\t')), 1),
                    'x' | 'u' | 'U' => {
                        if it.peek().is_some_and(char::is_ascii_hexdigit) {
                            let Some(ch) = hex_escape(&mut it, n) else {
                                return RegexPrefilter::None;
                            };
                            (false, ascii_byte_match(ch, cur_ins), 1)
                        } else {
                            return RegexPrefilter::None;
                        }
                    }
                    other => (false, ascii_byte_match(other, cur_ins), 1),
                }
            }
            other => (false, ascii_byte_match(other, cur_ins), 1),
        };

        let min_rep = consume_quantifier(&mut it);
        if is_zero_width {
            continue;
        }
        if min_rep == 0 {
            at_start = false;
            continue;
        }

        if at_start {
            if let Some(bm) = lit {
                leading = Some(bm);
                gap_since_leading = min_rep.saturating_sub(1);
                if min_rep >= 2 && follow.is_none() {
                    follow = Some((0, bm));
                }
            }
            at_start = false;
        } else if leading.is_some() {
            if follow.is_none() {
                if let Some(bm) = lit {
                    follow = Some((gap_since_leading, bm));
                } else {
                    gap_since_leading = gap_since_leading.saturating_add(atom_min_bytes.saturating_mul(min_rep));
                }
            }
        } else if fallback_req.is_none() {
            if let Some(bm) = lit {
                fallback_req = Some(bm);
            }
        }
    }

    if let Some(first) = leading {
        RegexPrefilter::Leading { first, follow }
    } else if let Some(req) = fallback_req {
        RegexPrefilter::Required(req)
    } else {
        RegexPrefilter::None
    }
}

enum RepSeg<'a> {
    Lit(&'a [u8]),
    Dollar,
    Group(usize),
    Whole,
    Prefix,
    Suffix,
}

enum ParsedReplacement<'a> {
    Plain(&'a [u8]),
    Expanded {
        segs: smallvec::SmallVec<[RepSeg<'a>; 6]>,
        needs_captures: bool,
    },
}

fn parse_replacement<'a>(rep: &'a str) -> ParsedReplacement<'a> {
    let bytes = rep.as_bytes();
    let Some(first_dollar) = rep.find('$') else {
        return ParsedReplacement::Plain(bytes);
    };
    let mut segs = smallvec::SmallVec::new();
    let mut needs_captures = false;
    let mut lit_start = 0;
    let mut i = first_dollar;
    while i < bytes.len() {
        if bytes[i] != b'$' {
            i += 1;
            continue;
        }
        if i > lit_start {
            segs.push(RepSeg::Lit(&bytes[lit_start..i]));
        }
        match bytes.get(i + 1).copied() {
            Some(b'0') | Some(b'&') => {
                segs.push(RepSeg::Whole);
                i += 2;
                lit_start = i;
            }
            Some(n @ b'1'..=b'9') => {
                needs_captures = true;
                segs.push(RepSeg::Group((n - b'0') as usize));
                i += 2;
                lit_start = i;
            }
            Some(b'`') => {
                segs.push(RepSeg::Prefix);
                i += 2;
                lit_start = i;
            }
            Some(b'\'') => {
                segs.push(RepSeg::Suffix);
                i += 2;
                lit_start = i;
            }
            Some(b'$') => {
                segs.push(RepSeg::Dollar);
                i += 2;
                lit_start = i;
            }
            None => {
                segs.push(RepSeg::Dollar);
                i += 1;
                lit_start = i;
            }
            Some(_) => {
                // Unknown `$X` stays verbatim; keep `$X` inside the next literal slice.
                lit_start = i;
                i += 2;
            }
        }
    }
    if lit_start < bytes.len() {
        segs.push(RepSeg::Lit(&bytes[lit_start..]));
    }
    ParsedReplacement::Expanded { segs, needs_captures }
}

/// Convert DM's one-based, possibly relative regex bounds to byte offsets.
pub(crate) fn regex_bounds(hay: &str, start: f32, end: f32, chars: bool) -> Option<(usize, usize, bool)> {
    if start == 1.0 && end == 0.0 {
        return Some((0, hay.len(), true));
    }
    let chars = chars && !hay.is_ascii();
    if chars && start >= 1.0 && end == 0.0 {
        let start_i = start as i64;
        if start_i == 1 {
            return Some((0, hay.len(), true));
        }
        let target_idx = (start_i - 1) as usize;
        let mut count = 0usize;
        for (byte_idx, _) in hay.char_indices() {
            if count == target_idx {
                return Some((byte_idx, hay.len(), true));
            }
            count += 1;
        }
        if start_i > count as i64 + 1 {
            return None;
        }
        return Some((hay.len(), hay.len(), true));
    }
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
                Ok(re) => {
                    let has_captures = re.captures_len() > 1;
                    let prefilter = extract_prefilter(pattern, mode & 1 != 0);
                    std::rc::Rc::new(CompiledRegex { re, prefilter, has_captures })
                }
                Err(e) => return err(format!("bad regex {pattern:?}: {e}")),
            };
            // Bound retention for games which generate patterns from dynamic input.
            if pattern.len() <= 4096 {
                if programs.len() >= 512 { programs.clear(); }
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
        enum FindHit {
            Match(Range<usize>),
            Captures(Range<usize>, Vec<Option<Range<usize>>>),
        }
        let found: Option<FindHit> = match regex_bounds(hay, start, end, chars) {
            Some((from, to, allow_end)) if from <= to => {
                if let Some(search_pos) = st.re.prefilter.find_candidate_start(hay, from, to, hay.is_char_boundary(from)) {
                    if !st.re.has_captures {
                        st.re.re.find_from_pos(subject.at(search_pos), search_pos).ok().flatten().and_then(|m| {
                            let idx = m.start();
                            (idx < to || (allow_end && idx == to)).then(|| FindHit::Match(m.range()))
                        })
                    } else {
                        st.re.re.captures_from_pos(subject.at(search_pos), search_pos).ok().flatten().and_then(|c| {
                            let m = c.get(0).unwrap();
                            let idx = m.start();
                            (idx < to || (allow_end && idx == to)).then(|| {
                                let groups = (1..c.len())
                                    .map(|i| c.get(i).filter(|g| !g.as_str().is_empty()).map(|g| g.range()))
                                    .collect();
                                FindHit::Captures(m.range(), groups)
                            })
                        })
                    }
                } else {
                    None
                }
            }
            _ => None,
        };
        let o = self.obj_mut(id).unwrap();
        if global && !same_text {
            o.vars.insert_sym(sym::STAT_NAME, Value::Text(Text::plain_rc(hay_rc.clone())));
        }
        match found {
            Some(hit) => {
                let (m_range, group) = match hit {
                    FindHit::Match(r) => (r, Value::Null),
                    FindHit::Captures(r, gs) => {
                        // Find exposes zero-width captures as null. The whole match
                        // and the arguments to replacement callbacks keep empty text.
                        let groups: Vec<Value> = gs.into_iter().map(|g| {
                            g.map(|gr| Value::Text(Text::from_dm_bytes(&hay.as_bytes()[gr]))).unwrap_or(Value::Null)
                        }).collect();
                        let group = if groups.is_empty() { Value::Null } else { Value::list(groups) };
                        (r, group)
                    }
                };
                o.vars.insert_sym(sym::MATCH, Value::Text(Text::from_dm_bytes(&hay.as_bytes()[m_range.clone()])));
                let old = o.vars.insert_sym(sym::GROUP, group.clone());
                self.gc_retain(&group);
                if let Some(old) = old {
                    self.gc_release(&old);
                }
                let o = self.obj_mut(id).unwrap();
                let index = if chars { hay[..m_range.start].chars().count() } else { m_range.start };
                o.vars.insert_sym(sym::INDEX, Value::Num((index + 1) as f32));
                if global {
                    let finish = if chars { hay[..m_range.end].chars().count() } else { m_range.end };
                    let next = if m_range.end == m_range.start { finish + 2 } else { finish + 1 };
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
        let compiled = st.re.clone();
        let global = st.global;
        // A zero-width pattern can match null just like an empty haystack.
        // A failed search, however, returns the original null value.
        let keep_null = matches!(input, Value::Null);
        let hay_owned: Option<std::rc::Rc<str>>;
        let hay: &str = match input {
            Value::Text(t) => {
                hay_owned = None;
                t.as_str()
            }
            Value::Null => {
                hay_owned = None;
                ""
            }
            other => {
                let rc = self.flat(other);
                hay_owned = Some(rc);
                hay_owned.as_deref().unwrap()
            }
        };
        let return_unmodified = || -> RtResult<Value> {
            if keep_null {
                return Ok(Value::Null);
            }
            if let Value::Text(t) = input {
                if !t.is_rich() {
                    return Ok(Value::Text(t.clone()));
                }
                return Ok(Value::Text(Text::plain_rc(t.flat())));
            }
            if let Some(ref rc) = hay_owned {
                return Ok(Value::Text(Text::plain_rc(rc.clone())));
            }
            Ok(Value::str(hay))
        };
        let Some((from, to, allow_end)) = regex_bounds(hay, start, end, chars) else {
            return return_unmodified();
        };
        // Fast prefilter rejection before allocating replacement state or invoking fancy_regex.
        let Some(first_pos) = compiled.prefilter.find_candidate_start(hay, from, to, hay.is_char_boundary(from)) else {
            return return_unmodified();
        };

        let rep_is_proc = matches!(rep, Value::ProcRef(_));
        let rep_owned = if !rep_is_proc && !matches!(rep, Value::Text(_) | Value::Null) {
            Some(self.flat(rep))
        } else {
            None
        };
        let parsed_rep = if rep_is_proc {
            None
        } else {
            let rep_str: &str = match rep {
                Value::Text(t) => t.as_str(),
                Value::Null => "",
                _ => rep_owned.as_deref().unwrap(),
            };
            Some(parse_replacement(rep_str))
        };
        let needs_captures = rep_is_proc
            || matches!(parsed_rep, Some(ParsedReplacement::Expanded { needs_captures: true, .. }));

        let mut subject = RegexSubject::new(hay);
        let bytes = hay.as_bytes();
        let mut out: Vec<u8> = Vec::new();
        let mut last = 0;
        let mut pos = first_pos;
        let mut found = false;
        let mut matched = None;
        while pos < to || (allow_end && pos == to) {
            if pos != first_pos {
                let Some(next_pos) = compiled.prefilter.find_candidate_start(hay, pos, to, hay.is_char_boundary(pos)) else {
                    break;
                };
                pos = next_pos;
            }
            if !needs_captures {
                let Ok(Some(m)) = compiled.re.find_from_pos(subject.at(pos), pos) else { break };
                // End bounds the start of a match; the match may extend past it.
                if m.start() > to || (m.start() == to && !allow_end) { break; }
                if !found {
                    out.reserve(bytes.len().saturating_add(32));
                    found = true;
                }
                out.extend_from_slice(&bytes[last..m.start()]);
                let replacement_start = out.len();
                match parsed_rep.as_ref().unwrap() {
                    ParsedReplacement::Plain(lit) => out.extend_from_slice(lit),
                    ParsedReplacement::Expanded { segs, .. } => {
                        for seg in segs {
                            match *seg {
                                RepSeg::Lit(s) => out.extend_from_slice(s),
                                RepSeg::Dollar => out.push(b'$'),
                                RepSeg::Whole => out.extend_from_slice(&bytes[m.range()]),
                                RepSeg::Prefix => out.extend_from_slice(&bytes[..m.start()]),
                                RepSeg::Suffix => out.extend_from_slice(&bytes[m.end()..]),
                                RepSeg::Group(_) => {}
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
            } else {
                let Ok(Some(c)) = compiled.re.captures_from_pos(subject.at(pos), pos) else { break };
                let m = c.get(0).unwrap();
                // End bounds the start of a match; the match may extend past it.
                if m.start() > to || (m.start() == to && !allow_end) { break; }
                if !found {
                    out.reserve(bytes.len().saturating_add(32));
                    found = true;
                }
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
                    _ => {
                        if let Some(ParsedReplacement::Expanded { segs, .. }) = parsed_rep.as_ref() {
                            for seg in segs {
                                match *seg {
                                    RepSeg::Lit(s) => out.extend_from_slice(s),
                                    RepSeg::Dollar => out.push(b'$'),
                                    RepSeg::Group(i) => out.extend_from_slice(group(i).unwrap_or_default()),
                                    RepSeg::Whole => out.extend_from_slice(&bytes[m.range()]),
                                    RepSeg::Prefix => out.extend_from_slice(&bytes[..m.start()]),
                                    RepSeg::Suffix => out.extend_from_slice(&bytes[m.end()..]),
                                }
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
        }
        if !found {
            return return_unmodified();
        }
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
            let Some(next_pos) = st.re.prefilter.find_candidate_start(hay, pos, to, hay.is_char_boundary(pos)) else {
                break;
            };
            pos = next_pos;
            let Ok(Some(c)) = st.re.re.captures_from_pos(subject.at(pos), pos) else { break };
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
                let hay = self.flat(args.first().unwrap_or(&Value::Null));
                let start = match args.get(1) { Some(Value::Num(n)) => Some(*n), _ => None };
                self.regex_find_rc(id, &hay, start, num(args, 2, 0.0), name == "Find_char")?
            }
            ("/regex", "Replace") | ("/regex", "Replace_char") => {
                let start = match args.get(2) { Some(Value::Num(n)) => *n, _ => 1.0 };
                let input = args.first().unwrap_or(&Value::Null);
                let rep = args.get(1).unwrap_or(&Value::Null);
                self.regex_replace(id, input, rep, usr, start, num(args, 3, 0.0), name == "Replace_char")?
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
    use super::*;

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

    #[test]
    fn prefilter_extracts_emphasis_and_stays_conservative() {
        // TG13 ENCODE_HTML_EMPHASIS patterns all start with a negative lookbehind + literal delimiter.
        for delim in ['|', '+', '_', '^'] {
            let pat = format!(r"(?<!\\)\{delim}(.+?)(?<!\\)\{delim}");
            let pf = extract_prefilter(&pat, false);
            assert_eq!(
                pf,
                RegexPrefilter::Leading {
                    first: ByteMatch::Exact(delim as u8),
                    follow: Some((1, ByteMatch::Exact(delim as u8))),
                },
                "expected leading+follow prefilter for {pat}"
            );
            assert_eq!(pf.find_candidate_start("plain chat message 你好", 0, 25, true), None);
            assert_eq!(pf.find_candidate_start(&format!("only one {delim} here"), 0, 15, true), None);
            assert_eq!(pf.find_candidate_start(&format!("empty {delim}{delim} here"), 0, 13, true), None);
            let good = format!("hi {delim}ok{delim}!");
            assert_eq!(pf.find_candidate_start(&good, 0, good.len(), true), Some(3));
        }

        // Unescape pattern `\\(\_|\+|\||\^)` leads with backslash.
        assert_eq!(
            extract_prefilter(r"\\(\_|\+|\||\^)", false),
            RegexPrefilter::Leading {
                first: ByteMatch::Exact(b'\\'),
                follow: None,
            }
        );

        // Case-insensitive flag produces AsciiPair (for both 'h' and follow 'e').
        assert_eq!(
            extract_prefilter("hello", true),
            RegexPrefilter::Leading {
                first: ByteMatch::AsciiPair(b'h', b'H'),
                follow: Some((0, ByteMatch::AsciiPair(b'e', b'E'))),
            }
        );

        // Top-level alternation and all-optional patterns stay conservative (None);
        // optional prefix followed by required literal extracts `Required(literal)`.
        assert_eq!(extract_prefilter("foo|bar", false), RegexPrefilter::None);
        assert_eq!(extract_prefilter("a?", false), RegexPrefilter::None);
        assert_eq!(extract_prefilter("a*", false), RegexPrefilter::None);
        assert_eq!(extract_prefilter("a{0,3}", false), RegexPrefilter::None);
        assert_eq!(extract_prefilter("a{,3}", false), RegexPrefilter::None);
        assert_eq!(extract_prefilter("a?b", false), RegexPrefilter::Required(ByteMatch::Exact(b'b')));
        assert_eq!(extract_prefilter("a*b", false), RegexPrefilter::Required(ByteMatch::Exact(b'b')));
        assert_eq!(extract_prefilter("a{0,3}b", false), RegexPrefilter::Required(ByteMatch::Exact(b'b')));
        assert_eq!(extract_prefilter("a{,3}b", false), RegexPrefilter::Required(ByteMatch::Exact(b'b')));
    }

    #[test]
    fn regex_optimized_replace_find_and_zero_copy_parity() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("regex_fastpath.dme");
        std::fs::write(
            &dme,
            r#"
var/global/regex/r_pipe
var/global/regex/r_plus
var/global/regex/r_under
var/global/regex/r_caret
var/global/regex/r_unesc

/proc/apply_emph(msg)
	msg = r_pipe.Replace_char(msg, "<i>$1</i>")
	msg = r_plus.Replace_char(msg, "<b>$1</b>")
	msg = r_under.Replace_char(msg, "<u>$1</u>")
	msg = r_caret.Replace_char(msg, "<sup>$1</sup>")
	msg = r_unesc.Replace_char(msg, "$1")
	return msg

/world/New()
	r_pipe = regex("(?<!\\\\)\\|(.+?)(?<!\\\\)\\|", "g")
	r_plus = regex("(?<!\\\\)\\+(.+?)(?<!\\\\)\\+", "g")
	r_under = regex("(?<!\\\\)\\_(.+?)(?<!\\\\)\\_", "g")
	r_caret = regex("(?<!\\\\)\\^(.+?)(?<!\\\\)\\^", "g")
	r_unesc = regex("\\\\(\\_|\\+|\\||\\^)", "g")

	// 1. Plain & CJK non-matching + escaped + mixed emphasis
	world.log << apply_emph("Hello station 你好空间站")
	world.log << apply_emph("\\|not italic\\| and |real| +bold+ _under_ ^sup^ 你|好|")
	world.log << apply_emph("\\|escaped\\| \\+plus\\+")

	// 2. Backreference & special replacement tokens ($0, $1, $&, $`, $', $$, $x)
	var/regex/r_dup = regex("(\\w+)\\s+\\1", "g")
	world.log << r_dup.Replace("the the cat cat", "<$1:$0:$$:$x>")
	var/regex/r_tok = regex("b", "g")
	world.log << r_tok.Replace("abc", "($`:$&:$')")

	// 3. Global Find_char state vars (index, next, match, group) + non-global Replace (index, next)
	var/regex/r_ng = regex("(你好)(世界)", "g")
	var/found = r_ng.Find_char("前你好世界后")
	world.log << "[found]|[r_ng.index]|[r_ng.next]|[r_ng.match]|[r_ng.group[1]]|[r_ng.group[2]]"
	var/regex/r_rep_ng = regex("world")
	var/rep_out = r_rep_ng.Replace("hello world world", "DM")
	world.log << "[rep_out]|[r_rep_ng.index]|[r_rep_ng.next]"

	// 4. Partial start/end bounds where match starts before end and extends past end
	var/regex/r_span = regex("bcd")
	world.log << "[r_span.Find("abcde", 2, 4)]|[r_span.Replace("abcde", "X", 2, 4)]"

	// 5. Empty pattern on null and non-empty
	var/regex/r_empty = regex("", "g")
	world.log << "[r_empty.Replace(null, "Z")]|[r_empty.Replace("ab", "-")]"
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
                    "Hello station 你好空间站",
                    "|not italic| and <i>real</i> <b>bold</b> <u>under</u> <sup>sup</sup> 你<i>好</i>",
                    "|escaped| +plus+",
                    "<the:the the:$:$x> <cat:cat cat:$:$x>",
                    "a(a:b:c)c",
                    "2|2|6|你好世界|你好|世界",
                    "hello DM world|7|9",
                    "2|aXe",
                    "Z|-a-b-",
                ],
                "vm_enabled={vm_enabled}"
            );
        }

        // Verify zero-copy Text node preservation on non-matching Replace_char.
        let dme_zc = dir.path().join("regex_zerocopy.dme");
        std::fs::write(
            &dme_zc,
            r#"
var/global/regex/r_pipe
/world/New()
	r_pipe = regex("(?<!\\\\)\\|(.+?)(?<!\\\\)\\|", "g")
"#,
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme_zc, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let sym = vm.intern("r_pipe");
        let r_val = vm.get_global_sym(sym).unwrap().unwrap();
        let r_id = r_val.as_ref().unwrap();
        let orig = Text::plain("No emphasis markers here 你好");
        let out = vm
            .regex_method(
                "/regex",
                r_id,
                "Replace_char",
                &[Value::Text(orig.clone()), Value::str("<i>$1</i>")],
                Value::Null,
            )
            .unwrap()
            .unwrap();
        match out {
            Value::Text(ref t) => assert!(t.same_node(&orig), "non-matching Replace_char must return zero-copy Text clone"),
            other => panic!("expected Text, got {other:?}"),
        }
    }

}
