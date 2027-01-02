use std::borrow::Cow;
use std::cmp::Ordering;
use std::ops::Range;

use crate::interp::*;
use crate::text::{self, Text};
use crate::value::*;
use dm::bits;
use super::util::{arg, num};

fn text_arg<'a>(vm: &Vm, value: Option<&'a Value>) -> Cow<'a, Text> {
    match value {
        Some(Value::Text(text)) => Cow::Borrowed(text),
        Some(value) => Cow::Owned(vm.to_text(value)),
        None => Cow::Owned(Text::plain("")),
    }
}

fn text_only(value: &Value) -> &str {
    match value {
        Value::Text(text) => text.as_str(),
        _ => "",
    }
}

#[inline]
fn indexed_text_only(value: &Value) -> Cow<'_, str> {
    match value {
        Value::Text(text) => text.indexed_text(),
        _ => Cow::Borrowed(""),
    }
}

#[inline]
fn restore_markers_if(s: &str, restore: bool) -> Value {
    if !restore || !s.as_bytes().contains(&0) {
        return Value::str(s);
    }
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0 {
            if let Some(&next) = bytes.get(i + 1) {
                if next == 0x15 {
                    out.push(text::PROPER);
                    i += 2;
                    continue;
                } else if next == 0x16 {
                    out.push(text::IMPROPER);
                    i += 2;
                    continue;
                }
            }
        }
        let c = s[i..].chars().next().unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    Value::str(&out)
}

// Valid 0xff formatting pairs still use the one-byte-per-position
// path. A lone escape or a multibyte character selects the UTF-8 path.
fn needs_char_offsets(input: &str) -> bool {
    if !input.is_ascii() { return true; }
    let mut bytes = input.bytes();
    while let Some(b) = bytes.next() {
        if b == text::LEGACY_ESCAPE as u8 && !matches!(bytes.next(), Some(0..=45)) {
            return true;
        }
    }
    false
}

/// text2ascii treats zero as one and counts negative positions from the
/// end. A byte inside a UTF-8 character decodes as U+FFFD on 516.1689.
fn text_code(value: Option<&Value>, pos: i64, char_index: bool) -> u32 {
    let Some(Value::Text(text)) = value else { return 0 };
    let input = text.indexed_text();
    let replacement = char::REPLACEMENT_CHARACTER;
    let code = if char_index {
        let mut chars = input.chars();
        match pos {
            ..0 => chars.nth_back((pos.unsigned_abs() - 1) as usize),
            0 | 1 => chars.next(),
            // The UTF-8 path reports zero at the end, but a position
            // strictly beyond that wraps to the first character.
            p if chars.nth((p - 2) as usize).is_some() => chars.next(),
            _ if needs_char_offsets(&input) => input.chars().next(),
            _ => None,
        }
    } else {
        let i = if pos < 0 { input.len() as i64 + pos } else { (pos - 1).max(0) };
        if i < 0 || i >= input.len() as i64 { return 0; }
        match input.get(i as usize..) {
            Some(tail) => tail.chars().next(),
            None => Some(replacement),
        }
    };
    match code {
        None => 0,
        Some(text::LEGACY_ESCAPE) => replacement as u32,
        Some(ch) => ch as u32,
    }
}

/// Convert BYOND's 1-based offsets, with zero at the end, to slice bounds.
fn text_bounds(len: usize, start: f32, end: f32) -> Range<usize> {
    let offset = |n: f32| {
        let n = n as i64;
        let n = if n <= 0 { n + len as i64 + 1 } else { n };
        (n.max(1) - 1) as usize
    };
    offset(start)..offset(end).min(len)
}

fn char_offset(s: &str, index: usize) -> usize {
    s.char_indices().nth(index).map_or(s.len(), |(i, _)| i)
}

fn span_text(hay: &str, needles: &str, start: f32, chars: bool, matching: bool) -> usize {
    let len = if chars { hay.chars().count() } else { hay.len() };
    let start = text_bounds(len, start, 0.0).start.min(len);
    let start = if chars { char_offset(hay, start) } else { start };
    let boundary = hay.ceil_char_boundary(start);
    // A byte index inside a character exposes the remaining continuation bytes
    // as nonmatches before the next complete character.
    if start != boundary && matching {
        return 0;
    }
    let bytes = boundary - start + hay[boundary..].chars()
        .take_while(|c| needles.contains(*c) == matching)
        .map(char::len_utf8)
        .sum::<usize>();
    // BYOND converts the byte count to a character count from the original
    // string's beginning, including a partially covered character.
    if chars { hay[..hay.ceil_char_boundary(bytes)].chars().count() } else { bytes }
}

fn splice_text(hay: &str, start: f32, end: f32, insert: &str, chars: bool, restore_markers: bool) -> RtResult<Value> {
    let chars = chars && !hay.is_ascii();
    let len = if chars { hay.chars().count() } else { hay.len() };
    let range = text_bounds(len, start, end);
    let from = range.start.min(len);
    let mut to = range.end;
    if from > to {
        if chars && start as i64 > 0 && end as i64 > 1 {
            // BYOND's forward character scan reaches the end for a reversed
            // pair of positive indexes in a multibyte string.
            to = len;
        } else {
            return err("bad text or out of bounds");
        }
    }
    if from == to && insert.is_empty() {
        return Ok(restore_markers_if(hay, restore_markers));
    }
    let (from, to) = if chars {
        (char_offset(hay, from), char_offset(hay, to))
    } else {
        (from, to)
    };
    let left = hay.floor_char_boundary(from);
    let right = hay.ceil_char_boundary(to);
    let mut result = String::with_capacity(left + insert.len() + hay.len() - right);
    result.push_str(&hay[..left]);
    if left != from {
        result.push('\u{fffd}');
    }
    result.push_str(insert);
    if right != to {
        result.push('\u{fffd}');
    }
    result.push_str(&hay[right..]);
    Ok(restore_markers_if(&result, restore_markers))
}

fn number_exponent(text: &str) -> Option<(i32, usize)> {
    let sign = usize::from(text.starts_with(['+', '-']));
    let count = text[sign..].bytes().take_while(u8::is_ascii_digit).count();
    let end = sign + count;
    (count != 0).then(|| (text[..end].parse().unwrap_or(if text.starts_with('-') { i32::MIN } else { i32::MAX }), end))
}

