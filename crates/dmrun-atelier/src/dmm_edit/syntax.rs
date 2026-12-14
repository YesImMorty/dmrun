//! Strict, non-executing DMM reader for edits. The historical inspector is
//! deliberately forgiving. An export must account for every byte and cell.
use super::*;
use crate::DmmVarDto;
use crate::dmm_inspector::classify_prefab_kind;

pub(super) const MAX_KEYS: usize = 131_072;
pub(crate) const MAX_STACK: usize = 256;
pub(super) const MAX_KEY_BYTES: usize = 8;
pub(crate) const MAX_COORD: u32 = 4096;

pub(super) struct Definition {
    pub stack: Vec<DmmPrefabDto>,
    pub cost: usize,
    pub def_start: usize,
    pub def_end: usize,
}

struct Row {
    offset: u32,
    x: u16,
    end: u16, // exclusive
}

pub(super) struct Map<'a> {
    pub src: &'a str,
    pub dict: BTreeMap<&'a str, Definition>,
    pub width: usize,
    pub insertion: usize,
    pub tgm: bool,
    key_offsets: Vec<usize>,
    rows: HashMap<(u32, u32), Vec<Row>>,
}

// Keep each source row as a span. Sparse and widely separated z levels never
// require allocating the bounding cuboid or expanding each tile's prefabs.
impl<'a> Map<'a> {
    pub fn offset(&self, x: u32, y: u32, z: u32) -> Option<usize> {
        if x > MAX_COORD {
            return None;
        }
        let spans = self.rows.get(&(z, y))?;
        let i = spans.partition_point(|r| u32::from(r.x) <= x);
        let row = spans.get(i.checked_sub(1)?)?;
        (x < u32::from(row.end))
            .then(|| row.offset as usize + (x as usize - row.x as usize) * self.width)
    }

