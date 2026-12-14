//! Runtime DMM reader. Parser prewarm and held startup apply the same
//! structural checks, including when the DM object tree came from cache.
//! No object constructors or variable expressions run during preflight.
use super::{Dmm, Prefab};
use anyhow::{bail, ensure, Context, Result};

struct Reader<'a> {
    input: &'a str,
    pos: usize,
}

impl<'a> Reader<'a> {
    fn peek(&self) -> Option<u8> {
        self.input.as_bytes().get(self.pos).copied()
    }

    fn skip(&mut self) -> Result<()> {
        loop {
            let tail = &self.input[self.pos..];
            if tail.starts_with("//") {
                self.pos += tail.find('\n').unwrap_or(tail.len());
            } else if let Some(rest) = tail.strip_prefix("/*") {
                self.pos += rest.find("*/").context("unclosed DMM comment")? + 4;
            } else if self.peek().is_some_and(|c| c.is_ascii_whitespace()) {
                self.pos += 1;
            } else {
                return Ok(());
            }
        }
    }

    fn eat(&mut self, c: u8) -> Result<bool> {
        self.skip()?;
        if self.peek() != Some(c) {
            return Ok(false);
        }
        self.pos += 1;
        Ok(true)
    }

    fn expect(&mut self, c: u8) -> Result<()> {
        ensure!(
            self.eat(c)?,
            "expected '{}' at byte {}",
            c as char,
            self.pos
        );
        Ok(())
    }

    /// Keep the original bytes and escapes for literal_value. Scanning to an
    /// ASCII delimiter makes the final slice safe for non-ASCII DM strings.
    fn quoted(&mut self, delimiter: u8) -> Result<&'a str> {
        self.expect(delimiter)?;
        let start = self.pos;
        while let Some(c) = self.peek() {
            self.pos += 1;
            if c == delimiter {
                return Ok(&self.input[start..self.pos - 1]);
            }
            if c == b'\\' {
                ensure!(self.peek().is_some(), "truncated DMM escape");
                self.pos += 1;
            }
        }
        bail!("unclosed DMM string at byte {}", start - 1)
    }

    fn vars(&mut self) -> Result<Vec<(String, String)>> {
        let mut vars = Vec::new();
        if !self.eat(b'{')? {
            return Ok(vars);
        }
        while !self.eat(b'}')? {
            if self.eat(b';')? {
                continue;
            }
            let start = self.pos;
            let mut depth = 0usize;
            loop {
                match self.peek().context("truncated DMM variable block")? {
                    b';' | b'}' if depth == 0 => break,
                    q @ (b'"' | b'\'') => {
                        self.quoted(q)?;
                    }
                    b'(' => {
                        depth += 1;
                        self.pos += 1;
                    }
                    b')' => {
                        depth = depth
                            .checked_sub(1)
                            .context("unexpected ')' in DMM variable")?;
                        self.pos += 1;
                    }
                    _ => self.pos += 1,
                }
            }
            let (name, expr) = self.input[start..self.pos]
                .split_once('=')
                .context("missing '=' in DMM variable")?;
            let (name, expr) = (name.trim(), expr.trim());
            ensure!(
                !name.is_empty() && !expr.is_empty(),
                "empty DMM variable or value"
            );
            vars.push((name.into(), expr.into()));
        }
        Ok(vars)
    }

    fn stack(&mut self) -> Result<Vec<Prefab>> {
        self.expect(b'(')?;
        let mut prefabs = Vec::new();
        while !self.eat(b')')? {
            let start = self.pos;
            while self
                .peek()
                .is_some_and(|c| !matches!(c, b'{' | b',' | b')') && !c.is_ascii_whitespace())
            {
                self.pos += 1;
            }
            let path = &self.input[start..self.pos];
            ensure!(!path.is_empty(), "missing DMM type path at byte {start}");
            let vars = self.vars()?;
            prefabs.push(Prefab {
                path: path.into(),
                vars,
            });
            if !self.eat(b',')? {
                self.expect(b')')?;
                break;
            }
        }
        Ok(prefabs)
    }

    fn coordinate(&mut self) -> Result<i32> {
        self.skip()?;
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
        }
        let n = self.input[start..self.pos]
            .parse::<i32>()
            .context("invalid DMM coordinate")?;
        ensure!(n > 0, "DMM coordinates start at 1");
        Ok(n)
    }

    fn read(&mut self, strict: bool) -> Result<Dmm> {
        let mut map = Dmm {
            dict: Default::default(),
            blocks: Vec::new(),
            keylen: 0,
        };
        loop {
            self.skip()?;
            match self.peek() {
                None => break,
                Some(b'"') => {
                    let key = self.quoted(b'"')?;
                    ensure!(
                        !key.is_empty() && key.is_ascii(),
                        "invalid DMM dictionary key"
                    );
                    ensure!(
                        map.keylen == 0 || key.len() == map.keylen,
                        "mixed DMM key widths"
                    );
                    map.keylen = key.len();
                    self.expect(b'=')?;
                    let stack = self.stack()?;
                    ensure!(!strict || !stack.is_empty(), "empty DMM stack for {key:?}");
                    let old = map.dict.insert(key.to_owned(), stack);
                    ensure!(!strict || old.is_none(), "duplicate DMM key {key:?}");
                }
                Some(b'(') => {
                    self.pos += 1;
                    let x = self.coordinate()?;
                    self.expect(b',')?;
                    let y = self.coordinate()?;
                    self.expect(b',')?;
                    let z = self.coordinate()?;
                    self.expect(b')')?;
                    self.expect(b'=')?;
                    self.expect(b'{')?;
                    let body = self.quoted(b'"')?;
                    self.expect(b'}')?;
                    let rows: Vec<String> = body
                        .lines()
                        .map(str::trim)
                        .filter(|r| !r.is_empty())
                        .map(str::to_owned)
                        .collect();
                    ensure!(!rows.is_empty(), "empty DMM block at ({x},{y},{z})");
                    map.blocks.push(((x, y, z), rows));
                }
                _ => bail!("unexpected DMM input at byte {}", self.pos),
            }
        }
        ensure!(
            map.keylen > 0 && !map.blocks.is_empty(),
            "DMM requires a dictionary and coordinate blocks"
        );
        let mut spans = Vec::new();
        for &((x, y, z), ref rows) in &map.blocks {
            let height = i32::try_from(rows.len())?;
            let top = y.checked_add(height - 1).context("DMM y overflow")?;
            for (i, row) in rows.iter().enumerate() {
                ensure!(
                    row.is_ascii() && row.len() % map.keylen == 0,
                    "partial or invalid DMM key at ({x},{},{z})",
                    top - i as i32
                );
                let width = i32::try_from(row.len() / map.keylen)?;
                let last = x.checked_add(width - 1).context("DMM x overflow")?;
                if strict {
                    ensure!(
                        row.len() == rows[0].len(),
                        "unequal DMM row widths at ({x},{y},{z})"
                    );
                    spans.push((z, top - i as i32, x, last));
                    for offset in (0..row.len()).step_by(map.keylen) {
                        let key = &row[offset..offset + map.keylen];
                        ensure!(
                            map.dict.contains_key(key),
                            "undefined DMM key {key:?} at ({},{},{z})",
                            x + (offset / map.keylen) as i32,
                            top - i as i32
                        );
                    }
                }
            }
        }
        spans.sort_unstable();
        for pair in spans.windows(2) {
            let (z, y, _, end) = pair[0];
            let (next_z, next_y, x, _) = pair[1];
            ensure!(
                (z, y) != (next_z, next_y) || end < x,
                "overlapping DMM blocks at ({x},{y},{z})"
            );
        }
        Ok(map)
    }
}