fn parse_text_number(text: &str, radix: u32) -> Option<f32> {
    let text = text.trim_start_matches(|c: char| c.is_ascii_whitespace());
    let sign = usize::from(text.starts_with(['+', '-']));
    let body = &text[sign..];
    let hex = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X"));
    if radix == 10 && hex.is_none() {
        let integer = body.bytes().take_while(u8::is_ascii_digit).count();
        let mut end = integer;
        if let Some(fraction) = body[end..].strip_prefix('.') {
            let digits = fraction.bytes().take_while(u8::is_ascii_digit).count();
            if integer == 0 && digits == 0 { return None; }
            end += 1 + digits;
        } else if integer == 0 {
            return None;
        }
        if let Some(exponent) = body[end..].strip_prefix(['e', 'E']) {
            if let Some((_, len)) = number_exponent(exponent) {
                end += 1 + len;
            }
        }
        let parsed = text[..sign + end].parse::<f32>().ok()?;
        return parsed.is_finite().then_some(parsed);
    }

    let hex_float = radix == 10;
    let base = if hex_float { 16 } else { radix };
    let prefixed = hex.filter(|s| hex_float || (base == 16 && s.starts_with(|c: char| c.is_ascii_hexdigit())));
    let body = prefixed.unwrap_or(body);
    let mut end = 0;
    let (mut whole, mut decimal) = (0u32, 0.0f64);
    for c in body.chars() {
        let Some(digit) = c.to_digit(base) else { break };
        end += 1;
        if hex_float {
            decimal = decimal * base as f64 + digit as f64;
        } else {
            whole = whole.saturating_mul(base).saturating_add(digit);
        }
    }
    if end == 0 && !hex_float { return None; }
    let mut value = if hex_float { decimal } else { whole as f64 };
    if let Some(fraction) = body[end..].strip_prefix('.') {
        end += 1;
        let mut place = 1.0 / base as f64;
        for c in fraction.chars() {
            let Some(digit) = c.to_digit(base) else { break };
            end += 1;
            value += place * digit as f64;
            place /= base as f64;
        }
    }
    let marker = if hex_float { ['p', 'P'] } else { ['e', 'E'] };
    if let Some((exponent, _)) = body[end..].strip_prefix(marker).and_then(number_exponent) {
        let exponent_base = if hex_float { 2.0 } else { base as f64 };
        value *= exponent_base.powi(exponent);
    }
    let value = if text.starts_with('-') { -value } else { value } as f32;
    (!hex_float || value.is_finite()).then_some(value)
}

fn copy_slice(s: &str, start: f32, end: f32, chars: bool) -> Cow<'_, str> {
    if chars && !s.is_ascii() {
        // Fast path: positive 1-based bounds (e.g. `copytext_char(msg, 1, MAX_MESSAGE_LEN)`).
        // Since `s.chars().count() <= s.len()`, when `s.len() < end` and `start == 1`, the whole string fits.
        let start_i = start as i64;
        let end_i = end as i64;
        if start_i >= 1 && (end_i == 0 || end_i >= 1) {
            if start_i == 1 && (end_i == 0 || s.len() < end_i as usize) {
                return Cow::Borrowed(s);
            }
            let from_idx = (start_i - 1) as usize;
            let to_idx = if end_i == 0 { usize::MAX } else { (end_i - 1) as usize };
            if from_idx >= to_idx {
                return Cow::Borrowed("");
            }
            let mut from_byte = None;
            let mut to_byte = s.len();
            let mut count = 0usize;
            for (b, _) in s.char_indices() {
                if count == from_idx {
                    from_byte = Some(b);
                    if to_idx == usize::MAX {
                        break;
                    }
                }
                if count == to_idx {
                    to_byte = b;
                    break;
                }
                count += 1;
            }
            return match from_byte {
                Some(fb) if fb <= to_byte => Cow::Borrowed(&s[fb..to_byte]),
                _ => Cow::Borrowed(""),
            };
        }
        let char_len = s.chars().count();
        let indices = text_bounds(char_len, start, end);
        if indices.start >= indices.end {
            return Cow::Borrowed("");
        }
        if indices.start == 0 && indices.end == char_len {
            return Cow::Borrowed(s);
        }
        let from = char_offset(s, indices.start);
        let to = if indices.end == char_len { s.len() } else { char_offset(s, indices.end) };
        return Cow::Borrowed(&s[from..to]);
    }
    let bounds = text_bounds(s.len(), start, end);
    if bounds.start == 0 && bounds.end == s.len() {
        return Cow::Borrowed(s);
    }
    // BYOND can return partial UTF-8 bytes. Keep the existing lossy conversion
    // for those slices while borrowing slices that are already valid text.
    match s.as_bytes().get(bounds) {
        Some(bytes) => String::from_utf8_lossy(bytes),
        None => Cow::Borrowed(""),
    }
}

struct AsciiCaseMatches<'a> {
    hay: &'a [u8],
    tail: &'a [u8],
    first_lo: u8,
    first_hi: u8,
    front: usize,
    back: usize,
}

impl<'a> Iterator for AsciiCaseMatches<'a> {
    type Item = usize;

    #[inline]
    fn next(&mut self) -> Option<usize> {
        let hay = self.hay;
        let tail = self.tail;
        let lo = self.first_lo;
        let hi = self.first_hi;
        let mut i = self.front;
        let end = self.back;
        while i < end {
            let b = hay[i];
            if (b == lo || b == hi) && hay[i + 1..i + 1 + tail.len()].eq_ignore_ascii_case(tail) {
                self.front = i + 1;
                return Some(i);
            }
            i += 1;
        }
        self.front = end;
        None
    }
}

impl<'a> DoubleEndedIterator for AsciiCaseMatches<'a> {
    #[inline]
    fn next_back(&mut self) -> Option<usize> {
        let hay = self.hay;
        let tail = self.tail;
        let lo = self.first_lo;
        let hi = self.first_hi;
        let start = self.front;
        let mut i = self.back;
        while i > start {
            i -= 1;
            let b = hay[i];
            if (b == lo || b == hi) && hay[i + 1..i + 1 + tail.len()].eq_ignore_ascii_case(tail) {
                self.back = i;
                return Some(i);
            }
        }
        self.back = start;
        None
    }
}

#[inline]
fn ascii_case_matches<'a>(hay: &'a [u8], needle: &'a [u8]) -> impl DoubleEndedIterator<Item = usize> + 'a {
    let first_lo = needle[0].to_ascii_lowercase();
    let first_hi = needle[0].to_ascii_uppercase();
    let back = hay.len().saturating_sub(needle.len() - 1);
    AsciiCaseMatches { hay, tail: &needle[1..], first_lo, first_hi, front: 0, back }
}

