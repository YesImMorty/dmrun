use std::fmt::Write;
use std::rc::Rc;

use crate::fast::HashSet;
use crate::interp::*;
use crate::text::{fmt_num, strip_markers};
use crate::value::*;

pub(super) fn encode(vm: &Vm, value: &Value, pretty: bool) -> String {
    let mut encoder = Encoder {
        vm,
        pretty,
        out: String::new(),
        active: HashSet::default(),
    };
    encoder.value(value, 0);
    encoder.out
}

struct Encoder<'a> {
    vm: &'a Vm,
    pretty: bool,
    out: String,
    active: HashSet<*const crate::value::ListCell>,
}

impl Encoder<'_> {
    fn string(&mut self, value: &str) {
        self.out.push('"');
        for c in strip_markers(value).chars() {
            match c {
                '"' => self.out.push_str("\\\""),
                '\\' => self.out.push_str("\\\\"),
                '\n' => self.out.push_str("\\n"),
                '\r' => self.out.push_str("\\r"),
                '\t' => self.out.push_str("\\t"),
                '\u{8}' => self.out.push_str("\\b"),
                '\u{c}' => self.out.push_str("\\f"),
                ' '..='~' => self.out.push(c),
                _ => {
                    for unit in c.encode_utf16(&mut [0; 2]) {
                        write!(&mut self.out, "\\u{unit:04x}").unwrap();
                    }
                }
            }
        }
        self.out.push('"');
    }

    fn number(&mut self, value: f32) {
        if value.is_finite() {
            self.out.push_str(&fmt_num(value));
            return;
        }
        let name = if value.is_nan() {
            "NaN"
        } else if value > 0.0 {
            "Infinity"
        } else {
            "-Infinity"
        };
        self.out.push_str("{\"__number__\":\"");
        if self.pretty {
            self.out.push(' ');
        }
        self.out.push_str(name);
        self.out.push_str("\"}");
    }

    fn line(&mut self, depth: usize) {
        if self.pretty {
            self.out.push('\n');
            self.out.extend(std::iter::repeat_n('\t', depth));
        }
    }

    fn list(&mut self, list: &ListRef, depth: usize) {
        let backing = self.vm.resolve_args_list(list);
        let list = backing.as_ref().unwrap_or(list);
        let identity = Rc::as_ptr(list);
        // Only ancestors are active. Repeated aliases in sibling branches
        // serialize independently.
        if !self.active.insert(identity) {
            self.out.push_str("null");
            return;
        }
        let snapshot;
        let borrow;
        let contents;
        if list.borrow().contents_of().is_some() {
            snapshot = self.vm.copy_list_value(list);
            contents = &snapshot;
        } else {
            borrow = list.borrow();
            contents = &borrow;
        }
        let associative = contents.alist || contents
            .items
            .iter()
            .any(|key| contents.assoc.contains_key(&key.key()));
        let ordered;
        let items: &[Value] = if contents.alist {
            ordered = contents.iter_order();
            &ordered
        } else {
            &contents.items
        };
        self.out.push(if associative { '{' } else { '[' });
        for (index, item) in items.iter().enumerate() {
            if index != 0 {
                self.out.push_str(if self.pretty { ", " } else { "," });
            }
            self.line(depth + 1);
            if associative {
                let associated = contents.assoc.get(&item.key());
                match item {
                    Value::Num(n) => self.out.push_str(&fmt_num(*n)),
                    _ => self.string(&self.vm.flat(item)),
                }
                self.out.push_str(if self.pretty { ": " } else { ":" });
                self.value(associated.unwrap_or(&Value::Null), depth + 1);
            } else {
                self.value(item, depth + 1);
            }
        }
        if !contents.items.is_empty() {
            self.line(depth);
        }
        self.out.push(if associative { '}' } else { ']' });
        self.active.remove(&identity);
    }

    fn value(&mut self, value: &Value, depth: usize) {
        if depth >= 20 {
            self.out.push_str("null");
            return;
        }
        match value {
            Value::Null => self.out.push_str("null"),
            Value::Num(n) => self.number(*n),
            Value::List(list) => self.list(list, depth),
            value if self.vm.is_matrix(value) => {
                self.out.push('[');
                for (index, n) in self
                    .vm
                    .mat_of(value.as_ref().unwrap())
                    .into_iter()
                    .enumerate()
                {
                    if index != 0 {
                        self.out.push_str(if self.pretty { ", " } else { "," });
                    }
                    self.number(n);
                }
                self.out.push(']');
            }
            value => self.string(&self.vm.flat(value)),
        }
    }
}