    pub fn key(&self, offset: usize) -> &'a str {
        &self.src[offset..offset + self.width]
    }

    /// Sorted unique Z-levels present in this map.
    pub fn z_levels(&self) -> Vec<u32> {
        let mut zs: std::collections::BTreeSet<u32> = std::collections::BTreeSet::new();
        for &(z, _) in self.rows.keys() {
            zs.insert(z);
        }
        zs.into_iter().collect()
    }

    /// Bounding box `(min_x, max_x, min_y, max_y)` for all populated cells on `z`.
    pub fn bounds_for_z(&self, z: u32) -> Option<(u32, u32, u32, u32)> {
        let mut min_x = u32::MAX;
        let mut max_x = 0u32;
        let mut min_y = u32::MAX;
        let mut max_y = 0u32;
        let mut found = false;
        for (&(rz, y), spans) in &self.rows {
            if rz != z {
                continue;
            }
            for row in spans {
                found = true;
                min_y = min_y.min(y);
                max_y = max_y.max(y);
                min_x = min_x.min(u32::from(row.x));
                max_x = max_x.max(u32::from(row.end - 1));
            }
        }
        found.then_some((min_x, max_x, min_y, max_y))
    }

    /// Visit every populated cell across all Z-levels with its byte offset and key slice.
    pub fn visit_all_cells(&self, mut f: impl FnMut(usize, &'a str)) {
        for spans in self.rows.values() {
            for row in spans {
                let count = usize::from(row.end - row.x);
                for dx in 0..count {
                    let at = row.offset as usize + dx * self.width;
                    f(at, self.key(at));
                }
            }
        }
    }

    /// Compute a safe, non-overlapping byte deletion range within `0..self.insertion`
    /// to prune an unused dictionary definition while preserving comments, BOM, and formatting.
    pub fn removal_span(&self, def: &Definition) -> (usize, usize) {
        let bytes = self.src.as_bytes();
        let bom_end = if self.src.starts_with('\u{feff}') { 3 } else { 0 };

        let mut scan_left = def.def_start;
        while scan_left > bom_end && matches!(bytes[scan_left - 1], b' ' | b'\t') {
            scan_left -= 1;
        }
        let alone_left = scan_left == bom_end || bytes[scan_left - 1] == b'\n';

        let mut scan_right = def.def_end;
        while scan_right < self.insertion && matches!(bytes[scan_right], b' ' | b'\t') {
            scan_right += 1;
        }
        let eol_end = if scan_right + 1 < self.insertion
            && bytes[scan_right] == b'\r'
            && bytes[scan_right + 1] == b'\n'
        {
            Some(scan_right + 2)
        } else if scan_right < self.insertion && bytes[scan_right] == b'\n' {
            Some(scan_right + 1)
        } else {
            None
        };

        if alone_left {
            if let Some(end) = eol_end {
                (scan_left, end)
            } else {
                (scan_left, scan_right)
            }
        } else {
            (def.def_start, scan_right)
        }
    }

    // Only needed when the dictionary runs out of fixed-width keys.
    pub fn widen(&self, prefix: &str) -> Result<String> {
        let mut locations: Vec<_> = self
            .rows
            .values()
            .flatten()
            .map(|r| (r.offset as usize, usize::from(r.end - r.x)))
            .collect();
        locations.extend(self.key_offsets.iter().map(|&offset| (offset, 1)));
        locations.sort_unstable();
        let extra = locations.iter().map(|(_, n)| n).sum::<usize>() * prefix.len();
        ensure!(
            self.src.len() + extra <= MAX_DMM_BYTES,
            "expanded DMM exceeds size limit"
        );
        let mut output = String::with_capacity(self.src.len() + extra);
        let mut last = 0;
        for (start, len) in locations {
            output.push_str(&self.src[last..start]);
            last = start;
            for _ in 0..len {
                output.push_str(prefix);
                output.push_str(self.key(last));
                last += self.width;
            }
        }
        output.push_str(&self.src[last..]);
        Ok(output)
    }

    pub fn parse(src: &'a str) -> Result<Self> {
        ensure!(
            src.len() <= MAX_DMM_BYTES && !src.contains('\0'),
            "invalid DMM length or NUL"
        );
        let mut map = Self {
            src,
            dict: BTreeMap::new(),
            rows: HashMap::new(),
            width: 0,
            insertion: 0,
            tgm: false,
            key_offsets: Vec::new(),
        };
        let mut c = Cursor {
            src,
            pos: if src.starts_with('\u{feff}') { 3 } else { 0 },
            nodes: 0,
        };
        let mut cells = 0usize;
        let mut line_count = 0usize;
        while c.pos < src.len() {
            c.ws();
            if c.rest().starts_with("//") {
                c.pos += c.rest().find('\n').unwrap_or_else(|| c.rest().len());
                continue;
            }
            if c.rest().starts_with("/*") {
                let end = c.rest().find("*/").context("unterminated DMM comment")?;
                // The runtime only understands line comments and scans other
                // top-level text for quotes and coordinate declarations. A
                // // in the last line (even in a URL), or at the junction
                // between adjacent comments, can hide a following key.
                let comment = &c.rest()[..end];
                let after = &c.rest()[end + 2..];
                let tail = after.split('\n').next().unwrap_or("").trim_start();
                let skips_tail = comment.rsplit('\n').next().unwrap_or("").contains("//")
                    || after.starts_with('/');
                ensure!(
                    !comment.contains(['"', '('])
                        && (!skips_tail || tail.is_empty() || tail.starts_with("//")),
                    "ambiguous DMM comment"
                );
                c.pos += end + 2;
                continue;
            }
            if c.rest().is_empty() {
                break;
            }
            if c.peek() == Some(b'"') {
                ensure!(
                    map.insertion == 0,
                    "dictionary entry after coordinate block"
                );
                ensure!(map.dict.len() < MAX_KEYS, "too many DMM dictionary entries");
                let def_start = c.pos;
                map.key_offsets.push(c.pos + 1);
                c.expect(b'"')?;
                let key = c.take_while(|b| b.is_ascii_alphanumeric());
                ensure!(
                    (1..=MAX_KEY_BYTES).contains(&key.len()),
                    "invalid DMM key length"
                );
                if map.width == 0 {
                    map.width = key.len();
                }
                ensure!(key.len() == map.width, "inconsistent DMM key length");
                c.expect_exact(b'"')?;
                c.expect(b'=')?;
                let start = c.pos;
                let stack = c.stack()?;
                let def_end = c.pos;
                let cost = def_end - start;
                ensure!(cost <= 128 * 1024, "DMM definition too large");
                map.tgm |= src[start..def_end].contains('\n');
                ensure!(
                    map.dict
                        .insert(
                            key,
                            Definition {
                                stack,
                                cost,
                                def_start,
                                def_end,
                            }
                        )
                        .is_none(),
                    "duplicate DMM key {key}"
                );
                continue;
            }
            ensure!(map.width != 0, "missing DMM dictionary");
            if map.insertion == 0 {
                map.insertion = c.pos;
            }
            c.expect(b'(')?;
            let x = c.coordinate()?;
            c.expect(b',')?;
            let y = c.coordinate()?;
            c.expect(b',')?;
            let z = c.coordinate()?;
            c.expect(b')')?;
            c.expect(b'=')?;
            c.expect(b'{')?;
            c.expect(b'"')?;
            let body_start = c.pos;
            let body = c.take_while(|b| b != b'"');
            c.expect_exact(b'"')?;
            c.expect_exact(b'}')?;

            let mut offsets = Vec::new();
            let mut cols = 0;
            let mut pos = body_start;
            for line in body.split_inclusive('\n') {
                let start = line.trim_start_matches([' ', '\t']);
                let row = start.trim_end_matches([' ', '\t', '\r', '\n']);
                if row.is_empty() {
                    ensure!(
                        pos == body_start || pos + line.len() == body_start + body.len(),
                        "blank interior DMM row"
                    );
                } else {
                    ensure!(
                        row.is_ascii() && row.len() % map.width == 0,
                        "invalid DMM grid encoding"
                    );
                    if cols == 0 {
                        cols = row.len() / map.width;
                    }
                    ensure!(
                        cols * map.width == row.len()
                            && x as usize + cols <= MAX_COORD as usize + 1,
                        "ragged or overlong DMM row"
                    );
                    ensure!(
                        y as usize + offsets.len() <= MAX_COORD as usize,
                        "DMM row out of bounds"
                    );
                    cells += cols;
                    line_count += 1;
                    ensure!(
                        line_count <= 4_194_304 && cells <= 8_388_608,
                        "DMM grid too large"
                    );
                    for i in (0..row.len()).step_by(map.width) {
                        ensure!(
                            map.dict.contains_key(&row[i..i + map.width]),
                            "undefined DMM tile key"
                        );
                    }
                    offsets.push((pos + line.len() - start.len()) as u32);
                }
                pos += line.len();
            }
            ensure!(cols > 0, "empty DMM block");
            for (dy, offset) in offsets.into_iter().rev().enumerate() {
                map.rows.entry((z, y + dy as u32)).or_default().push(Row {
                    offset,
                    x: x as u16,
                    end: (x as usize + cols) as u16,
                });
                ensure!(map.rows.len() <= 131072, "too many DMM row coordinates");
            }
        }
        ensure!(!map.rows.is_empty(), "DMM has no coordinate blocks");
        for spans in map.rows.values_mut() {
            spans.sort_unstable_by_key(|r| r.x);
            ensure!(
                spans.windows(2).all(|pair| pair[0].end <= pair[1].x),
                "overlapping DMM coordinates"
            );
        }
        Ok(map)
    }
}

fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && !value.as_bytes()[0].is_ascii_digit()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

pub(crate) fn is_valid_identifier(value: &str) -> bool {
    identifier(value)
}

pub(crate) fn path_kind(path: &str) -> Result<&'static str> {
    ensure!(
        path.len() <= 512
            && path
                .strip_prefix('/')
                .is_some_and(|parts| parts.split('/').all(identifier)),
        "invalid DM type path"
    );
    Ok(classify_prefab_kind(path))
}

/// Strictly validate an arbitrary DM variable literal (number, quoted string,
/// resource `'...'`, type path `/...`, `null`, parenthesized literal, or nested
/// `list(...)` with optional associations) using the exact same grammar as `Map::parse`.
pub(crate) fn validate_var_value(raw: &str) -> Result<()> {
    let trimmed = raw.trim();
    ensure!(
        !trimmed.is_empty() && trimmed.len() <= 65536 && !trimmed.contains('\0'),
        "invalid DMM variable value"
    );
    let mut c = Cursor {
        src: trimmed,
        pos: 0,
        nodes: 0,
    };
    c.literal(0)?;
    c.ws();
    ensure!(
        c.pos == trimmed.len(),
        "unexpected trailing tokens in DMM literal"
    );
    Ok(())
}

struct Cursor<'a> {
    src: &'a str,
    pos: usize,
    nodes: usize,
}
impl<'a> Cursor<'a> {
    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }
    fn peek(&self) -> Option<u8> {
        self.src.as_bytes().get(self.pos).copied()
    }
    fn take_while(&mut self, f: impl Fn(u8) -> bool) -> &'a str {
        let start = self.pos;
        while self.peek().is_some_and(&f) {
            self.pos += 1;
        }
        &self.src[start..self.pos]
    }
    fn ws(&mut self) {
        self.take_while(|b| b.is_ascii_whitespace());
    }
    fn consume(&mut self, b: u8) -> bool {
        self.ws();
        if self.peek() != Some(b) {
            return false;
        }
        self.pos += 1;
        true
    }
    fn expect_exact(&mut self, b: u8) -> Result<()> {
        ensure!(
            self.peek() == Some(b),
            "expected '{}' at byte {}",
            b as char,
            self.pos
        );
        self.pos += 1;
        Ok(())
    }
    fn expect(&mut self, b: u8) -> Result<()> {
        self.ws();
        self.expect_exact(b)
    }
    fn coordinate(&mut self) -> Result<u32> {
        self.ws();
        let n = self.take_while(|b| b.is_ascii_digit()).parse::<u32>()?;
        ensure!((1..=MAX_COORD).contains(&n), "DMM coordinate out of range");
        Ok(n)
    }
    fn path(&mut self) -> Result<&'a str> {
        let path = self.take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_'));
        path_kind(path)?;
        Ok(path)
    }
    fn stack(&mut self) -> Result<Vec<DmmPrefabDto>> {
        let mut stack = Vec::new();
        self.expect(b'(')?;
        let (mut turf, mut area) = (false, false);
        loop {
            self.ws();
            ensure!(stack.len() < MAX_STACK, "too many prefabs on one tile");
            let path = self.path()?;
            let kind = classify_prefab_kind(path);
            if kind == "turf" {
                ensure!(!turf, "multiple turfs in one DMM definition");
                turf = true;
            }
            if kind == "area" {
                ensure!(!area, "multiple areas in one DMM definition");
                area = true;
            }
            let mut vars = Vec::new();
            if self.consume(b'{') {
                while !self.consume(b'}') {
                    ensure!(vars.len() < 128, "too many DMM variables");
                    let key = self.take_while(|b| b.is_ascii_alphanumeric() || b == b'_');
                    ensure!(identifier(key), "invalid DMM variable");
                    self.expect(b'=')?;
                    self.ws();
                    let start = self.pos;
                    self.literal(0)?;
                    let value = self.src[start..self.pos].trim_end();
                    ensure!(value.len() <= 65536, "DMM literal too long");
                    // Some legacy TGM tools clear a list, then supply its
                    // contents. Retain both writes in source order. A general
                    // duplicate (especially dir) would be ambiguous to edit.
                    if let Some(prior) = vars.iter().find(|v: &&DmmVarDto| v.key == key) {
                        ensure!(
                            key != "dir"
                                && prior.value == "null"
                                && value.starts_with("list(")
                                && vars.iter().filter(|v| v.key == key).count() == 1,
                            "duplicate DMM variable"
                        );
                    }
                    vars.push(DmmVarDto {
                        key: key.to_owned(),
                        value: value.to_owned(),
                    });
                    if !self.consume(b';') {
                        self.expect(b'}')?;
                        break;
                    }
                }
            }
            self.nodes += 1 + vars.len();
            ensure!(self.nodes <= 4_194_304, "too many DMM prefabs and variables");
            stack.push(DmmPrefabDto {
                path: path.to_owned(),
                kind: kind.to_owned(),
                vars,
            });
            if !self.consume(b',') {
                self.expect(b')')?;
                break;
            }
        }
        Ok(stack)
    }

    // Only parse literals understood by the engine. Never run the preprocessor,
    // evaluate expressions, load referenced resources or compile game code.
    fn literal(&mut self, depth: usize) -> Result<()> {
        ensure!(depth <= 24, "DMM literal too deep");
        self.ws();
        match self.peek().context("missing DMM literal")? {
            b'"' => {
                self.pos += 1;
                loop {
                    let b = self.peek().context("unterminated DMM string")?;
                    self.pos += 1;
                    match b {
                        b'"' => break,
                        b'\\' => {
                            ensure!(self.peek().is_some_and(|b| b >= 32), "invalid DMM escape");
                            self.pos += 1;
                        }
                        b'[' | 0..=31 => bail!("interpolation or control character in DMM string"),
                        _ => {}
                    }
                }
            }
            b'\'' => {
                self.pos += 1;
                let name =
                    self.take_while(|b| b.is_ascii_alphanumeric() || br"._/\- ".contains(&b));
                ensure!(
                    !name.is_empty()
                        && name
                            .split(['/', '\\'])
                            .all(|p| !matches!(p.trim(), "" | ".." | ".")),
                    "invalid DMM resource"
                );
                self.expect_exact(b'\'')?;
            }
            b'/' => {
                self.path()?;
            }
            b'(' => {
                self.pos += 1;
                self.literal(depth + 1)?;
                self.expect(b')')?;
            }
            b'l' if self.rest().starts_with("list(") => {
                self.pos += 5;
                if !self.consume(b')') {
                    loop {
                        // In a list, an unquoted parameter name immediately
                        // followed by '=' is a text key, never a variable read.
                        self.ws();
                        let start = self.pos;
                        let name = self.take_while(|b| b.is_ascii_alphanumeric() || b == b'_');
                        let named = identifier(name) && self.consume(b'=');
                        if !named {
                            self.pos = start;
                            self.literal(depth + 1)?;
                        }
                        if named || self.consume(b'=') {
                            self.literal(depth + 1)?;
                        }
                        if self.consume(b')') {
                            break;
                        }
                        self.expect(b',')?;
                    }
                }
            }
            b'n' if self.rest().starts_with("null")
                && !self
                    .src
                    .as_bytes()
                    .get(self.pos + 4)
                    .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_') =>
            {
                self.pos += 4
            }
            _ => {
                let raw = self.take_while(|b| b.is_ascii_digit() || b"+-.eE".contains(&b));
                ensure!(
                    raw.parse::<f32>().is_ok_and(f32::is_finite),
                    "expected a finite DMM literal at byte {}",
                    self.pos
                );
            }
        }
        Ok(())
    }
}