/// Match Unicode characters at their original UTF-8 offsets. Forward search
/// folds lowercase per character, including when a fold changes its byte width.
fn unicode_match(hay: &str, needle: &str) -> Option<usize> {
    let mut chars = hay.chars();
    let mut bytes = 0;
    for expected in needle.chars() {
        let actual = chars.next()?;
        if actual != expected && text::simple_lowercase(actual) != text::simple_lowercase(expected) {
            return None;
        }
        bytes += actual.len_utf8();
    }
    Some(bytes)
}

fn find_text(hay: &str, needle: &str, start: f32, end: f32, chars: bool, case_sensitive: bool) -> usize {
    let hay_ascii = hay.is_ascii();
    let char_positions = chars && !hay_ascii;
    let (from, to) = if start == 1.0 && end == 0.0 {
        if needle.is_empty() {
            return 1;
        }
        (0, hay.len())
    } else {
        let len = if char_positions { hay.chars().count() } else { hay.len() };
        let bounds = text_bounds(len, start, end);
        if bounds.start > bounds.end {
            return 0;
        }
        if needle.is_empty() {
            return bounds.start + 1;
        }
        if char_positions {
            (char_offset(hay, bounds.start), char_offset(hay, bounds.end))
        } else {
            (hay.ceil_char_boundary(bounds.start), hay.floor_char_boundary(bounds.end))
        }
    };
    let Some(span) = hay.get(from..to) else { return 0 };
    // Only U+0130 ('İ' -> 'i') and U+212A ('K' -> 'k') have non-ASCII uppercase code points
    // whose `simple_lowercase` is ASCII; any ASCII needle without i/I/k/K can use byte-level
    // `ascii_case_matches` even on CJK/UTF-8 haystacks.
    let ascii_needle_safe = needle.is_ascii()
        && (hay_ascii || !needle.bytes().any(|b| matches!(b, b'i' | b'I' | b'k' | b'K')));
    let relative = if case_sensitive {
        span.find(needle)
    } else if ascii_needle_safe {
        ascii_case_matches(span.as_bytes(), needle.as_bytes()).next()
    } else {
        span.char_indices().find_map(|(i, _)| unicode_match(&span[i..], needle).map(|_| i))
    };
    relative.map_or(0, |index| {
        let byte = from + index;
        if char_positions { hay[..byte].chars().count() + 1 } else { byte + 1 }
    })
}

fn caseless_cmp(left: &str, right: &str) -> Ordering {
    // BYOND orders punctuation relative to the uppercase form of letters.
    if left.is_ascii() && right.is_ascii() {
        left.bytes().map(|b| b.to_ascii_uppercase()).cmp(right.bytes().map(|b| b.to_ascii_uppercase()))
    } else {
        left.chars().map(text::simple_uppercase).cmp(right.chars().map(text::simple_uppercase))
    }
}

fn caseless_eq(left: &str, right: &str) -> bool {
    if left.is_ascii() && right.is_ascii() {
        left.eq_ignore_ascii_case(right)
    } else {
        caseless_cmp(left, right) == Ordering::Equal
    }
}

fn change_case(input: &Text, upper: bool) -> Text {
    let s = input.as_str();
    if s.is_ascii() {
        let changes = if upper { u8::is_ascii_lowercase } else { u8::is_ascii_uppercase };
        if !s.as_bytes().iter().any(changes) {
            return input.clone();
        }
        let mapped = if upper { s.to_ascii_uppercase() } else { s.to_ascii_lowercase() };
        return Text::plain(&mapped);
    }
    // Match the Unicode conversion used by the bytecode VM.
    let mapped = if upper { s.to_uppercase() } else { s.to_lowercase() };
    Text::plain(&mapped)
}

fn push_replacement(out: &mut String, found: &str, replacement: &str, adjust_case: bool) {
    if !adjust_case {
        out.push_str(replacement);
        return;
    }
    // Only the first two characters of the match decide.
    let upper = if found.is_ascii() { |c: char| c.to_ascii_uppercase() } else { text::simple_uppercase };
    let mut cased = found.chars().map(char::is_uppercase);
    match (cased.next(), cased.next()) {
        (Some(true), Some(true)) => out.extend(replacement.chars().map(upper)),
        (Some(true), _) => {
            let mut chars = replacement.chars();
            out.extend(chars.next().map(upper));
            out.push_str(chars.as_str());
        }
        _ => out.push_str(replacement),
    }
}

/// `replace` appends the text for one match. Its last argument asks for the case of the match.
fn replace_text<'a>(
    hay: &'a str, needle: &str, mut replace: impl FnMut(&mut String, &str, bool),
    start: f32, end: f32, chars: bool, case_sensitive: bool,
) -> Cow<'a, str> {
    let bounds = if chars && !hay.is_ascii() {
        let indices = text_bounds(hay.chars().count(), start, end);
        char_offset(hay, indices.start)..char_offset(hay, indices.end)
    } else {
        text_bounds(hay.len(), start, end)
    };
    if bounds.start > bounds.end {
        return Cow::Borrowed(hay);
    }
    if needle.is_empty() {
        // An empty needle inserts at interior boundaries, including End.
        let from = hay.ceil_char_boundary(bounds.start.max(1).min(hay.len()));
        let to = bounds.end.min(hay.len().saturating_sub(1));
        if from > to {
            return Cow::Borrowed(hay);
        }
        let mut out = String::with_capacity(hay.len());
        out.push_str(&hay[..from]);
        let mut last = from;
        for (i, _) in hay[from..].char_indices().take_while(|(i, _)| from + i <= to) {
            let i = from + i;
            out.push_str(&hay[last..i]);
            replace(&mut out, "", false);
            last = i;
        }
        out.push_str(&hay[last..]);
        return Cow::Owned(out);
    }
    let from = hay.ceil_char_boundary(bounds.start);
    let to = hay.floor_char_boundary(bounds.end);
    let Some(span) = hay.get(from..to) else { return Cow::Borrowed(hay) };
    let ascii = hay.is_ascii() && needle.is_ascii();
    let adjust_case = !case_sensitive && needle.chars().any(char::is_lowercase) && !needle.chars().any(char::is_uppercase);
    let mut result = None;
    let mut copied = 0;
    let mut splice = |i: usize, len: usize| {
        let i = from + i;
        if i >= copied {
            let out = result.get_or_insert_with(|| String::with_capacity(hay.len()));
            out.push_str(&hay[copied..i]);
            replace(out, &hay[i..i + len], adjust_case);
            copied = i + len;
        }
    };
    if case_sensitive {
        for (i, _) in span.match_indices(needle) {
            splice(i, needle.len());
        }
    } else if ascii {
        for i in ascii_case_matches(span.as_bytes(), needle.as_bytes()) {
            splice(i, needle.len());
        }
    } else {
        for (i, _) in span.char_indices() {
            if let Some(len) = unicode_match(&span[i..], needle).filter(|&len| len == needle.len()) {
                splice(i, len);
            }
        }
    }
    match result {
        Some(mut out) => {
            out.push_str(&hay[copied..]);
            Cow::Owned(out)
        }
        None => Cow::Borrowed(hay),
    }
}