pub(super) fn decode(input: &str, flags: i32) -> RtResult<Value> {
    let mut parser = Parser {
        input,
        at: 0,
        strict: flags & 1 != 0,
        comments: flags & 2 != 0,
    };
    let value = parser.value(0)?;
    if parser.skip_space().is_err() {
        // An unfinished block comment after a complete value is trailing data.
        return Ok(Value::Null);
    }
    if !parser.comments && (parser.rest().starts_with("/*") || parser.rest().starts_with("//")) {
        return parser.error("Unexpected character");
    }
    Ok(if parser.at == input.len() {
        value
    } else {
        Value::Null
    })
}

struct Parser<'a> {
    input: &'a str,
    at: usize,
    strict: bool,
    comments: bool,
}

impl Parser<'_> {
    fn rest(&self) -> &str {
        &self.input[self.at..]
    }

    fn peek(&self) -> Option<u8> {
        self.rest().as_bytes().first().copied()
    }

    fn take(&mut self, byte: u8) -> bool {
        let matches = self.peek() == Some(byte);
        self.at += usize::from(matches);
        matches
    }

    fn error<T>(&self, reason: &str) -> RtResult<T> {
        let rest = self.rest();
        let excerpt = &rest[..rest.floor_char_boundary(rest.len().min(30))];
        err(format!(
            "json_decode error: {reason} at {} (character {})",
            excerpt,
            self.at + 1
        ))
    }

    fn skip_space(&mut self) -> RtResult<()> {
        loop {
            self.at += self.rest().len()
                - self
                    .rest()
                    .trim_start_matches(|c: char| c.is_ascii_whitespace())
                    .len();
            let rest = self.rest();
            if self.comments && rest.starts_with("//") {
                self.at += rest.find('\n').unwrap_or(rest.len());
            } else if self.comments && rest.starts_with("/*") {
                let Some(end) = rest[2..].find("*/") else {
                    return self.error("Unterminated comment");
                };
                self.at += 4 + end;
            } else {
                return Ok(());
            }
        }
    }

    fn quoted(&mut self, quote: u8) -> RtResult<String> {
        let start = self.at;
        self.at += 1;
        let mut escaped = false;
        for (index, byte) in self.rest().bytes().enumerate() {
            if !escaped && byte == quote {
                self.at += index + 1;
                let token = &self.input[start..self.at];
                let decoded: Result<String, _> = if quote == b'"' && !token.bytes().any(|byte| byte < b' ') {
                    serde_json::from_str(token)
                } else {
                    // BYOND accepts raw control characters and a relaxed
                    // single-quote delimiter. Use JSON escapes for both.
                    let mut json = String::from("\"");
                    let mut chars = token[1..token.len() - 1].chars();
                    while let Some(c) = chars.next() {
                        match c {
                            '"' => json.push_str("\\\""),
                            '\\' => match chars.next() {
                                Some('\'') if quote == b'\'' => json.push('\''),
                                Some(next) => {
                                    json.push('\\');
                                    json.push(next);
                                }
                                None => break,
                            },
                            c if c < ' ' => write!(json, "\\u{:04x}", c as u32).unwrap(),
                            _ => json.push(c),
                        }
                    }
                    json.push('"');
                    serde_json::from_str(&json)
                };
                return match decoded {
                    Ok(mut s) => {
                        s.retain(|c| c != '\0');
                        Ok(s)
                    }
                    Err(_) => self.error("Bad string"),
                };
            }
            escaped = !escaped && byte == b'\\';
        }
        self.error("Unterminated string")
    }

    fn word(&mut self) -> &'_ str {
        let start = self.at;
        self.at += self
            .rest()
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
            .count();
        &self.input[start..self.at]
    }

    fn digits(&mut self) -> usize {
        let digits = self.rest().bytes().take_while(u8::is_ascii_digit).count();
        self.at += digits;
        digits
    }

    fn number(&mut self) -> RtResult<Value> {
        let start = self.at;
        self.take(b'-');
        let integer = self.at;
        let digits = self.digits();
        if digits == 0 || (digits > 1 && self.input.as_bytes()[integer] == b'0') {
            self.at = start;
            return self.error("Bad number");
        }
        if self.take(b'.') {
            self.digits();
        }
        let exponent = self.at;
        if self.take(b'e') || self.take(b'E') {
            if !self.take(b'+') {
                self.take(b'-');
            }
            if self.digits() == 0 {
                self.at = exponent;
            }
        }
        match self.input[start..self.at].parse::<f32>() {
            Ok(number) => Ok(Value::Num(number)),
            Err(_) => {
                self.at = start;
                self.error("Bad number")
            }
        }
    }

    fn value(&mut self, depth: usize) -> RtResult<Value> {
        self.skip_space()?;
        if depth > 20 {
            return self.error("Maximum recursion reached");
        }
        Ok(match self.peek() {
            Some(b'{') => self.object(depth + 1)?,
            Some(b'[') => self.array(depth + 1)?,
            Some(b'"') => Value::str(&self.quoted(b'"')?),
            Some(b'\'') if !self.strict => Value::str(&self.quoted(b'\'')?),
            Some(b'\'' | b'/') | None => return self.error("Unexpected character"),
            Some(b'+' | b'.' | b']' | b'}' | b',' | b':') => return self.error("Expected value"),
            Some(b'-') if !self.strict && self.rest().starts_with("-Infinity") => {
                let start = self.at;
                self.at += 1;
                if self.word() != "Infinity" {
                    self.at = start;
                    return self.error("Bad number");
                }
                Value::Num(f32::NEG_INFINITY)
            }
            Some(b'-' | b'0'..=b'9') => self.number()?,
            Some(b'A'..=b'Z' | b'a'..=b'z' | b'_') => {
                let start = self.at;
                let strict = self.strict;
                match self.word() {
                    "null" => Value::Null,
                    "true" => Value::Num(1.0),
                    "false" => Value::Num(0.0),
                    "NaN" if !strict => Value::Num(f32::NAN),
                    "Infinity" if !strict => Value::Num(f32::INFINITY),
                    _ => {
                        self.at = start;
                        return self.error("Unknown value");
                    }
                }
            }
            _ => return self.error("Unexpected character"),
        })
    }

    fn array(&mut self, depth: usize) -> RtResult<Value> {
        self.at += 1;
        self.skip_space()?;
        let mut items = Vec::new();
        if !self.take(b']') {
            loop {
                items.push(self.value(depth)?);
                self.skip_space()?;
                if self.take(b']') {
                    break;
                }
                if !self.take(b',') {
                    return self.error("Expected , or ]");
                }
            }
        }
        Ok(Value::list(items))
    }

    fn object(&mut self, depth: usize) -> RtResult<Value> {
        self.at += 1;
        self.skip_space()?;
        let mut entries = DmList::default();
        if !self.take(b'}') {
            loop {
                self.skip_space()?;
                let key = match self.peek() {
                    Some(b'"') => self.quoted(b'"')?,
                    Some(b'\'') if !self.strict => self.quoted(b'\'')?,
                    Some(b'}') => return self.error("Expected key"),
                    Some(b'/') if !self.comments => return self.error("Unexpected character"),
                    _ if !self.strict => self.word().to_owned(),
                    _ => return self.error("Unexpected character"),
                };
                self.skip_space()?;
                if !self.take(b':') {
                    return self.error("Expected :");
                }
                let value = self.value(depth)?;
                let key = Value::str(&key);
                if entries.assoc.insert(key.key(), value).is_none() {
                    entries.items.push(key);
                }
                self.skip_space()?;
                if self.take(b'}') {
                    break;
                }
                if !self.take(b',') {
                    return self.error("Expected , or }");
                }
            }
        }
        if !self.strict && entries.items.len() == 1 {
            let key = &entries.items[0];
            if matches!(key, Value::Text(key) if key.as_str() == "__number__") {
                if let Some(Value::Text(text)) = entries.assoc.get(&key.key()) {
                    if let Some(value) = special(text.as_str()) {
                        return Ok(Value::Num(value));
                    }
                }
            }
        }
        Ok(Value::List(crate::value::ListCell::new_rc(entries)))
    }
}