pub(in crate::world) fn parse_dmm(src: &str, strict: bool) -> Result<Dmm> {
    Reader {
        input: src.trim_start_matches('\u{feff}'),
        pos: 0,
    }
    .read(strict)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_and_quoted_delimiters_keep_their_bytes() {
        let src = "\u{feff}// TGM\r\n\"aa\" = (\r\n/obj/door{name=\"气闸 };，\\\"\";items=list(\"a;b\", 2)},\r\n/turf,\r\n/area)\r\n/* split */ (1,2,1)={\"\r\naaaa\r\n\"}";
        let map = parse_dmm(src, true).unwrap();
        let stack = &map.dict["aa"];
        assert_eq!(stack[0].path, "/obj/door");
        assert_eq!(stack[0].vars[0].1, "\"气闸 };，\\\"\"");
        assert_eq!(stack[0].vars[1].1, "list(\"a;b\", 2)");
        assert_eq!(stack.len(), 3);
        assert_eq!(map.blocks[0].0, (1, 2, 1));
        assert_eq!(map.blocks[0].1, ["aaaa"]);
    }

    #[test]
    fn incomplete_maps_are_errors_at_every_character_boundary() {
        let source = "\"a\"=(/obj{label=\"甲\\\"乙\"},/turf,/area)\n(1,1,1)={\"aa\"}";
        for (end, _) in source.char_indices() {
            let truncated = &source[..end];
            assert!(parse_dmm(truncated, true).is_err(), "{truncated:?}");
            assert!(parse_dmm(truncated, false).is_err(), "{truncated:?}");
        }
        parse_dmm(source, true).unwrap();
    }

    #[test]
    fn strict_map_validation_rejects_ambiguous_and_incomplete_geometry() {
        const A: &str = "\"a\"=(/turf,/area)\n";
        const B: &str = "(1,1,1)={\"aa\"}";
        for fragment in [
            "",
            "/*",
            "\"",
            "\"aa\"=(/turf)",
            "(1,1,1)={\"\"}",
            "(1,1,1)={\"aX\"}",
            "(1,1,1)={\"aa\na\"}",
            "(1,1,1)={\"水\"}",
            "(0,1,1)={\"a\"}",
            "(1,1,1)={\"aa\"}\n(2,1,1)={\"a\"}",
            "(1,2147483647,1)={\"a\na\"}",
            "(2147483647,1,1)={\"aa\"}",
            "\"b\"=() (1,1,1)={\"b\"}",
            "\"b\"=(/obj{label=\"bad\\",
            "\"b\"=(/obj{label=list(3})",
            "unrecognized input",
        ] {
            assert!(
                parse_dmm(&format!("{A}{fragment}"), true).is_err(),
                "{fragment:?}"
            );
        }
        assert!(parse_dmm(&format!("{A}{A}{B}"), true).is_err());
        assert!(parse_dmm("\"aa\"=(/turf) (1,1,1)={\"aaa\"}", true).is_err());
        parse_dmm(&format!("{A}{B} (3,1,1)={{\"a\"}} (1,1,2)={{\"a\"}}"), true).unwrap();
    }
}