impl Vm {
    pub(crate) fn native_findtext(&mut self, a: &[Value], chars: bool, case_sensitive: bool) -> RtResult<Value> {
        if let Some(id) = a.get(1).and_then(|v| self.regex_id(v)) {
            let hay = self.flat(a.first().unwrap_or(&Value::Null));
            let start = match a.get(2) { Some(Value::Num(n)) => Some(*n), _ => None };
            return self.regex_find_rc(id, &hay, start.or(Some(1.0)), num(a, 3, 0.0), chars);
        }
        let (Some(Value::Text(hay)), Some(Value::Text(needle))) = (a.first(), a.get(1)) else {
            return Ok(Value::Num(0.0));
        };
        let hay = hay.indexed_text();
        let needle = needle.indexed_text();
        Ok(Value::Num(find_text(
            &hay, &needle, num(a, 2, 1.0), num(a, 3, 0.0), chars, case_sensitive,
        ) as f32))
    }

    pub(crate) fn native_copytext(&self, a: &[Value], chars: bool) -> Value {
        let input = text_arg(self, a.first());
        let indexed = input.indexed_text();
        let had_markers = matches!(indexed, Cow::Owned(_));
        let slice = copy_slice(&indexed, num(a, 1, 1.0), num(a, 2, 0.0), chars);
        if !had_markers && !input.is_rich() && slice.len() == indexed.len() && matches!(slice, Cow::Borrowed(_)) {
            Value::Text(input.into_owned())
        } else {
            restore_markers_if(&slice, had_markers)
        }
    }

    pub(crate) fn native_replacetext(&mut self, f: &mut Frame, a: &[Value], chars: bool, case_sensitive: bool) -> RtResult<Value> {
        if let Some(id) = a.get(1).and_then(|v| self.regex_id(v)) {
            let start = match a.get(3) { Some(Value::Num(n)) => *n, _ => 1.0 };
            let hay = a.first().cloned().unwrap_or(Value::Null);
            let rep = a.get(2).cloned().unwrap_or(Value::Null);
            return self.regex_replace(id, &hay, &rep, f.usr.clone(), start, num(a, 4, 0.0), chars);
        }
        let Some(Value::Text(input)) = a.first() else { return Ok(Value::Null) };
        let hay = input.as_str();
        let needle = a.get(1).map(text_only).unwrap_or_default();
        let (start, end) = (num(a, 3, 1.0), num(a, 4, 0.0));
        let result = if let Some(Value::ProcRef(callback)) = a.get(2) {
            replace_text(hay, needle, |out, found, _| {
                let value = self.text_callback(f, callback, found);
                out.push_str(text_arg(self, Some(&value)).as_str());
            }, start, end, chars, case_sensitive)
        } else {
            let replacement = text_arg(self, a.get(2));
            replace_text(hay, needle, |out, found, adjust_case| {
                push_replacement(out, found, replacement.as_str(), adjust_case);
            }, start, end, chars, case_sensitive)
        };
        Ok(if !input.is_rich() && matches!(result, Cow::Borrowed(_)) { Value::Text(input.clone()) } else { Value::str(&result) })
    }

    pub(crate) fn native_jointext(&mut self, a: &[Value]) -> RtResult<Value> {
        let l = match a.first() {
            Some(Value::List(l)) => l.clone(),
            Some(Value::Text(t)) => return Ok(Value::Text(t.clone())),
            _ => return err("bad text or out of bounds"),
        };
        let glue = text_arg(self, a.get(1));
        let start = if num(a, 2, 1.0) as i64 == 0 { 1.0 } else { num(a, 2, 1.0) };
        let end = num(a, 3, 0.0);
        // Attached contents lists use a snapshot; other lists can be borrowed.
        let fast_or_owned: Result<Value, Vec<Value>> = {
            let contents;
            let backing;
            let list;
            let items = if l.borrow().contents_of().is_some() {
                contents = self.list_items_vec(&l);
                &contents[..]
            } else {
                backing = self.resolve_args_list(&l);
                list = backing.as_ref().unwrap_or(&l).borrow();
                &list.items
            };
            let range = text_bounds(items.len(), start, end);
            let items = items.get(range).unwrap_or_default();
            if items.iter().any(|v| self.overload(v, "operator\"\"")) {
                Err(items.to_vec())
            } else {
                Ok(Value::Text(Text::join(items.iter().map(|v| self.to_text(v)), &glue)))
            }
        };
        match fast_or_owned {
            Ok(v) => Ok(v),
            Err(owned) => {
                let roots = crate::gc::TemporaryRoots::new(self);
                for value in a.iter().filter(|v| v.is_gc()).cloned() {
                    self.gc_push_root(value);
                }
                let mut rendered = Vec::with_capacity(owned.len());
                for v in &owned {
                    if let Value::Ref(id) = *v {
                        if let Some(ty) = self.obj(id).map(|o| o.ty) {
                            if let Some((pt, idx)) = self.find_proc(ty, "operator\"\"") {
                                let t = self.call_operator_text(pt, idx, v.clone(), Value::Null)?;
                                if let Value::Text(txt) = t {
                                    rendered.push(txt);
                                    continue;
                                }
                            }
                        }
                    }
                    rendered.push(self.to_text(v));
                }
                drop(roots);
                Ok(Value::Text(Text::join(rendered.into_iter(), &glue)))
            }
        }
    }