fn special(token: &str) -> Option<f32> {
    match token {
        "NaN" => Some(f32::NAN),
        "Infinity" => Some(f32::INFINITY),
        "-Infinity" => Some(f32::NEG_INFINITY),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use crate::interp::*;

    #[test]
    fn alist_is_an_object_even_when_empty_or_without_values() {
        let src = r#"
var/OUT = ""
/world/New()
    var/alist/A = alist("a" = 1)
    A -= "a"
    var/list/L = list("a" = 1, "b")
    L -= "a"
    OUT = "[json_encode(alist())] [json_encode(A)] [json_encode(alist("x", "y"))] [json_encode(list("n" = alist(), "l" = list()))] [json_encode(L)]"
"#;
        let expected = r#"{} {} {"x":null,"y":null} {"n":{},"l":[]} ["b"]"#;
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("json_alist.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.boot(&[]).unwrap();
            let sym = vm.intern("OUT");
            let out = vm.get_global_sym(sym).unwrap().unwrap();
            assert_eq!(&*vm.flat(&out), expected, "vm={vm_enabled}");
        }
    }

    #[test]
    fn alist_nonfinite_null_and_encoding_json_match_byond_516() {
        let src = r#"
var/OUT = ""
var/EMPTY_ALIST
var/VALUELESS_ALIST
/world/New()
    EMPTY_ALIST = alist()
    VALUELESS_ALIST = alist("b", "a")
    var/alist/AN1 = alist()
    AN1[null] = 1
    var/alist/AN2 = alist()
    AN2[null] = null
    var/alist/AK = alist(null = 1)
    var/list/LK = list(null = 1)
    var/alist/AM = alist(null = 1)
    AM[null] = null
    var/alist/BIG = alist(null, /obj, 2, -1)
    for(var/i in 1 to 25)
        BIG["k[i < 10 ? "0[i]" : "[i]"]"] = i
    var/prefix = "{\"\":null,\"k01\":1,"
    OUT = "[json_encode(alist(1.#INF))] [json_encode(alist(-1.#INF))] [json_encode(alist(1.#IND))] [json_encode(AN1)] [json_encode(AN2)] [json_encode(AK)] ["null" in AK] [null in AK] [json_encode(LK)] ["null" in LK] [null in LK] [json_encode(AM)] [json_encode(alist(alist()))] [json_encode(alist(alist() = 3))] [BIG.len] [findtext(json_encode(BIG), prefix)]"
"#;
        let expected = r#"{inf:null} {-inf:null} {nan:null} {"":1} {"":null} {"null":1} 1 0 {"null":1} 1 0 {"":null,"null":1} {"/alist":null} {"/alist":3} 29 1"#;
        for vm_enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("json_alist_audit.dme");
            std::fs::write(&dme, src).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.vm_enabled = vm_enabled;
            vm.boot(&[]).unwrap();
            let sym = vm.intern("OUT");
            let out = vm.get_global_sym(sym).unwrap().unwrap();
            assert_eq!(&*vm.flat(&out), expected, "vm={vm_enabled}");

            let empty_sym = vm.intern("EMPTY_ALIST");
            let empty_val = vm.get_global_sym(empty_sym).unwrap().unwrap();
            assert_eq!(vm.json_encode(&empty_val), serde_json::json!({}), "vm={vm_enabled}");

            let valueless_sym = vm.intern("VALUELESS_ALIST");
            let valueless_val = vm.get_global_sym(valueless_sym).unwrap().unwrap();
            assert_eq!(
                vm.json_encode(&valueless_val),
                serde_json::json!({"a": null, "b": null}),
                "vm={vm_enabled}"
            );
        }
    }
}