    pub(crate) fn native_splittext(&self, a: &[Value], chars: bool) -> Value {
        if let Some(id) = a.get(1).and_then(|v| self.regex_id(v)) {
            return Value::list(self.regex_split(id, a, chars));
        }
        let t = a.first().map(text_only).unwrap_or_default();
        let d = a.get(1).map(text_only).unwrap_or_default();
        if t.is_empty() {
            return Value::list(Vec::new());
        }
        let Some((from, to, _)) = super::regex::split_bounds(t, a, chars && !t.is_ascii()) else {
            return Value::list(Vec::new());
        };
        let bounds = from..to;
        let delimiter = (num(a, 4, 0.0) >= 1.0).then(|| Value::str(d));
        let mut parts = Vec::new();
        let mut last = 0;
        if d.is_empty() {
            for (i, _) in t.char_indices().skip(1).filter(|(i, _)| *i > bounds.start).take_while(|(i, _)| *i <= bounds.end) {
                parts.push(Value::str(&t[last..i]));
                parts.extend(delimiter.clone());
                last = i;
            }
        } else if let Some(tail) = t.get(bounds.start..) {
            for (i, _) in tail.match_indices(d).take_while(|(i, _)| bounds.start + i <= bounds.end) {
                let cut = bounds.start + i;
                parts.push(Value::str(&t[last..cut]));
                parts.extend(delimiter.clone());
                last = cut + d.len();
            }
        }
        parts.push(Value::str(&t[last..]));
        Value::list(parts)
    }

    pub(crate) fn global_text(&mut self, f: &mut Frame, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "length" | "lentext" | "length_char" | "lentext_char" => match a.first().unwrap_or(&Value::Null) {
                Value::Text(t) => {
                    let len = if name.ends_with("_char") {
                        t.indexed_text().chars().count()
                    } else {
                        t.dm_byte_len()
                    };
                    Value::Num(len as f32)
                }
                Value::List(l) => Value::Num(self.list_len(l) as f32),
                Value::Resource(file) => self.resource_byte_len(file)
                    .map_or(Value::Null, |len| Value::Num(len as f32)),
                v if self.is_vector(v) => self.get_var(v, "len")?,
                _ => Value::Num(0.0),
            },
            "findtext" | "findtextEx" | "findtext_char" | "findtextEx_char" => {
                self.native_findtext(a, name.ends_with("_char"), name.contains("Ex"))?
            }
            "copytext" | "copytext_char" => self.native_copytext(a, name == "copytext_char"),
            "uppertext" | "lowertext" => {
                Value::Text(change_case(&text_arg(self, a.first()), name == "uppertext"))
            }
            "replacetext" | "replacetextEx" | "replacetext_char" | "replacetextEx_char" => {
                self.native_replacetext(f, a, name.ends_with("_char"), name.contains("Ex"))?
            }
            "splittext" | "splittext_char" => self.native_splittext(a, name == "splittext_char"),
            // num2text(n, digits = 6 significant, radix): with a radix, the integer
            // part in that base, zero-padded to `digits`.
            "num2text" => Value::str(&match (a.get(1), a.get(2)) {
                (_, Some(radix)) => {
                    let radix = radix.as_num().unwrap_or(0.0) as i32;
                    if !(2..=36).contains(&radix) {
                        return err("bad radix");
                    }
                    radix_text(num(&a, 0, 0.0), num(&a, 1, 0.0), radix as u32)
                }
                (Some(Value::Num(d)), _) => text::fmt_num_prec(num(&a, 0, 0.0), *d as usize),
                _ => text::fmt_num_prec(num(&a, 0, 0.0), 6),
            }),
            "text2num" => match &arg(&a, 0) {
                Value::Num(n) => Value::Num(*n),
                v => {
                    let radix = num(a, 1, if a.len() > 1 { 0.0 } else { 10.0 }) as u32;
                    if !(2..=36).contains(&radix) {
                        return err("invalid radix");
                    }
                    parse_text_number(text_only(v), radix).map_or(Value::Null, Value::Num)
                }
            },
            _ => return Ok(None),
        }))
    }

    pub(crate) fn global_more(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "ckey" | "ckeyEx" => match a.first() {
                Some(Value::Text(key)) if !key.as_str().is_empty() => {
                    let canonical = if name == "ckeyEx" {
                        crate::world::ckey_ex(key.as_str())
                    } else {
                        crate::world::ckey(key.as_str())
                    };
                    Value::str(&canonical)
                }
                _ => Value::Null,
            },
            "cmptext" => {
                let mut strings = a.iter().map(text_only);
                let first = strings.next().unwrap_or_default();
                Value::bool(strings.all(|s| caseless_eq(first, s)))
            }
            "sorttext" | "sorttextEx" => {
                let mut direction = Ordering::Equal;
                for pair in a.windows(2) {
                    let (left, right) = (text_only(&pair[0]), text_only(&pair[1]));
                    let order = if name == "sorttextEx" { left.cmp(right) } else { caseless_cmp(left, right) };
                    if order != Ordering::Equal {
                        if direction != Ordering::Equal && direction != order {
                            return Ok(Some(Value::Num(0.0)));
                        }
                        direction = order;
                    }
                }
                Value::Num(match direction {
                    Ordering::Less => 1.0,
                    Ordering::Greater => -1.0,
                    Ordering::Equal => 0.0,
                })
            }
            "ascii2text" => {
                let code = num(a, 0, 0.0) as u32;
                Value::str(&char::from_u32(code).filter(|&c| c != '\0').map(String::from).unwrap_or_default())
            }
            "text2ascii" => Value::Num(text_code(a.first(), num(a, 1, 1.0) as i64, false) as f32),
            "jointext" => self.native_jointext(a)?,
            "splittext" | "splittext_char" => self.native_splittext(a, name == "splittext_char"),
            _ => return Ok(None),
        }))
    }

    /// A replacetext callback runs on its own: if it sleeps, `.` is used at once, and an error never reaches the caller.
    fn text_callback(&mut self, f: &Frame, callback: &std::rc::Rc<ProcRef>, found: &str) -> Value {
        let mut target = vec![(None, Value::ProcRef(callback.clone()))];
        // `.proc/name` still has to be looked up on src.
        if !callback.global && callback.ty.is_none() {
            target.insert(0, (None, f.src.clone()));
        }
        let (usr, found) = (f.usr.clone(), Value::str(found));
        let result = self.outside_try(|vm| vm.run_task(move |vm| {
            vm.export_dot_next = true;
            let mut f = Frame::new(Value::Null, usr);
            vm.dynamic_call(&mut f, &target, vec![(None, found)])
        }));
        self.export_dot_next = false;
        match result {
            Some(result) => self.callback_value(result).unwrap_or(Value::Null),
            None => {
                let dot = self.suspend_dot.take().unwrap_or(Value::Null);
                self.gc_release(&dot);
                dot
            }
        }
    }

    pub(crate) fn ext_path(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        let s = |vm: &Vm, i: usize| vm.flat(&arg(a, i));
        Ok(Some(match name {
            "text2path" => {
                let path = s(self, 0);
                self.find_type(&path)
                    .filter(|t| t.index() != 0)
                    .map(Value::Path)
                    .or_else(|| {
                        use dm::ast::ProcDeclKind::{Proc, Verb};
                        let (prefix, name) = path.rsplit_once('/')?;
                        let (owner, kind) = prefix.rsplit_once('/')?;
                        let kind = match kind {
                            "proc" => Proc,
                            "verb" => Verb,
                            _ => return None,
                        };
                        let global = owner.is_empty();
                        let ty = if global { self.tree.root().index() } else { self.find_type(owner)? };
                        (self.user_proc_decl(ty, name) == Some(kind))
                            .then(|| self.declared_proc_ref((!global).then_some(ty), name))
                    })
                    .unwrap_or(Value::Null)
            }
            _ => return Ok(None),
        }))
    }

    pub(crate) fn ext_text(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "findlasttext" | "findlasttextEx" | "findlasttext_char" | "findlasttextEx_char" => {
                let hay_cow = a.first().map(indexed_text_only).unwrap_or(Cow::Borrowed(""));
                let needle_cow = a.get(1).map(indexed_text_only).unwrap_or(Cow::Borrowed(""));
                let (hay, needle): (&str, &str) = (&hay_cow, &needle_cow);
                let (h, n) = (hay.as_bytes(), needle.as_bytes());
                let chars = name.ends_with("_char") && !h.is_ascii();
                let len = if chars { hay.chars().count() } else { h.len() } as i64;
                let offset = |position: i64| {
                    let index = (position - 1) as usize;
                    if chars { char_offset(hay, index) } else { index }
                };
                // Both limits are inclusive positions of the start of a match.
                let position = |value: f32| {
                    let value = value as i64;
                    if value <= 0 { len + 1 + value } else { value }
                };
                let mut start = position(num(a, 2, 0.0)).min(len + 1);
                let end = position(num(a, 3, 1.0)).max(1);
                if chars {
                    start = start.max(1);
                    // As in splicetext_char, a reversed pair of positive positions reaches the end.
                    if num(a, 2, 0.0) as i64 > 1 && num(a, 3, 1.0) as i64 > start {
                        start = len + 1;
                    }
                }
                let insensitive = !name.contains("Ex");
                let result = if start < end {
                    0
                } else if n.is_empty() {
                    start
                } else {
                    let lo = offset(end);
                    let hi = offset(start).saturating_add(n.len()).min(h.len());
                    h.get(lo..hi).and_then(|span| {
                        let index = if !insensitive {
                            span.windows(n.len()).rposition(|candidate| candidate == n)
                        } else if h.is_ascii() && n.is_ascii() {
                            ascii_case_matches(span, n).next_back()
                        } else {
                            span.windows(n.len()).rposition(|candidate| {
                                if candidate.eq_ignore_ascii_case(n) {
                                    return true;
                                }
                                if candidate.is_ascii() || n.is_ascii() {
                                    return false;
                                }
                                std::str::from_utf8(candidate).is_ok_and(|s| caseless_cmp(s, needle) == Ordering::Equal)
                            })
                        };
                        index.map(|i| if chars { hay[..lo + i].chars().count() } else { lo + i } as i64 + 1)
                    }).unwrap_or(0)
                };
                Value::Num(result as f32)
            }
            "trimtext" => Value::str(a.first().map(text_only).unwrap_or_default().trim_matches(|c: char| {
                c <= ' ' || c.is_whitespace() || matches!(c, '\u{180e}' | '\u{200b}' | '\u{feff}')
            })),
            "spantext" | "nonspantext" | "spantext_char" | "nonspantext_char" => {
                let t_arg = text_arg(self, a.first());
                let set_arg = text_arg(self, a.get(1));
                let t = t_arg.indexed_text();
                let set = set_arg.indexed_text();
                Value::Num(span_text(&t, &set, num(a, 2, 1.0), name.ends_with("_char"), name.starts_with("span")) as f32)
            }
            "splicetext" | "splicetext_char" => {
                if matches!(a.first(), None | Some(Value::Null)) {
                    match a.get(3) {
                        Some(Value::Text(ins)) if !ins.as_str().is_empty() => Value::Text(ins.clone()),
                        _ => Value::Null,
                    }
                } else {
                    let hay = a.first().map(indexed_text_only).unwrap_or(Cow::Borrowed(""));
                    let ins = a.get(3).map(indexed_text_only).unwrap_or(Cow::Borrowed(""));
                    let restore = matches!(hay, Cow::Owned(_)) || matches!(ins, Cow::Owned(_));
                    splice_text(&hay, num(a, 1, 1.0), num(a, 2, 0.0), &ins, name == "splicetext_char", restore)?
                }
            }
            // Character-position versions.
            "text2ascii_char" => Value::Num(text_code(a.first(), num(a, 1, 1.0) as i64, true) as f32),
            "addtext" => {
                let cap: usize = a.iter().filter_map(|v| match v { Value::Text(t) => Some(t.as_str().len()), _ => None }).sum();
                let mut out = String::with_capacity(cap);
                for value in a {
                    if let Value::Text(t) = value {
                        out.push_str(t.as_str());
                    }
                }
                Value::str(&out)
            }
            _ => return Ok(None),
        }))
    }

    pub(crate) fn ext_cmptext(&mut self, name: &str, a: &[Value]) -> RtResult<Option<Value>> {
        Ok(Some(match name {
            "cmptextEx" => Value::bool(a.first().is_none_or(|first| a[1..].iter().all(|value| first.dm_eq(value)))),
            _ => return Ok(None),
        }))
    }

}

fn radix_text(n: f32, width: f32, radix: u32) -> String {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut buf = [0u8; 33];
    let mut start = buf.len();
    let mut rest = bits::whole_u32(n);
    loop {
        start -= 1;
        buf[start] = DIGITS[(rest % radix) as usize];
        rest /= radix;
        if rest == 0 {
            break;
        }
    }
    let width = width.clamp(0.0, 32.0) as usize;
    let target = buf.len() - width;
    while start > target {
        start -= 1;
        buf[start] = b'0';
    }
    if n < 0.0 {
        start -= 1;
        buf[start] = b'-';
    }
    std::str::from_utf8(&buf[start..]).unwrap().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;
    use std::hint::black_box;
    use std::time::Instant;

    thread_local! {
        static ALLOCATIONS: Cell<Option<usize>> = const { Cell::new(None) };
    }

    struct CountingAllocator;

    impl CountingAllocator {
        fn record() {
            let _ = ALLOCATIONS.try_with(|count| {
                if let Some(n) = count.get() {
                    count.set(Some(n + 1));
                }
            });
        }
    }

    unsafe impl GlobalAlloc for CountingAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            Self::record();
            unsafe { System.alloc(layout) }
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
            Self::record();
            unsafe { System.realloc(ptr, layout, size) }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            unsafe { System.dealloc(ptr, layout) }
        }
    }

    #[global_allocator]
    static ALLOCATOR: CountingAllocator = CountingAllocator;

    fn allocations<T>(run: impl FnOnce() -> T) -> (T, usize) {
        ALLOCATIONS.with(|count| {
            count.set(Some(0));
            let result = run();
            (result, count.replace(None).unwrap())
        })
    }

    #[test]
    fn text2path_resolves_declared_proc_and_verb_paths() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("paths.dme");
        std::fs::write(&dme, "\
/proc/global_test()
    return 1
/mob/proc/local_test()
    return 2
/mob/verb/say_verb(message as text)
    return message
/mob/child
").unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        let mob = vm.find_type("/mob").unwrap();
        let cases = [
            ("/proc/global_test", vm.declared_proc_ref(None, "global_test")),
            ("/mob/proc/local_test", vm.declared_proc_ref(Some(mob), "local_test")),
            ("/mob/verb/say_verb", vm.declared_proc_ref(Some(mob), "say_verb")),
            ("/mob", Value::Path(mob)),
            ("/mob/proc/say_verb", Value::Null),
            ("/mob/verb/local_test", Value::Null),
            ("/mob/child/verb/say_verb", Value::Null),
            ("/mob/verb/missing", Value::Null),
            ("/mob/say_verb", Value::Null),
            ("/verb/global_test", Value::Null),
            ("/proc/abs", Value::Null),
            ("/", Value::Null),
        ];
        for (path, expected) in cases {
            let actual = vm.ext_path("text2path", &[Value::str(path)]).unwrap().unwrap();
            assert!(actual.dm_eq(&expected), "unexpected text2path result for {path}");
            if !matches!(expected, Value::Null) {
                assert_eq!(&*vm.flat(&actual), path);
            }
        }
    }

    #[test]
    fn ascii_text_has_no_case_folding_allocations() {
        let hay = "Command: Open Airlock";
        let needle = "aIRLOCK";
        let (_, old_allocs) = allocations(|| {
            black_box(hay).to_lowercase().find(&black_box(needle).to_lowercase())
        });
        assert_eq!(old_allocs, 2);

        let original = Text::plain("already lowercase");
        let ((pos, last, equal, order, unchanged, missing), allocs) = allocations(|| {
            let hay = black_box(hay);
            let needle = black_box(needle);
            (
                find_text(hay, needle, 1.0, 0.0, false, false),
                ascii_case_matches(hay.as_bytes(), needle.as_bytes()).next_back(),
                caseless_eq("Airlock", needle),
                caseless_cmp("OPEN", "open"),
                change_case(&original, false),
                replace_text(hay, "missing", |_, _, _| unreachable!(), 1.0, 0.0, false, false),
            )
        });
        assert_eq!(pos, 15);
        assert_eq!(last, Some(14));
        assert!(equal);
        assert_eq!(order, Ordering::Equal);
        assert!(unchanged.same_node(&original));
        assert!(matches!(missing, Cow::Borrowed(_)));
        assert_eq!(allocs, 0);
    }

    #[test]
    fn replacement_case_follows_the_first_two_characters_of_the_match() {
        for (found, expected) in [
            ("A", "Xyz"), ("AB", "XYZ"), ("Ab", "Xyz"), ("aB", "xyz"), ("A1", "Xyz"), ("1AB", "xyz"), ("ABc", "XYZ"), ("É", "Xyz"), ("ÉÀ", "XYZ"),
        ] {
            let mut out = String::new();
            push_replacement(&mut out, found, "xyz", true);
            assert_eq!(out, expected, "{found}");
        }
    }

    #[test]
    fn splittext_char_handles_string_delimiters_and_utf8_char_bounds() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("splittext_char.dme");
        std::fs::write(
            &dme,
            r#"
/world/proc/test_split()
    var/list/a = splittext_char("甲,乙,丙", ",")
    var/list/b = splittext_char("甲乙丙", "")
    var/list/c = splittext_char("甲,乙,丙", ",", 3, 5)
    return "[jointext(a, "|")]#[jointext(b, "|")]#[jointext(c, "|")]"
"#,
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let res = vm.call_proc(Value::Ref(vm.world), "test_split", vec![], Value::Null).unwrap();
        assert_eq!(vm.flat(&res).as_ref(), "甲|乙|丙#甲|乙|丙#甲,乙|丙");
    }

    #[test]
    fn replacetext_with_regex_follows_the_global_flag() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("replacetext_regex.dme");
        std::fs::write(
            &dme,
            r#"
/proc/upper_word(word)
    return uppertext(word)

/world/proc/test_replace()
    var/once = regex("a")
    var/every = regex("a", "g")
    var/word = regex(@"[A-Za-z]+")
    var/list/out = list()
    out += replacetext("a-a-a", once, "b")
    out += replacetext("a-a-a", every, "b")
    out += replacetext("hello there", word, /proc/upper_word)
    out += replacetext("hello there", regex(@"[A-Za-z]+", "g"), /proc/upper_word)
    out += replacetext("a-a-a", once, "b", 2)
    out += replacetextEx("a-a-a", every, "b", 2, 4)
    out += replacetext_char("éaéa", once, "b")
    return jointext(out, "|")
"#,
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let res = vm.call_proc(Value::Ref(vm.world), "test_replace", vec![], Value::Null).unwrap();
        assert_eq!(vm.flat(&res).as_ref(), "b-a-a|b-b-b|HELLO there|HELLO THERE|a-b-a|a-b-a|ébéa");
    }

    #[test]
    fn splittext_with_regex_matches_byond_516() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("splittext_regex.dme");
        std::fs::write(
            &dme,
            r#"
/world/proc/test_split()
    var/list/cases = list(
        splittext("a1b2c", regex(@"(\d)")),
        splittext("Ax1y2zB", regex(@"x(\d)y(\d)z"), 1, 0, 1),
        splittext("a1bxc", regex(@"(\d)|(x)")),
        splittext("a1b2c3d", regex(@"\d"), 3, 6, 1),
        splittext("abc", regex("")),
        splittext("abcd", regex("(?=d)"), 1, 3),
        splittext("xabc", regex("a(?=b(c))")),
        splittext("a1b2c", regex(@"\d"), 0),
        splittext("a1b2c", regex(@"\d"), 7),
        splittext("a,b,c", ",", 0),
        splittext("a,b,c", ",", 1, 1),
        splittext(12.5, "."),
    )
    var/list/out = list()
    for(var/list/parts in cases)
        out += json_encode(parts)
    return jointext(out, " ")
"#,
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let res = vm.call_proc(Value::Ref(vm.world), "test_split", vec![], Value::Null).unwrap();
        assert_eq!(
            vm.flat(&res).as_ref(),
            r#"["a","1","b","2","c"] ["A","x1y2z","1y2z","2z","B"] ["a","1",null,"b",null,"x","c"] ["a1b","2","c3d"] ["a","b","c",""] ["abc","d"] ["x","","bc"] ["a1b2c"] [] ["a,b,c"] [] []"#
        );
    }

    #[test]
    #[ignore = "microbenchmark, run manually in release mode"]
    fn ascii_text_microbenchmark() {
        const ITERATIONS: u32 = 500_000;
        fn measure<T>(label: &str, mut run: impl FnMut() -> T) {
            let start = Instant::now();
            for _ in 0..ITERATIONS {
                black_box(run());
            }
            eprintln!("{label}: {:.1} ns/op", start.elapsed().as_nanos() as f64 / f64::from(ITERATIONS));
        }

        let hay = "Command: Open Airlock";
        let needle = "aIRLOCK";
        measure("find lowercase copies", || black_box(hay).to_lowercase().find(&black_box(needle).to_lowercase()));
        measure("find ASCII", || find_text(black_box(hay), black_box(needle), 1.0, 0.0, false, false));
        measure("compare lowercase copies", || black_box("Airlock").to_lowercase() == black_box(needle).to_lowercase());
        measure("compare ASCII", || caseless_eq(black_box("Airlock"), black_box(needle)));
    }

    #[test]
    fn improper_offsets_addtext_splicetext_and_jointext_parity() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("text_parity.dme");
        std::fs::write(
            &dme,
            r#"
/world/New()
	var/s = "\improper apple"
	world.log << "[length(s)] [findtext(s, "a")] [findtextEx(s, "a")] [findlasttext(s, "a")] [copytext(s, 3)] [copytext_char(s, 3)]"
	world.log << "[spantext(s, "\improper")] [nonspantext(s, "a")] [splicetext(s, 1, 4, "X")]"
	world.log << "[addtext("a", 1, null, "b")]|[addtext(1, 2)]"
	world.log << "[isnull(splicetext(null, 1, 1, ""))] [isnull(splicetext(null, 1, 1, null))] [splicetext(null, 1, 1, "abc")]"
	world.log << "[jointext("hi", ",")]"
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
                    "7 3 3 3 apple apple",
                    "2 2 Xpple",
                    "ab|",
                    "1 1 abc",
                    "hi",
                ],
                "vm_enabled={vm_enabled}"
            );
        }
    }

    #[test]
    fn radix_text_formats_without_intermediate_vec() {
        assert_eq!(radix_text(0.0, 0.0, 16), "0");
        assert_eq!(radix_text(-0.0, 4.0, 2), "0000");
        assert_eq!(radix_text(-35.0, 4.0, 36), "-000z");
        assert_eq!(radix_text(f32::INFINITY, f32::INFINITY, 2), "11111111111111111111111111111111");
        assert_eq!(radix_text(f32::NEG_INFINITY, f32::INFINITY, 2), "-11111111111111111111111111111111");
        assert_eq!(radix_text(f32::NAN, f32::NAN, 16), "0");
        assert_eq!(radix_text(4_294_967_040.0, 0.0, 16), "ffffff00");
        assert_eq!(radix_text(4_294_967_296.0, 0.0, 16), "0");
        assert_eq!(radix_text(4_294_967_808.0, 0.0, 16), "ffffffff");
        assert_eq!(radix_text(-4_294_967_808.0, 0.0, 16), "-ffffffff");
        // Single String allocation only (no intermediate Vec<char>).
        let (out, allocs) = allocations(|| radix_text(-255.0, 16.0, 2));
        assert_eq!(out, "-0000000011111111");
        assert_eq!(allocs, 1);
    }

    #[test]
    fn copy_slice_and_cjk_find_text_fast_paths() {
        let cjk = "你好空间站: Open Airlock 广播";
        // O(1) whole-string fast path for `copytext_char(msg, 1, MAX_MESSAGE_LEN)` allocates 0 times.
        let ((s_all, s_cap, s_mid), allocs) = allocations(|| {
            let h = black_box(cjk);
            (
                copy_slice(h, 1.0, 0.0, true),
                copy_slice(h, 1.0, 1024.0, true),
                copy_slice(h, 2.0, 5.0, true),
            )
        });
        assert_eq!(s_all.as_ref(), cjk);
        assert_eq!(s_cap.as_ref(), cjk);
        assert_eq!(s_mid.as_ref(), "好空间");
        assert!(matches!(s_all, Cow::Borrowed(_)));
        assert!(matches!(s_cap, Cow::Borrowed(_)));
        assert!(matches!(s_mid, Cow::Borrowed(_)));
        assert_eq!(allocs, 0);

        // Case-insensitive find_text on CJK haystack with ASCII needle without i/I/k/K: 0 allocations!
        let ((p_byte, p_char), find_allocs) = allocations(|| {
            let h = black_box(cjk);
            (
                find_text(h, black_box("OPEN"), 1.0, 0.0, false, false),
                find_text(h, black_box("open"), 1.0, 0.0, true, false),
            )
        });
        assert_eq!(p_byte, "你好空间站: ".len() + 1);
        assert_eq!(p_char, 8);
        assert_eq!(find_allocs, 0);

        // Needles with 'i'/'k' still fall back to Unicode simple_lowercase for İ (U+0130) & K (U+212A).
        assert_eq!(find_text("xİy", "i", 1.0, 0.0, true, false), 2);
        assert_eq!(find_text("xKy", "k", 1.0, 0.0, true, false), 2);
        assert_eq!(find_text(cjk, "airlock", 1.0, 0.0, true, false), 13);
    }

}
